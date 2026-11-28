//! Deleting Token Autopsy's own data (AGENTS.md §3 Settings & Data Health,
//! §7 `data purge`): preview, then confirm, in one transaction.
//!
//! * Only rows in this database are deleted. Source logs are never touched.
//! * Every purge is previewed first. The preview returns a confirmation
//!   token that hashes the scope and the counts; applying needs that token,
//!   so what is deleted is exactly what was previewed (a changed database
//!   gives a new token and the apply is refused).
//! * Purging by agent or everything also forgets the import cursors of the
//!   affected log files, so a later `scan` imports them again from the start
//!   (without that, a re-scan would skip them). Purging one session or
//!   rows before a date keeps the cursors: those rows stay deleted.

use rusqlite::{Transaction, params};
use serde::Serialize;
use token_autopsy_adapters::hex_digest;
use token_autopsy_air::Provider;

use crate::{Result, Store, StoreError};

#[derive(Debug, Clone, Default, Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct PurgeScope {
    /// Only this agent's data.
    #[serde(default)]
    pub agent: Option<String>,
    /// Only this session.
    #[serde(default)]
    pub session_id: Option<String>,
    /// Only events and usage strictly before this UTC day (`YYYY-MM-DD`).
    /// Rows without a timestamp are kept.
    #[serde(default)]
    pub before: Option<String>,
    /// Only sessions of this project (salted working-directory fingerprint).
    #[serde(default)]
    pub project: Option<String>,
    /// Everything imported (all agents). Local labels, acceptance specs,
    /// experiments and authorized folders are kept unless `everything`.
    #[serde(default)]
    pub all: bool,
    /// Also delete local labels, acceptance specs and results, experiments
    /// and the list of authorized folders.
    #[serde(default)]
    pub everything: bool,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct PurgeCounts {
    pub sessions: u64,
    pub events: u64,
    pub usage: u64,
    /// Log files whose import cursor is forgotten (re-imported on the next scan).
    pub cursors_forgotten: u64,
    pub labels: u64,
    pub acceptance_specs: u64,
    pub experiment_batches: u64,
    pub authorized_folders: u64,
    /// Rows kept because they have no timestamp (only with `before`).
    pub untimed_kept: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct PurgePlan {
    pub scope: PurgeScope,
    pub counts: PurgeCounts,
    pub confirm_token: String,
    pub notes: Vec<String>,
}

impl PurgeScope {
    pub fn validate(&self) -> std::result::Result<Option<Provider>, String> {
        let narrow = self.agent.is_some()
            || self.session_id.is_some()
            || self.before.is_some()
            || self.project.is_some();
        if self.project.as_deref().is_some_and(|p| {
            p.is_empty() || p.len() > 64 || !p.bytes().all(|b| b.is_ascii_alphanumeric())
        }) {
            return Err("project: invalid id".into());
        }
        let wide = self.all || self.everything;
        if narrow == wide {
            return Err(
                "choose either all/everything, or at least one of agent, session, before".into(),
            );
        }
        let provider = match self.agent.as_deref() {
            None => None,
            Some("codex") => Some(Provider::Codex),
            Some("claude" | "claude_code") => Some(Provider::ClaudeCode),
            Some("air" | "other") => Some(Provider::Other),
            Some(o) => return Err(format!("unknown agent {o:?}")),
        };
        if let Some(d) = &self.before {
            let ok = d.len() == 10
                && token_autopsy_air::parse_rfc3339_ms(&format!("{d}T00:00:00Z")).is_some();
            if !ok {
                return Err(format!(
                    "before: expected a date like 2026-11-27, got {d:?}"
                ));
            }
        }
        if self
            .session_id
            .as_deref()
            .is_some_and(|s| s.is_empty() || s.len() > 256)
        {
            return Err("session: invalid id".into());
        }
        Ok(provider)
    }

    /// SQL condition on events/usage rows (columns provider, session_id, timestamp_utc).
    fn row_where(&self, p: Option<Provider>) -> (String, Vec<String>) {
        if self.all || self.everything {
            return ("1".into(), vec![]);
        }
        let mut c = Vec::new();
        let mut v = Vec::new();
        if let Some(p) = p {
            v.push(p.as_str().to_owned());
            c.push(format!("provider = ?{}", v.len()));
        }
        if let Some(s) = &self.session_id {
            v.push(s.clone());
            c.push(format!("session_id = ?{}", v.len()));
        }
        if let Some(pid) = &self.project {
            v.push(pid.clone());
            c.push(format!(
                "(provider || char(0) || session_id) IN (SELECT provider || char(0) || id FROM sessions WHERE project_id = ?{})",
                v.len()
            ));
        }
        if let Some(d) = &self.before {
            v.push(format!("{d}T00:00:00"));
            c.push(format!(
                "(timestamp_utc IS NOT NULL AND timestamp_utc < ?{})",
                v.len()
            ));
        }
        (c.join(" AND "), v)
    }
}

fn count(tx: &Transaction, sql: &str, v: &[String]) -> Result<u64> {
    let n: i64 = tx.query_row(sql, rusqlite::params_from_iter(v.iter()), |r| r.get(0))?;
    Ok(n as u64)
}

fn token(scope: &PurgeScope, c: &PurgeCounts) -> String {
    let s = serde_json::json!({ "scope": scope, "counts": c }).to_string();
    hex_digest(s.as_bytes())[..16].to_owned()
}

impl Store {
    /// Counts what `purge` would delete, inside a transaction that is rolled back.
    pub fn purge_preview(&mut self, scope: &PurgeScope) -> Result<PurgePlan> {
        let p = scope.validate().map_err(StoreError::Invalid)?;
        let tx = self.conn.transaction()?;
        let counts = run(&tx, scope, p)?;
        tx.rollback()?;
        let mut notes = vec!["Only Token Autopsy's own database rows are deleted; your agent log files are never touched.".to_owned()];
        if counts.cursors_forgotten > 0 {
            notes.push("The next scan imports the affected log files again from the start.".into());
        } else if counts.events + counts.usage > 0 {
            notes.push("Import cursors are kept, so a re-scan does not bring these rows back; only new log lines are imported.".into());
        }
        if counts.untimed_kept > 0 {
            notes.push(format!(
                "{} rows without a timestamp are kept.",
                counts.untimed_kept
            ));
        }
        Ok(PurgePlan {
            scope: scope.clone(),
            confirm_token: token(scope, &counts),
            counts,
            notes,
        })
    }

    /// Deletes the previewed rows if `confirm_token` still matches.
    pub fn purge(&mut self, scope: &PurgeScope, confirm_token: &str) -> Result<PurgeCounts> {
        let p = scope.validate().map_err(StoreError::Invalid)?;
        let tx = self.conn.transaction()?;
        let counts = run(&tx, scope, p)?;
        if token(scope, &counts) != confirm_token {
            tx.rollback()?;
            return Err(StoreError::Invalid(
                "the data changed since the preview (or the token is wrong); preview again".into(),
            ));
        }
        tx.commit()?;
        Ok(counts)
    }

    /// `retention_days` setting: None = keep everything.
    pub fn retention_days(&self) -> Result<Option<u32>> {
        let v: Option<String> = rusqlite::OptionalExtension::optional(self.conn.query_row(
            "SELECT value FROM settings WHERE key = 'retention_days'",
            [],
            |r| r.get(0),
        ))?;
        Ok(v.and_then(|s| s.parse().ok()))
    }

    pub fn set_retention_days(&self, days: Option<u32>) -> Result<()> {
        match days {
            Some(d) if (1..=36_500).contains(&d) => {
                self.conn.execute(
                    "INSERT INTO settings(key, value) VALUES ('retention_days', ?1)
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                    [d.to_string()],
                )?;
            }
            Some(_) => return Err(StoreError::Invalid("retention must be 1–36500 days".into())),
            None => {
                self.conn
                    .execute("DELETE FROM settings WHERE key = 'retention_days'", [])?;
            }
        }
        Ok(())
    }

    /// Deletes events and usage older than the retention period (relative to
    /// `today`, a day number). Returns what was deleted, or None when no
    /// retention is set.
    pub fn apply_retention(&mut self, today_day: i64) -> Result<Option<PurgeCounts>> {
        let Some(days) = self.retention_days()? else {
            return Ok(None);
        };
        let scope = PurgeScope {
            before: Some(day_string(today_day - i64::from(days))),
            ..Default::default()
        };
        let plan = self.purge_preview(&scope)?;
        if plan.counts.events + plan.counts.usage == 0 {
            return Ok(Some(PurgeCounts::default()));
        }
        Ok(Some(self.purge(&scope, &plan.confirm_token)?))
    }

    /// Log files whose data a rebuild would re-read, and how many of them no
    /// longer exist (their data would be lost by a rebuild).
    pub fn rebuild_preview(&self) -> Result<(u64, u64)> {
        let mut st = self.conn.prepare("SELECT path FROM sources")?;
        let paths: Vec<String> = st
            .query_map([], |r| r.get(0))?
            .collect::<std::result::Result<_, _>>()?;
        let missing = paths
            .iter()
            .filter(|p| !std::path::Path::new(p).is_file())
            .count();
        Ok((paths.len() as u64, missing as u64))
    }

    /// Drops all imported rows and cursors (labels, specs, experiments and
    /// authorized folders stay). The caller re-scans the authorized folders.
    pub fn clear_imported(&mut self) -> Result<()> {
        let tx = self.conn.transaction()?;
        for t in ["events", "usage", "sessions", "import_cursors", "sources"] {
            tx.execute(&format!("DELETE FROM {t}"), [])?;
        }
        tx.commit()?;
        Ok(())
    }
}

/// Today's UTC day number (days since 1970-01-01).
pub fn today_day() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
        .div_euclid(86_400)
}

pub fn day_string(n: i64) -> String {
    let z = n + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Performs the deletion inside `tx` and returns the counts.
fn run(tx: &Transaction, scope: &PurgeScope, p: Option<Provider>) -> Result<PurgeCounts> {
    let mut c = PurgeCounts::default();
    let (w, v) = scope.row_where(p);
    if scope.before.is_some() {
        let (w2, v2) = PurgeScope {
            before: None,
            ..scope.clone()
        }
        .row_where(p);
        let w2 = if w2.is_empty() { "1".into() } else { w2 };
        c.untimed_kept = count(
            tx,
            &format!("SELECT COUNT(*) FROM events WHERE ({w2}) AND timestamp_utc IS NULL"),
            &v2,
        )? + count(
            tx,
            &format!("SELECT COUNT(*) FROM usage WHERE ({w2}) AND timestamp_utc IS NULL"),
            &v2,
        )?;
    }
    let sessions_before = count(tx, "SELECT COUNT(*) FROM sessions", &[])?;
    c.events = tx.execute(
        &format!("DELETE FROM events WHERE {w}"),
        rusqlite::params_from_iter(v.iter()),
    )? as u64;
    c.usage = tx.execute(
        &format!("DELETE FROM usage WHERE {w}"),
        rusqlite::params_from_iter(v.iter()),
    )? as u64;
    // Sessions with nothing left.
    tx.execute(
        "DELETE FROM sessions WHERE NOT EXISTS (SELECT 1 FROM events e WHERE e.provider = sessions.provider AND e.session_id = sessions.id)
           AND NOT EXISTS (SELECT 1 FROM usage u WHERE u.provider = sessions.provider AND u.session_id = sessions.id)",
        [],
    )?;
    c.sessions = sessions_before - count(tx, "SELECT COUNT(*) FROM sessions", &[])?;

    let forget_cursors = scope.all
        || scope.everything
        || (p.is_some()
            && scope.session_id.is_none()
            && scope.before.is_none()
            && scope.project.is_none());
    if forget_cursors {
        c.cursors_forgotten = match p.filter(|_| !(scope.all || scope.everything)) {
            Some(p) => tx.execute(
                "DELETE FROM sources WHERE provider = ?1",
                params![p.as_str()],
            )?,
            None => tx.execute("DELETE FROM sources", [])?,
        } as u64;
    }
    if scope.everything {
        c.labels = tx.execute("DELETE FROM user_feedback", [])? as u64;
        c.experiment_batches = count(tx, "SELECT COUNT(*) FROM experiment_batches", &[])?;
        tx.execute("DELETE FROM experiment_manifests", [])?; // cascades to batches and runs
        c.acceptance_specs = tx.execute("DELETE FROM acceptance_specs", [])? as u64;
        c.authorized_folders = tx.execute("DELETE FROM authorized_roots", [])? as u64;
        tx.execute("DELETE FROM task_sessions", [])?;
        tx.execute("DELETE FROM session_reviews", [])?;
        tx.execute("DELETE FROM settings WHERE key = 'retention_days'", [])?;
    }
    Ok(c)
}
