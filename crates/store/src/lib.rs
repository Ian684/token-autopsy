//! SQLite store. Imports are incremental and idempotent: each chunk's
//! events, usage and cursor are committed in one transaction, so a crash or
//! re-run never double-counts (AGENTS.md §5.1). Source logs are only read,
//! never modified, and their raw content is not copied into the database.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};

use ruzstd::decoding::{FrameDecoder, StreamingDecoder};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::Serialize;
use token_autopsy_adapters::{
    Adapter, AdapterState, Diagnostics, MAX_LINE_BYTES, Output, adapter_for, adapter_for_agent,
    hex_digest, parse_chunk,
};
use token_autopsy_air::{Provider, SourceMode, SourceRef, Usage, UsageTotals};

pub mod purge;
pub mod watch;

const CHUNK_BYTES: usize = 4 * 1024 * 1024;
const HEAD_BYTES: u64 = 1024;
const MAX_DISCOVERY_DEPTH: usize = 8;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("refusing to follow symlink: {0}")]
    Symlink(String),
    #[error("no adapter for provider {0}")]
    NoAdapter(&'static str),
    #[error("{0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, StoreError>;

const MIGRATIONS: &[(i64, &str)] = &[
    (
        1,
        r#"
CREATE TABLE authorized_roots(
  path TEXT NOT NULL, provider TEXT NOT NULL, granted_at INTEGER NOT NULL,
  PRIMARY KEY(provider, path));
CREATE TABLE sources(
  id TEXT PRIMARY KEY, path TEXT NOT NULL UNIQUE, provider TEXT NOT NULL,
  adapter_version TEXT NOT NULL, head_len INTEGER NOT NULL, head_digest TEXT NOT NULL,
  last_import_at INTEGER NOT NULL);
CREATE TABLE import_cursors(
  source_id TEXT PRIMARY KEY REFERENCES sources(id) ON DELETE CASCADE,
  byte_offset INTEGER NOT NULL, state_json TEXT NOT NULL, diagnostics_json TEXT NOT NULL,
  resets INTEGER NOT NULL DEFAULT 0);
CREATE TABLE sessions(
  provider TEXT NOT NULL, id TEXT NOT NULL, parent_session_id TEXT,
  PRIMARY KEY(provider, id));
CREATE TABLE events(
  event_id TEXT PRIMARY KEY, provider TEXT NOT NULL, session_id TEXT NOT NULL,
  type TEXT NOT NULL, timestamp_utc TEXT, sequence INTEGER, turn_id TEXT, request_id TEXT,
  tool_call_id TEXT, source_id TEXT NOT NULL, record_offset INTEGER, provenance TEXT NOT NULL,
  payload_json TEXT NOT NULL, quality_flags_json TEXT NOT NULL);
CREATE INDEX events_session ON events(provider, session_id, timestamp_utc);
CREATE TABLE usage(
  provider TEXT NOT NULL, request_key TEXT NOT NULL, session_id TEXT NOT NULL,
  agent_id TEXT, timestamp_utc TEXT, model TEXT,
  input_uncached INTEGER, input_cache_read INTEGER, input_cache_write INTEGER,
  output_total INTEGER, reasoning_subset INTEGER, raw_total INTEGER,
  source_mode TEXT NOT NULL, source_id TEXT NOT NULL, record_offset INTEGER,
  quality_flags_json TEXT NOT NULL,
  PRIMARY KEY(provider, request_key));
CREATE INDEX usage_session ON usage(provider, session_id);
"#,
    ),
    (
        2,
        // Turn attribution for the profiler. Rows imported before v2 keep
        // NULL and show up as "unattributed", never guessed.
        "ALTER TABLE usage ADD COLUMN turn_id TEXT;",
    ),
    (
        3,
        // Compressed (.jsonl.zst) archives: skip re-decompression once fully imported.
        "ALTER TABLE import_cursors ADD COLUMN complete INTEGER NOT NULL DEFAULT 0;",
    ),
    (
        4,
        // Pricing inputs. Rows from earlier versions keep NULL (= unknown) and
        // are priced as N/A until re-imported.
        "ALTER TABLE usage ADD COLUMN cache_write_1h INTEGER;
         ALTER TABLE usage ADD COLUMN speed TEXT;
         ALTER TABLE usage ADD COLUMN inference_geo TEXT;",
    ),
    (
        5,
        // Fingerprint salt and local annotations of findings.
        "CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE user_feedback(
           finding_id TEXT PRIMARY KEY, label TEXT NOT NULL CHECK(label IN ('accept','reject','ignore')),
           rule_id TEXT, updated_at INTEGER NOT NULL);",
    ),
    (
        6,
        // Frozen acceptance specs and the results that are not derivable from
        // logs (trusted runner, manual marks). Observed results are recomputed.
        "CREATE TABLE acceptance_specs(
           spec_id TEXT PRIMARY KEY, task_id TEXT NOT NULL, version TEXT NOT NULL,
           body_json TEXT NOT NULL, created_at INTEGER NOT NULL);
         CREATE TABLE acceptance_results(
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           spec_id TEXT NOT NULL REFERENCES acceptance_specs(spec_id) ON DELETE CASCADE,
           check_id TEXT NOT NULL, passed INTEGER, at TEXT NOT NULL,
           provenance TEXT NOT NULL CHECK(provenance IN ('runner','manual')),
           exit_code INTEGER, duration_ms INTEGER);
         CREATE INDEX acceptance_results_spec ON acceptance_results(spec_id, at);",
    ),
    (
        7,
        // Agent Arena: frozen manifests, batches of runs and sanitized run
        // results (counts and statuses only). Every run is kept, failed and
        // cancelled ones included.
        "CREATE TABLE experiment_manifests(
           manifest_id TEXT PRIMARY KEY, experiment_id TEXT NOT NULL,
           body_json TEXT NOT NULL, created_at INTEGER NOT NULL);
         CREATE TABLE experiment_batches(
           batch_id TEXT PRIMARY KEY,
           manifest_id TEXT NOT NULL REFERENCES experiment_manifests(manifest_id) ON DELETE CASCADE,
           runner TEXT NOT NULL CHECK(runner IN ('replay','live')),
           started_at TEXT NOT NULL, finished_at TEXT,
           status TEXT NOT NULL CHECK(status IN ('running','finished','cancelled','failed')),
           note TEXT);
         CREATE TABLE experiment_runs(
           batch_id TEXT NOT NULL REFERENCES experiment_batches(batch_id) ON DELETE CASCADE,
           seq INTEGER NOT NULL, arm_id TEXT NOT NULL, repeat_index INTEGER NOT NULL,
           status TEXT NOT NULL, result_json TEXT NOT NULL,
           PRIMARY KEY(batch_id, seq));",
    ),
    (
        8,
        // Batch metadata (e.g. how a manual live import was done and whether
        // the manifest was registered before the runs started).
        "ALTER TABLE experiment_batches ADD COLUMN meta_json TEXT;",
    ),
    (
        9,
        // Project = salted fingerprint of the session's working directory
        // (never the path). NULL for rows imported before v9 or without a cwd.
        "ALTER TABLE sessions ADD COLUMN project_id TEXT;
         CREATE INDEX sessions_project ON sessions(project_id);",
    ),
    (
        10,
        // User-defined tasks above sessions (P3-05). Logs carry no stable
        // task identity, so the user links sessions to a task ID.
        "CREATE TABLE task_sessions(
           task_id TEXT NOT NULL, provider TEXT NOT NULL, session_id TEXT NOT NULL,
           linked_at INTEGER NOT NULL, PRIMARY KEY(task_id, provider, session_id));",
    ),
    (
        11,
        // Recall pass (P4-07c): a person reviews a session that had no
        // findings and records which rules' waste was missed (empty = none).
        "CREATE TABLE session_reviews(
           provider TEXT NOT NULL, session_id TEXT NOT NULL, missed_json TEXT NOT NULL,
           reviewed_at INTEGER NOT NULL, PRIMARY KEY(provider, session_id));",
    ),
    (
        12,
        // Remember which named adapter (e.g. gemini, opencode, aider) owns
        // an authorized root whose canonical provider is "other".
        "ALTER TABLE authorized_roots ADD COLUMN adapter_name TEXT;",
    ),
];

#[derive(Debug, Clone, Serialize)]
pub struct BatchRow {
    pub batch_id: String,
    pub manifest_id: String,
    pub experiment_id: String,
    pub runner: String,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub status: String,
    pub note: Option<String>,
    pub runs: i64,
    /// Batch metadata as JSON text (None for batches from before migration 8).
    pub meta_json: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StoredResult {
    pub id: i64,
    pub spec_id: String,
    pub check_id: String,
    pub passed: Option<bool>,
    pub at: String,
    pub provenance: String,
    pub exit_code: Option<i64>,
    pub duration_ms: Option<i64>,
}

/// 256-bit salt from the OS-seeded hasher keys (no extra dependency).
fn random_salt() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    (0..4)
        .map(|i| {
            let mut h = RandomState::new().build_hasher();
            h.write_u128(nanos);
            h.write_u32(std::process::id());
            h.write_u8(i);
            format!("{:016x}", h.finish())
        })
        .collect()
}

pub struct Store {
    conn: Connection,
    salt: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ImportReport {
    pub path: String,
    pub provider: &'static str,
    pub bytes_read: u64,
    pub byte_offset: u64,
    pub source_reset: bool,
    pub usage_inserted: u64,
    pub usage_duplicates: u64,
    pub usage_updated: u64,
    pub events_inserted: u64,
    pub diagnostics: Diagnostics,
    /// Sessions that received new events or usage (sorted, unique).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sessions_touched: Vec<String>,
}

impl ImportReport {
    pub fn merge(&mut self, o: &ImportReport) {
        self.bytes_read += o.bytes_read;
        self.source_reset |= o.source_reset;
        self.usage_inserted += o.usage_inserted;
        self.usage_duplicates += o.usage_duplicates;
        self.usage_updated += o.usage_updated;
        self.events_inserted += o.events_inserted;
        self.diagnostics.merge(&o.diagnostics);
        for s in &o.sessions_touched {
            self.touch(s);
        }
    }

    fn touch(&mut self, session: &str) {
        if let Err(i) = self
            .sessions_touched
            .binary_search_by(|x| x.as_str().cmp(session))
        {
            self.sessions_touched.insert(i, session.to_owned());
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Filter {
    pub provider: Option<Provider>,
    pub session_id: Option<String>,
    /// Inclusive UTC date bounds `YYYY-MM-DD`, applied to usage rows. Rows
    /// without a timestamp are excluded when a bound is set.
    pub since: Option<String>,
    pub until: Option<String>,
    /// Only sessions of this project (salted working-directory fingerprint).
    pub project: Option<String>,
    /// Only usage of this model (events: sessions that used it).
    pub model: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionSummary {
    pub provider: &'static str,
    pub session_id: String,
    pub parent_session_id: Option<String>,
    pub first_timestamp_utc: Option<String>,
    pub last_timestamp_utc: Option<String>,
    pub models: Vec<String>,
    pub events: u64,
    pub usage: UsageTotals,
    /// Salted working-directory fingerprint; None when unknown.
    pub project_id: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ProjectSummary {
    pub project_id: Option<String>,
    pub sessions: u64,
    pub first_timestamp_utc: Option<String>,
    pub last_timestamp_utc: Option<String>,
    pub usage: UsageTotals,
}

#[derive(Debug, Clone, Serialize)]
pub struct EventRow {
    pub event_id: String,
    pub provider: Provider,
    pub session_id: String,
    pub event_type: String,
    pub timestamp_utc: Option<String>,
    pub sequence: Option<u64>,
    pub tool_call_id: Option<String>,
    pub request_id: Option<String>,
    pub tool_name: Option<String>,
    pub is_error: Option<bool>,
    /// Metadata payload (tool class, salted fingerprints); never content.
    pub payload: serde_json::Value,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn to_i(v: Option<u64>) -> Option<i64> {
    v.map(|x| i64::try_from(x).unwrap_or(i64::MAX))
}

/// Aggregate columns reproducing `UsageTotals::add` per row: a value is
/// known when it is not NULL and not negative (as `to_u`); input_total and
/// total are known only when all their parts are.
const TOTALS_SQL: &str = "COUNT(*),
  SUM(CASE WHEN input_uncached >= 0 THEN input_uncached ELSE 0 END), SUM(NOT COALESCE(input_uncached >= 0, 0)),
  SUM(CASE WHEN input_cache_read >= 0 THEN input_cache_read ELSE 0 END), SUM(NOT COALESCE(input_cache_read >= 0, 0)),
  SUM(CASE WHEN input_cache_write >= 0 THEN input_cache_write ELSE 0 END), SUM(NOT COALESCE(input_cache_write >= 0, 0)),
  SUM(CASE WHEN output_total >= 0 THEN output_total ELSE 0 END), SUM(NOT COALESCE(output_total >= 0, 0)),
  SUM(CASE WHEN reasoning_subset >= 0 THEN reasoning_subset ELSE 0 END), SUM(NOT COALESCE(reasoning_subset >= 0, 0)),
  SUM(CASE WHEN input_uncached >= 0 AND input_cache_read >= 0 AND input_cache_write >= 0
           THEN input_uncached + input_cache_read + input_cache_write ELSE 0 END),
  SUM(NOT COALESCE(input_uncached >= 0 AND input_cache_read >= 0 AND input_cache_write >= 0, 0)),
  SUM(CASE WHEN input_uncached >= 0 AND input_cache_read >= 0 AND input_cache_write >= 0 AND output_total >= 0
           THEN input_uncached + input_cache_read + input_cache_write + output_total ELSE 0 END),
  SUM(NOT COALESCE(input_uncached >= 0 AND input_cache_read >= 0 AND input_cache_write >= 0 AND output_total >= 0, 0))";

fn totals_from_row(r: &rusqlite::Row, at: usize) -> rusqlite::Result<UsageTotals> {
    let n = |i: usize| -> rusqlite::Result<u64> {
        Ok(r.get::<_, Option<i64>>(at + i)?.unwrap_or(0).max(0) as u64)
    };
    let t = |i: usize| -> rusqlite::Result<token_autopsy_air::Tally> {
        Ok(token_autopsy_air::Tally {
            known: n(i)?,
            unknown_count: n(i + 1)?,
        })
    };
    Ok(UsageTotals {
        requests: n(0)?,
        input_uncached: t(1)?,
        input_cache_read: t(3)?,
        input_cache_write: t(5)?,
        output_total: t(7)?,
        reasoning_subset: t(9)?,
        input_total: t(11)?,
        total: t(13)?,
    })
}

fn to_u(v: Option<i64>) -> Option<u64> {
    v.and_then(|x| u64::try_from(x).ok())
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        let mut s = Store {
            conn,
            salt: String::new(),
        };
        s.migrate()?;
        s.conn.execute(
            "INSERT OR IGNORE INTO settings(key, value) VALUES ('fingerprint_salt', ?1)",
            [random_salt()],
        )?;
        s.salt = s.conn.query_row(
            "SELECT value FROM settings WHERE key = 'fingerprint_salt'",
            [],
            |r| r.get(0),
        )?;
        Ok(s)
    }

    /// Salted fingerprint with this database's salt (for matching user-given
    /// commands against stored fingerprints; the salt itself never leaves).
    pub fn fingerprint(&self, kind: &str, parts: &[&str]) -> String {
        token_autopsy_adapters::fingerprint::fp(&self.salt, kind, parts)
    }

    // ---- acceptance specs ----

    /// Stores a spec under its id; identical content is a no-op.
    pub fn save_spec(
        &self,
        spec_id: &str,
        task_id: &str,
        version: &str,
        body_json: &str,
    ) -> Result<bool> {
        let n = self.conn.execute(
            "INSERT OR IGNORE INTO acceptance_specs(spec_id, task_id, version, body_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![spec_id, task_id, version, body_json, now()],
        )?;
        Ok(n > 0)
    }

    pub fn specs(&self) -> Result<Vec<(String, String, String, i64)>> {
        let mut st = self
            .conn
            .prepare("SELECT spec_id, task_id, version, created_at FROM acceptance_specs ORDER BY created_at, spec_id")?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn spec_body(&self, spec_id: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT body_json FROM acceptance_specs WHERE spec_id = ?1",
                [spec_id],
                |r| r.get(0),
            )
            .optional()?)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_result(
        &self,
        spec_id: &str,
        check_id: &str,
        passed: Option<bool>,
        at: &str,
        provenance: &str,
        exit_code: Option<i64>,
        duration_ms: Option<i64>,
    ) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO acceptance_results(spec_id, check_id, passed, at, provenance, exit_code, duration_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![spec_id, check_id, passed.map(i64::from), at, provenance, exit_code, duration_ms],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn results(&self, spec_id: &str) -> Result<Vec<StoredResult>> {
        let mut st = self.conn.prepare(
            "SELECT id, spec_id, check_id, passed, at, provenance, exit_code, duration_ms
             FROM acceptance_results WHERE spec_id = ?1 ORDER BY at, id",
        )?;
        let rows = st.query_map([spec_id], |r| {
            Ok(StoredResult {
                id: r.get(0)?,
                spec_id: r.get(1)?,
                check_id: r.get(2)?,
                passed: r.get::<_, Option<i64>>(3)?.map(|v| v != 0),
                at: r.get(4)?,
                provenance: r.get(5)?,
                exit_code: r.get(6)?,
                duration_ms: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    // ---- experiments ----

    /// Stores a manifest under its content ID; identical content is a no-op.
    pub fn save_manifest(
        &self,
        manifest_id: &str,
        experiment_id: &str,
        body: &str,
    ) -> Result<bool> {
        let n = self.conn.execute(
            "INSERT OR IGNORE INTO experiment_manifests(manifest_id, experiment_id, body_json, created_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![manifest_id, experiment_id, body, now()],
        )?;
        Ok(n > 0)
    }

    /// All stored manifests: (manifest_id, experiment_id, body_json, created_at).
    pub fn manifests(&self) -> Result<Vec<(String, String, String, i64)>> {
        let mut st = self.conn.prepare(
            "SELECT manifest_id, experiment_id, body_json, created_at FROM experiment_manifests ORDER BY created_at, manifest_id",
        )?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Unix seconds when a manifest was first stored (registered).
    pub fn manifest_created_at(&self, manifest_id: &str) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row(
                "SELECT created_at FROM experiment_manifests WHERE manifest_id = ?1",
                [manifest_id],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn manifest_body(&self, manifest_id: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT body_json FROM experiment_manifests WHERE manifest_id = ?1",
                [manifest_id],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn create_batch(
        &self,
        batch_id: &str,
        manifest_id: &str,
        runner: &str,
        started_at: &str,
        meta_json: Option<&str>,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO experiment_batches(batch_id, manifest_id, runner, started_at, status, meta_json)
             VALUES (?1, ?2, ?3, ?4, 'running', ?5)",
            params![batch_id, manifest_id, runner, started_at, meta_json],
        )?;
        Ok(())
    }

    pub fn add_run(
        &self,
        batch_id: &str,
        seq: u32,
        arm_id: &str,
        repeat: u32,
        status: &str,
        result_json: &str,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO experiment_runs(batch_id, seq, arm_id, repeat_index, status, result_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![batch_id, seq, arm_id, repeat, status, result_json],
        )?;
        Ok(())
    }

    pub fn finish_batch(
        &self,
        batch_id: &str,
        status: &str,
        finished_at: &str,
        note: Option<&str>,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE experiment_batches SET status = ?2, finished_at = ?3, note = ?4 WHERE batch_id = ?1",
            params![batch_id, status, finished_at, note],
        )?;
        Ok(())
    }

    pub fn batches(&self) -> Result<Vec<BatchRow>> {
        let mut st = self.conn.prepare(
            "SELECT b.batch_id, b.manifest_id, m.experiment_id, b.runner, b.started_at,
                    b.finished_at, b.status, b.note,
                    (SELECT COUNT(*) FROM experiment_runs r WHERE r.batch_id = b.batch_id),
                    b.meta_json
             FROM experiment_batches b JOIN experiment_manifests m USING(manifest_id)
             ORDER BY b.started_at, b.batch_id",
        )?;
        let rows = st.query_map([], |r| {
            Ok(BatchRow {
                batch_id: r.get(0)?,
                manifest_id: r.get(1)?,
                experiment_id: r.get(2)?,
                runner: r.get(3)?,
                started_at: r.get(4)?,
                finished_at: r.get(5)?,
                status: r.get(6)?,
                note: r.get(7)?,
                runs: r.get(8)?,
                meta_json: r.get(9)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Sanitized run results of a batch, in schedule order.
    pub fn batch_runs(&self, batch_id: &str) -> Result<Vec<String>> {
        let mut st = self
            .conn
            .prepare("SELECT result_json FROM experiment_runs WHERE batch_id = ?1 ORDER BY seq")?;
        let rows = st.query_map([batch_id], |r| r.get(0))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    // ---- local annotations ----

    pub fn set_feedback(&self, finding_id: &str, label: &str, rule_id: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO user_feedback(finding_id, label, rule_id, updated_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(finding_id) DO UPDATE SET label = excluded.label, updated_at = excluded.updated_at",
            params![finding_id, label, rule_id, now()],
        )?;
        Ok(())
    }

    pub fn feedback(&self) -> Result<BTreeMap<String, String>> {
        let mut st = self
            .conn
            .prepare("SELECT finding_id, label FROM user_feedback")?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Applies pending migrations, each in its own transaction. A failure
    /// rolls back that migration and never resets existing data.
    fn migrate(&mut self) -> Result<()> {
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS migrations(version INTEGER PRIMARY KEY, applied_at INTEGER NOT NULL);",
        )?;
        for (version, sql) in MIGRATIONS {
            let done: bool = self.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM migrations WHERE version = ?1)",
                [version],
                |r| r.get(0),
            )?;
            if done {
                continue;
            }
            let tx = self.conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.execute(
                "INSERT INTO migrations(version, applied_at) VALUES (?1, ?2)",
                params![version, now()],
            )?;
            tx.commit()?;
        }
        Ok(())
    }

    pub fn schema_version(&self) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COALESCE(MAX(version), 0) FROM migrations",
            [],
            |r| r.get(0),
        )?)
    }

    // ---- authorization ----

    pub fn authorize_root(&self, provider: Provider, root: &Path) -> Result<()> {
        self.authorize_root_with_adapter(provider, root, None)
    }

    pub fn authorize_root_with_adapter(
        &self,
        provider: Provider,
        root: &Path,
        adapter_name: Option<&str>,
    ) -> Result<()> {
        let name = adapter_name.filter(|n| !n.is_empty() && *n != "air" && *n != "other");
        self.conn.execute(
            "INSERT INTO authorized_roots(path, provider, granted_at, adapter_name)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(provider, path) DO UPDATE SET adapter_name = COALESCE(excluded.adapter_name, authorized_roots.adapter_name)",
            params![root.to_string_lossy(), provider.as_str(), now(), name],
        )?;
        Ok(())
    }

    pub fn is_authorized(&self, provider: Provider, root: &Path) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM authorized_roots WHERE provider = ?1 AND path = ?2)",
            params![provider.as_str(), root.to_string_lossy()],
            |r| r.get(0),
        )?)
    }

    pub fn authorized_roots(&self) -> Result<Vec<(String, String)>> {
        let mut st = self
            .conn
            .prepare("SELECT provider, path FROM authorized_roots ORDER BY provider, path")?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn authorized_roots_with_adapters(&self) -> Result<Vec<(String, String, Option<String>)>> {
        let mut st = self.conn.prepare(
            "SELECT provider, path, adapter_name FROM authorized_roots ORDER BY provider, path",
        )?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    // ---- import ----

    /// Imports new bytes of one log file. Safe to call repeatedly.
    pub fn ingest_file(&mut self, provider: Provider, path: &Path) -> Result<ImportReport> {
        let adapter = adapter_for(provider).ok_or(StoreError::NoAdapter(provider.as_str()))?;
        self.ingest_with(provider.as_str(), adapter, path)
    }

    /// Imports new bytes using a named adapter (e.g. `gemini`, `opencode`, `aider`).
    pub fn ingest_file_agent(&mut self, agent_name: &str, path: &Path) -> Result<ImportReport> {
        let adapter = adapter_for_agent(agent_name).ok_or(StoreError::NoAdapter("unknown"))?;
        let label = adapter.provider().as_str();
        self.ingest_with(label, adapter, path)
    }

    fn ingest_with(
        &mut self,
        provider_label: &'static str,
        adapter: Box<dyn Adapter>,
        path: &Path,
    ) -> Result<ImportReport> {
        let meta = std::fs::symlink_metadata(path)?;
        if meta.file_type().is_symlink() {
            return Err(StoreError::Symlink(path.display().to_string()));
        }
        let path_str = path.to_string_lossy().to_string();
        let source_id = hex_digest(path_str.as_bytes());
        let size = meta.len();
        let compressed = is_zst(path);
        let mut file = File::open(path)?;

        let cursor: Option<(i64, String, String, i64, String, bool)> = self
            .conn
            .query_row(
                "SELECT c.byte_offset, c.state_json, c.diagnostics_json, s.head_len, s.head_digest, c.complete
                 FROM import_cursors c JOIN sources s ON s.id = c.source_id WHERE s.id = ?1",
                [&source_id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get::<_, i64>(5)? != 0,
                    ))
                },
            )
            .optional()?;

        let mut report = ImportReport {
            path: path_str.clone(),
            provider: provider_label,
            ..Default::default()
        };
        // Compressed archives are immutable: their identity is the digest of
        // the whole file, and offsets count decompressed bytes.
        let head_len = if compressed {
            size
        } else {
            size.min(HEAD_BYTES)
        };
        let head_digest = read_head(&mut file, head_len)?;
        let (mut offset, mut state, mut diag_total) = match &cursor {
            Some((off, st, dg, old_len, old_digest, complete)) => {
                let off = *off as u64;
                let old_len = *old_len as u64;
                let same_head = if compressed {
                    old_len == size && *old_digest == head_digest
                } else {
                    size >= old_len && read_head(&mut file, old_len)? == *old_digest
                };
                if compressed && same_head && *complete {
                    report.byte_offset = off;
                    return Ok(report); // unchanged archive, already fully imported
                }
                if (!compressed && size < off) || !same_head {
                    // Truncated or replaced file: restart. Usage keys are
                    // content-derived, so already-counted requests are not added twice.
                    report.source_reset = true;
                    (0, AdapterState::default(), Diagnostics::default())
                } else {
                    (off, serde_json::from_str(st)?, serde_json::from_str(dg)?)
                }
            }
            None => (0, AdapterState::default(), Diagnostics::default()),
        };
        state.salt = self.salt.clone();

        {
            let tx = self.conn.transaction()?;
            tx.execute(
                "INSERT INTO sources(id, path, provider, adapter_version, head_len, head_digest, last_import_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(id) DO UPDATE SET adapter_version = excluded.adapter_version,
                   head_len = excluded.head_len, head_digest = excluded.head_digest,
                   last_import_at = excluded.last_import_at",
                params![
                    source_id,
                    path_str,
                    provider_label,
                    adapter.version(),
                    head_len as i64,
                    head_digest,
                    now()
                ],
            )?;
            if report.source_reset {
                tx.execute(
                    "UPDATE import_cursors SET byte_offset = 0, complete = 0, resets = resets + 1
                     WHERE source_id = ?1",
                    [&source_id],
                )?;
            }
            tx.commit()?;
        }

        let mut reader: Box<dyn Read> = if compressed {
            file.seek(SeekFrom::Start(0))?;
            let mut z = ZstReader::new(BufReader::new(file))?;
            // Skip what an interrupted earlier import already committed.
            let skipped = std::io::copy(&mut (&mut z).take(offset), &mut std::io::sink())?;
            if skipped < offset {
                offset = skipped; // archive shorter than the cursor: restart point
            }
            Box::new(z)
        } else {
            file.seek(SeekFrom::Start(offset))?;
            Box::new(file)
        };
        let mut carry: Vec<u8> = Vec::new();
        let mut buf = vec![0u8; CHUNK_BYTES];
        let mut skipping_oversized = false;
        loop {
            let n = reader.read(&mut buf)?;
            let at_eof = n == 0;
            if !at_eof {
                report.bytes_read += n as u64;
                let mut data = &buf[..n];
                if skipping_oversized {
                    match data.iter().position(|&b| b == b'\n') {
                        Some(i) => {
                            offset += (i + 1) as u64;
                            data = &data[i + 1..];
                            skipping_oversized = false;
                        }
                        None => {
                            offset += n as u64;
                            continue;
                        }
                    }
                }
                carry.extend_from_slice(data);
            }
            let mut out = Output::default();
            let used = parse_chunk(
                adapter.as_ref(),
                &carry,
                offset,
                &source_id,
                at_eof,
                &mut state,
                &mut out,
            );
            carry.drain(..used);
            offset += used as u64;
            if carry.len() > MAX_LINE_BYTES {
                // A single line larger than the limit: drop it and skip to the next newline.
                out.diagnostics.oversized_lines += 1;
                offset += carry.len() as u64;
                carry.clear();
                skipping_oversized = true;
            }
            diag_total.merge(&out.diagnostics);
            report.diagnostics.merge(&out.diagnostics);
            let tx = self.conn.transaction()?;
            commit_output(&tx, adapter.provider(), &out, &mut report)?;
            tx.execute(
                "INSERT INTO import_cursors(source_id, byte_offset, state_json, diagnostics_json, complete)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(source_id) DO UPDATE SET byte_offset = excluded.byte_offset,
                   state_json = excluded.state_json, diagnostics_json = excluded.diagnostics_json,
                   complete = excluded.complete",
                params![
                    source_id,
                    offset as i64,
                    serde_json::to_string(&state)?,
                    serde_json::to_string(&diag_total)?,
                    // Only meaningful for immutable compressed archives.
                    i64::from(at_eof && compressed)
                ],
            )?;
            tx.commit()?;
            if at_eof {
                break;
            }
        }
        report.byte_offset = offset;
        Ok(report)
    }

    // ---- queries ----

    pub fn usage_rows(&self, f: &Filter) -> Result<Vec<Usage>> {
        let mut st = self.conn.prepare(
            "SELECT provider, request_key, session_id, agent_id, timestamp_utc, model,
                    input_uncached, input_cache_read, input_cache_write, output_total,
                    reasoning_subset, raw_total, source_mode, source_id, record_offset, quality_flags_json,
                    turn_id, cache_write_1h, speed, inference_geo
             FROM usage
             WHERE (?1 IS NULL OR provider = ?1) AND (?2 IS NULL OR session_id = ?2)
               AND (?3 IS NULL OR substr(timestamp_utc, 1, 10) >= ?3)
               AND (?4 IS NULL OR substr(timestamp_utc, 1, 10) <= ?4)
               AND (?5 IS NULL OR EXISTS (SELECT 1 FROM sessions s WHERE s.provider = usage.provider AND s.id = usage.session_id AND s.project_id = ?5))
               AND (?6 IS NULL OR model = ?6)
             ORDER BY timestamp_utc, request_key",
        )?;
        let rows = st.query_map(
            params![
                f.provider.map(|p| p.as_str()),
                f.session_id,
                f.since,
                f.until,
                f.project,
                f.model
            ],
            |r| {
                let flags: String = r.get(15)?;
                let mode: String = r.get(12)?;
                Ok(Usage {
                    provider: Provider::parse(&r.get::<_, String>(0)?),
                    request_key: r.get(1)?,
                    session_id: r.get(2)?,
                    agent_id: r.get(3)?,
                    turn_id: r.get(16)?,
                    timestamp_utc: r.get(4)?,
                    model: r.get(5)?,
                    input_uncached: to_u(r.get(6)?),
                    input_cache_read: to_u(r.get(7)?),
                    input_cache_write: to_u(r.get(8)?),
                    output_total: to_u(r.get(9)?),
                    reasoning_subset: to_u(r.get(10)?),
                    raw_total: to_u(r.get(11)?),
                    cache_write_1h: to_u(r.get(17)?),
                    speed: r.get(18)?,
                    inference_geo: r.get(19)?,
                    source_mode: match mode.as_str() {
                        "cumulative" => SourceMode::Cumulative,
                        "snapshot" => SourceMode::Snapshot,
                        _ => SourceMode::Delta,
                    },
                    source_ref: SourceRef {
                        source_id: r.get(13)?,
                        record_offset: to_u(r.get(14)?),
                        record_id: None,
                        digest: None,
                    },
                    quality_flags: serde_json::from_str(&flags).unwrap_or_default(),
                })
            },
        )?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn usage_totals(&self, f: &Filter) -> Result<UsageTotals> {
        // Same semantics as summing `usage_rows` with `UsageTotals::add`,
        // computed in SQL (tested against it in `usage_totals_sql_matches_rows`).
        let sql = format!(
            "SELECT {TOTALS_SQL} FROM usage
             WHERE (?1 IS NULL OR provider = ?1) AND (?2 IS NULL OR session_id = ?2)
               AND (?3 IS NULL OR substr(timestamp_utc, 1, 10) >= ?3)
               AND (?4 IS NULL OR substr(timestamp_utc, 1, 10) <= ?4)
               AND (?5 IS NULL OR EXISTS (SELECT 1 FROM sessions s WHERE s.provider = usage.provider AND s.id = usage.session_id AND s.project_id = ?5))
               AND (?6 IS NULL OR model = ?6)"
        );
        Ok(self.conn.query_row(
            &sql,
            params![
                f.provider.map(|p| p.as_str()),
                f.session_id,
                f.since,
                f.until,
                f.project,
                f.model
            ],
            |r| totals_from_row(r, 0),
        )?)
    }

    /// Reference implementation of `usage_totals` (row by row), kept for tests.
    pub fn usage_totals_by_rows(&self, f: &Filter) -> Result<UsageTotals> {
        let mut t = UsageTotals::default();
        for u in self.usage_rows(f)? {
            t.add(&u);
        }
        Ok(t)
    }

    pub fn flag_counts(&self, f: &Filter) -> Result<BTreeMap<String, u64>> {
        let mut m = BTreeMap::new();
        for u in self.usage_rows(f)? {
            for fl in u.quality_flags {
                *m.entry(fl).or_default() += 1;
            }
        }
        Ok(m)
    }

    /// Event metadata in observed order (timestamp, then import sequence).
    pub fn events(&self, f: &Filter) -> Result<Vec<EventRow>> {
        let mut st = self.conn.prepare(
            "SELECT provider, session_id, type, timestamp_utc, sequence, tool_call_id,
                    json_extract(payload_json, '$.tool_name'), json_extract(payload_json, '$.is_error'),
                    event_id, request_id, payload_json
             FROM events
             WHERE (?1 IS NULL OR provider = ?1) AND (?2 IS NULL OR session_id = ?2)
               AND (?3 IS NULL OR EXISTS (SELECT 1 FROM sessions s WHERE s.provider = events.provider AND s.id = events.session_id AND s.project_id = ?3))
               AND (?4 IS NULL OR EXISTS (SELECT 1 FROM usage u WHERE u.provider = events.provider AND u.session_id = events.session_id AND u.model = ?4))
             ORDER BY provider, session_id, timestamp_utc, sequence, event_id",
        )?;
        let rows = st.query_map(
            params![
                f.provider.map(|p| p.as_str()),
                f.session_id,
                f.project,
                f.model
            ],
            |r| {
                let payload: String = r.get(10)?;
                Ok(EventRow {
                    event_id: r.get(8)?,
                    provider: Provider::parse(&r.get::<_, String>(0)?),
                    session_id: r.get(1)?,
                    event_type: r.get(2)?,
                    timestamp_utc: r.get(3)?,
                    sequence: to_u(r.get(4)?),
                    tool_call_id: r.get(5)?,
                    request_id: r.get(9)?,
                    tool_name: r.get(6)?,
                    is_error: r.get::<_, Option<i64>>(7)?.map(|v| v != 0),
                    payload: serde_json::from_str(&payload).unwrap_or(serde_json::Value::Null),
                })
            },
        )?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn event_count(&self, f: &Filter) -> Result<u64> {
        let n: i64 = self.conn.query_row(
            &format!(
                "SELECT COUNT(*) FROM events WHERE (?1 IS NULL OR provider = ?1) AND (?2 IS NULL OR session_id = ?2) AND {} AND {}",
                "(?3 IS NULL OR EXISTS (SELECT 1 FROM sessions s WHERE s.provider = events.provider AND s.id = events.session_id AND s.project_id = ?3))",
                "(?4 IS NULL OR EXISTS (SELECT 1 FROM usage u WHERE u.provider = events.provider AND u.session_id = events.session_id AND u.model = ?4))"
            ),
            params![f.provider.map(|p| p.as_str()), f.session_id, f.project, f.model],
            |r| r.get(0),
        )?;
        Ok(n as u64)
    }

    pub fn sessions(&self, f: &Filter) -> Result<Vec<SessionSummary>> {
        // Three grouped queries instead of one usage query per session
        // (E8: 45 s → well under a second at 1M events).
        let (p, sid, proj, model) = (
            f.provider.map(|p| p.as_str()),
            f.session_id.clone(),
            f.project.clone(),
            f.model.clone(),
        );
        // (first event, last event, event count) per (provider, session).
        type Span = (Option<String>, Option<String>, i64);
        let mut ev: std::collections::HashMap<(String, String), Span> =
            std::collections::HashMap::new();
        {
            let mut st = self.conn.prepare(
                "SELECT provider, session_id, MIN(timestamp_utc), MAX(timestamp_utc), COUNT(*) FROM events
                 WHERE (?1 IS NULL OR provider = ?1) AND (?2 IS NULL OR session_id = ?2)
                   AND (?3 IS NULL OR EXISTS (SELECT 1 FROM sessions s WHERE s.provider = events.provider AND s.id = events.session_id AND s.project_id = ?3))
                   AND (?4 IS NULL OR EXISTS (SELECT 1 FROM usage u WHERE u.provider = events.provider AND u.session_id = events.session_id AND u.model = ?4))
                 GROUP BY provider, session_id",
            )?;
            let rows = st.query_map(params![p, sid, proj, model], |r| {
                Ok(((r.get(0)?, r.get(1)?), (r.get(2)?, r.get(3)?, r.get(4)?)))
            })?;
            for row in rows {
                let (k, v) = row?;
                ev.insert(k, v);
            }
        }
        let mut usage: std::collections::HashMap<(String, String), UsageTotals> =
            std::collections::HashMap::new();
        {
            let mut st = self.conn.prepare(&format!(
                "SELECT provider, session_id, {TOTALS_SQL} FROM usage
                 WHERE (?1 IS NULL OR provider = ?1) AND (?2 IS NULL OR session_id = ?2)
                   AND (?3 IS NULL OR EXISTS (SELECT 1 FROM sessions s WHERE s.provider = usage.provider AND s.id = usage.session_id AND s.project_id = ?3))
                   AND (?4 IS NULL OR model = ?4)
                 GROUP BY provider, session_id"
            ))?;
            let rows = st.query_map(params![p, sid, proj, model], |r| {
                Ok((
                    (r.get::<_, String>(0)?, r.get::<_, String>(1)?),
                    totals_from_row(r, 2)?,
                ))
            })?;
            for row in rows {
                let (k, v) = row?;
                usage.insert(k, v);
            }
        }
        let mut models: std::collections::HashMap<(String, String), Vec<String>> =
            std::collections::HashMap::new();
        {
            // First-seen order, as in usage_rows (timestamp, then request key).
            let mut st = self.conn.prepare(
                "SELECT provider, session_id, model FROM usage
                 WHERE model IS NOT NULL AND (?1 IS NULL OR provider = ?1) AND (?2 IS NULL OR session_id = ?2)
                   AND (?3 IS NULL OR EXISTS (SELECT 1 FROM sessions s WHERE s.provider = usage.provider AND s.id = usage.session_id AND s.project_id = ?3))
                   AND (?4 IS NULL OR model = ?4)
                 GROUP BY provider, session_id, model
                 ORDER BY provider, session_id, MIN(COALESCE(timestamp_utc, '') || char(1) || request_key)",
            )?;
            let rows = st.query_map(params![p, sid, proj, model], |r| {
                Ok((
                    (r.get::<_, String>(0)?, r.get::<_, String>(1)?),
                    r.get::<_, String>(2)?,
                ))
            })?;
            for row in rows {
                let (k, m) = row?;
                models.entry(k).or_default().push(m);
            }
        }
        let mut st = self.conn.prepare(
            "SELECT provider, id, parent_session_id, project_id FROM sessions
             WHERE (?1 IS NULL OR provider = ?1) AND (?2 IS NULL OR id = ?2)
               AND (?3 IS NULL OR project_id = ?3)
               AND (?4 IS NULL OR EXISTS (SELECT 1 FROM usage u WHERE u.provider = sessions.provider AND u.session_id = sessions.id AND u.model = ?4))",
        )?;
        let base = st
            .query_map(params![p, sid, proj, model], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let mut out: Vec<SessionSummary> = base
            .into_iter()
            .map(|(prov, id, parent, project)| {
                let k = (prov, id);
                let (first, last, events) = ev.remove(&k).unwrap_or((None, None, 0));
                SessionSummary {
                    provider: Provider::parse(&k.0).as_str(),
                    parent_session_id: parent,
                    first_timestamp_utc: first,
                    last_timestamp_utc: last,
                    models: models.remove(&k).unwrap_or_default(),
                    events: events as u64,
                    usage: usage.remove(&k).unwrap_or_default(),
                    project_id: project,
                    session_id: k.1,
                }
            })
            .collect();
        // Newest first by first event (NULL last), then id — as before.
        out.sort_by(|a, b| {
            b.first_timestamp_utc
                .cmp(&a.first_timestamp_utc)
                .then_with(|| a.session_id.cmp(&b.session_id))
        });
        Ok(out)
    }

    /// Projects: sessions grouped by salted working-directory fingerprint
    /// (None = unknown), with usage totals and the first/last request time.
    pub fn projects(&self, provider: Option<Provider>) -> Result<Vec<ProjectSummary>> {
        let mut out: BTreeMap<Option<String>, ProjectSummary> = BTreeMap::new();
        let mut st = self.conn.prepare(
            "SELECT project_id, COUNT(*) FROM sessions WHERE (?1 IS NULL OR provider = ?1) GROUP BY project_id",
        )?;
        for row in st.query_map(params![provider.map(|p| p.as_str())], |r| {
            Ok((r.get::<_, Option<String>>(0)?, r.get::<_, i64>(1)?))
        })? {
            let (pid, n) = row?;
            out.insert(
                pid.clone(),
                ProjectSummary {
                    project_id: pid,
                    sessions: n as u64,
                    ..Default::default()
                },
            );
        }
        let mut st = self.conn.prepare(&format!(
            "SELECT s.project_id, MIN(u.timestamp_utc), MAX(u.timestamp_utc), {TOTALS_SQL}
             FROM usage u JOIN sessions s ON s.provider = u.provider AND s.id = u.session_id
             WHERE (?1 IS NULL OR u.provider = ?1) GROUP BY s.project_id"
        ))?;
        for row in st.query_map(params![provider.map(|p| p.as_str())], |r| {
            Ok((
                r.get::<_, Option<String>>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, Option<String>>(2)?,
                totals_from_row(r, 3)?,
            ))
        })? {
            let (pid, first, last, t) = row?;
            let e = out.entry(pid.clone()).or_insert_with(|| ProjectSummary {
                project_id: pid,
                ..Default::default()
            });
            e.first_timestamp_utc = first;
            e.last_timestamp_utc = last;
            e.usage = t;
        }
        let mut v: Vec<ProjectSummary> = out.into_values().collect();
        v.sort_by(|a, b| {
            b.usage
                .total
                .known
                .cmp(&a.usage.total.known)
                .then_with(|| a.project_id.cmp(&b.project_id))
        });
        Ok(v)
    }

    /// Links a session to a task (idempotent). Fails if the session is unknown.
    pub fn link_task(&self, task_id: &str, provider: Provider, session_id: &str) -> Result<()> {
        if task_id.is_empty() || task_id.len() > 128 || task_id.chars().any(char::is_control) {
            return Err(StoreError::Invalid(
                "task id: 1–128 printable characters".into(),
            ));
        }
        let known: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sessions WHERE provider = ?1 AND id = ?2)",
            params![provider.as_str(), session_id],
            |r| r.get(0),
        )?;
        if !known {
            return Err(StoreError::Invalid(format!(
                "no {} session {session_id:?}",
                provider.as_str()
            )));
        }
        self.conn.execute(
            "INSERT OR IGNORE INTO task_sessions(task_id, provider, session_id, linked_at) VALUES (?1, ?2, ?3, ?4)",
            params![task_id, provider.as_str(), session_id, now()],
        )?;
        Ok(())
    }

    pub fn unlink_task(&self, task_id: &str, provider: Provider, session_id: &str) -> Result<bool> {
        Ok(self.conn.execute(
            "DELETE FROM task_sessions WHERE task_id = ?1 AND provider = ?2 AND session_id = ?3",
            params![task_id, provider.as_str(), session_id],
        )? > 0)
    }

    /// (task, provider, session) links, ordered by task.
    pub fn task_links(&self) -> Result<Vec<(String, String, String)>> {
        let mut st = self
            .conn
            .prepare("SELECT task_id, provider, session_id FROM task_sessions ORDER BY task_id, provider, session_id")?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Records a recall review: the rules whose waste the tool missed (empty = none missed).
    pub fn review_session(
        &self,
        provider: Provider,
        session_id: &str,
        missed: &[String],
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO session_reviews(provider, session_id, missed_json, reviewed_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(provider, session_id) DO UPDATE SET missed_json = excluded.missed_json, reviewed_at = excluded.reviewed_at",
            params![provider.as_str(), session_id, serde_json::to_string(missed)?, now()],
        )?;
        Ok(())
    }

    /// (provider, session, missed rules) for every reviewed session.
    pub fn session_reviews(&self) -> Result<Vec<(String, String, Vec<String>)>> {
        let mut st = self
            .conn
            .prepare("SELECT provider, session_id, missed_json FROM session_reviews ORDER BY provider, session_id")?;
        let rows = st.query_map([], |r| {
            let j: String = r.get(2)?;
            Ok((
                r.get(0)?,
                r.get(1)?,
                serde_json::from_str(&j).unwrap_or_default(),
            ))
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Tool calls per session (sessions without any are absent).
    pub fn tool_call_counts(&self) -> Result<std::collections::HashMap<String, u64>> {
        let mut st = self.conn.prepare(
            "SELECT session_id, COUNT(*) FROM events WHERE type = 'TOOL_CALL' GROUP BY session_id",
        )?;
        let rows = st.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64))
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Models seen in usage, with request counts (most used first).
    pub fn models(&self) -> Result<Vec<(String, u64)>> {
        let mut st = self.conn.prepare(
            "SELECT model, COUNT(*) FROM usage WHERE model IS NOT NULL GROUP BY model ORDER BY 2 DESC, 1",
        )?;
        let rows = st.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64))
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn import_diagnostics(&self) -> Result<Diagnostics> {
        let mut st = self
            .conn
            .prepare("SELECT diagnostics_json FROM import_cursors")?;
        let mut d = Diagnostics::default();
        for row in st.query_map([], |r| r.get::<_, String>(0))? {
            d.merge(&serde_json::from_str(&row?)?);
        }
        Ok(d)
    }

    /// Reads the original log line behind an event, **for display only**.
    /// Nothing read here is stored. Returns `None` if the source file is
    /// gone, changed, or the offset no longer points at a record.
    pub fn read_event_record(&self, event_id: &str) -> Result<Option<(String, String)>> {
        let row: Option<(String, Option<i64>, i64, String)> = self
            .conn
            .query_row(
                "SELECT s.path, e.record_offset, s.head_len, s.head_digest
                 FROM events e JOIN sources s ON s.id = e.source_id WHERE e.event_id = ?1",
                [event_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let Some((path, Some(offset), head_len, head_digest)) = row else {
            return Ok(None);
        };
        let p = Path::new(&path);
        let Ok(meta) = std::fs::symlink_metadata(p) else {
            return Ok(None);
        };
        if meta.file_type().is_symlink() {
            return Ok(None);
        }
        let mut file = File::open(p)?;
        if meta.len() < head_len as u64 || read_head(&mut file, head_len as u64)? != head_digest {
            return Ok(None); // file replaced since import: offsets are meaningless
        }
        let mut reader: Box<dyn Read> = if is_zst(p) {
            file.seek(SeekFrom::Start(0))?;
            let mut z = ZstReader::new(BufReader::new(file))?;
            std::io::copy(&mut (&mut z).take(offset as u64), &mut std::io::sink())?;
            Box::new(z)
        } else {
            file.seek(SeekFrom::Start(offset as u64))?;
            Box::new(file)
        };
        let mut line = Vec::new();
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            match buf[..n].iter().position(|&b| b == b'\n') {
                Some(i) => {
                    line.extend_from_slice(&buf[..i]);
                    break;
                }
                None => line.extend_from_slice(&buf[..n]),
            }
            if line.len() > MAX_LINE_BYTES {
                return Ok(None);
            }
        }
        Ok(Some((path, String::from_utf8_lossy(&line).into_owned())))
    }

    pub fn source_count(&self) -> Result<u64> {
        let n: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM sources", [], |r| r.get(0))?;
        Ok(n as u64)
    }
}

/// Digest of the first `len` bytes, streamed (len can be a whole archive).
/// Same output as `hex_digest` over those bytes.
fn read_head(file: &mut File, len: u64) -> Result<String> {
    use sha2::{Digest, Sha256};
    file.seek(SeekFrom::Start(0))?;
    let mut h = Sha256::new();
    let mut limited = (&mut *file).take(len);
    let mut buf = vec![0u8; 64 * 1024];
    let mut got = 0u64;
    loop {
        let n = limited.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        got += n as u64;
    }
    if got < len {
        return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into());
    }
    Ok(h.finalize()
        .iter()
        .take(16)
        .map(|b| format!("{b:02x}"))
        .collect())
}

fn is_zst(p: &Path) -> bool {
    p.to_string_lossy().ends_with(".jsonl.zst")
}

fn is_log_file(p: &Path) -> bool {
    p.extension().is_some_and(|x| x == "jsonl") || is_zst(p)
}

/// Streaming zstd decoder that also handles archives made of several frames.
struct ZstReader {
    dec: Option<StreamingDecoder<BufReader<File>, FrameDecoder>>,
}

fn zst_err(e: impl std::fmt::Display) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, format!("zstd: {e}"))
}

impl ZstReader {
    fn new(inner: BufReader<File>) -> std::io::Result<Self> {
        Ok(ZstReader {
            dec: Some(StreamingDecoder::new(inner).map_err(zst_err)?),
        })
    }
}

impl Read for ZstReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        loop {
            let Some(dec) = self.dec.as_mut() else {
                return Ok(0);
            };
            let n = dec.read(buf)?;
            if n > 0 || buf.is_empty() {
                return Ok(n);
            }
            // Frame finished: continue with the next frame, if any.
            let mut inner = self
                .dec
                .take()
                .map(StreamingDecoder::into_inner)
                .unwrap_or_else(|| unreachable!());
            if inner.fill_buf()?.is_empty() {
                return Ok(0);
            }
            self.dec = Some(StreamingDecoder::new(inner).map_err(zst_err)?);
        }
    }
}

fn commit_output(
    tx: &Transaction,
    _provider: Provider, // rows carry their own provider (AIR files mix providers)
    out: &Output,
    rep: &mut ImportReport,
) -> Result<()> {
    for s in &out.sessions {
        tx.execute(
            "INSERT INTO sessions(provider, id, parent_session_id) VALUES (?1, ?2, ?3)
             ON CONFLICT(provider, id) DO UPDATE SET
               parent_session_id = COALESCE(sessions.parent_session_id, excluded.parent_session_id)",
            params![s.provider.as_str(), s.session_id, s.parent_session_id],
        )?;
    }
    for e in &out.events {
        // Records that appear before any session id still need a session row.
        tx.execute(
            "INSERT OR IGNORE INTO sessions(provider, id) VALUES (?1, ?2)",
            params![e.provider.as_str(), e.session_id],
        )?;
        let n = tx.execute(
            "INSERT OR IGNORE INTO events(event_id, provider, session_id, type, timestamp_utc, sequence,
               turn_id, request_id, tool_call_id, source_id, record_offset, provenance, payload_json, quality_flags_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            params![
                e.event_id,
                e.provider.as_str(),
                e.session_id,
                e.event_type.as_str(),
                e.timestamp_utc,
                to_i(e.sequence),
                e.turn_id,
                e.request_id,
                e.tool_call_id,
                e.source_ref.source_id,
                to_i(e.source_ref.record_offset),
                serde_json::to_value(e.provenance)?.as_str().unwrap_or("unknown"),
                e.payload.to_string(),
                serde_json::to_string(&e.quality_flags)?,
            ],
        )?;
        rep.events_inserted += n as u64;
        if let Some(pid) = &e.project_id {
            tx.execute(
                "UPDATE sessions SET project_id = ?3 WHERE provider = ?1 AND id = ?2 AND project_id IS NULL",
                params![e.provider.as_str(), e.session_id, pid],
            )?;
        }
        if n > 0 {
            rep.touch(&e.session_id);
        }
    }
    for u in &out.usages {
        let existing: Option<(Option<i64>, String)> = tx
            .query_row(
                "SELECT output_total, quality_flags_json FROM usage WHERE provider = ?1 AND request_key = ?2",
                params![u.provider.as_str(), u.request_key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let mut flags = u.quality_flags.clone();
        match existing {
            None => rep.usage_inserted += 1,
            Some((old_out, old_flags)) => {
                // Same request seen again. Keep the later stream snapshot
                // (larger output) if it grew; otherwise it is a duplicate.
                if to_i(u.output_total) > old_out {
                    let old: Vec<String> = serde_json::from_str(&old_flags).unwrap_or_default();
                    for f in old.into_iter().chain(["dedup_updated".to_owned()]) {
                        if !flags.contains(&f) {
                            flags.push(f);
                        }
                    }
                    rep.usage_updated += 1;
                } else {
                    rep.usage_duplicates += 1;
                    continue;
                }
            }
        }
        rep.touch(&u.session_id);
        tx.execute(
            "INSERT INTO usage(provider, request_key, session_id, agent_id, timestamp_utc, model,
               input_uncached, input_cache_read, input_cache_write, output_total, reasoning_subset, raw_total,
               source_mode, source_id, record_offset, quality_flags_json, turn_id,
               cache_write_1h, speed, inference_geo)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20)
             ON CONFLICT(provider, request_key) DO UPDATE SET
               agent_id = excluded.agent_id,
               -- a request starts at its earliest observed line (stream updates come later)
               timestamp_utc = CASE WHEN usage.timestamp_utc IS NULL
                                      OR excluded.timestamp_utc < usage.timestamp_utc
                                    THEN excluded.timestamp_utc ELSE usage.timestamp_utc END,
               model = excluded.model,
               input_uncached = excluded.input_uncached, input_cache_read = excluded.input_cache_read,
               input_cache_write = excluded.input_cache_write, output_total = excluded.output_total,
               reasoning_subset = excluded.reasoning_subset, raw_total = excluded.raw_total,
               source_id = excluded.source_id, record_offset = excluded.record_offset,
               quality_flags_json = excluded.quality_flags_json,
               turn_id = COALESCE(excluded.turn_id, usage.turn_id),
               cache_write_1h = excluded.cache_write_1h, speed = excluded.speed,
               inference_geo = excluded.inference_geo",
            params![
                u.provider.as_str(),
                u.request_key,
                u.session_id,
                u.agent_id,
                u.timestamp_utc,
                u.model,
                to_i(u.input_uncached),
                to_i(u.input_cache_read),
                to_i(u.input_cache_write),
                to_i(u.output_total),
                to_i(u.reasoning_subset),
                to_i(u.raw_total),
                serde_json::to_value(u.source_mode)?.as_str().unwrap_or("delta"),
                u.source_ref.source_id,
                to_i(u.source_ref.record_offset),
                serde_json::to_string(&flags)?,
                u.turn_id,
                to_i(u.cache_write_1h),
                u.speed,
                u.inference_geo,
            ],
        )?;
    }
    Ok(())
}

/// Lists `*.jsonl` files under `root`, never following symlinks and never
/// descending deeper than a fixed depth.
pub fn discover(root: &Path) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if depth > 0 => {
                let _ = e; // unreadable subdirectory: skip
                continue;
            }
            Err(e) => return Err(e.into()),
        };
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            let p = entry.path();
            if ft.is_dir() && depth < MAX_DISCOVERY_DEPTH {
                stack.push((p, depth + 1));
            } else if ft.is_file() && is_log_file(&p) {
                out.push(p);
            }
        }
    }
    out.sort();
    Ok(out)
}
