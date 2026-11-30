//! Manual live import (AGENTS.md v1.1 §6.5, ADR-0020): the user runs their own
//! agent CLI by hand, once per planned run, and Token Autopsy measures the
//! resulting session logs with the same pipeline as replay. No model is ever
//! started by Token Autopsy.
//!
//! Runs file (`token-autopsy-runs/1`), next to or below the manifest's folder:
//!
//! ```json
//! {"schema": "token-autopsy-runs/1", "manifest": "manifest.json",
//!  "provider": "claude_code",
//!  "runs": [{"arm_id": "A", "session_id": "…"},
//!           {"arm_id": "B", "trace": "logs/b1.jsonl"}]}
//! ```
//!
//! Each run names either a `session_id` already imported with `scan` (read
//! from the user's database, which needs no new file access) or a `trace` file
//! inside the runs file's folder.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::json;
use token_autopsy_air::Provider;
use token_autopsy_analysis::pricing::PriceTable;
use token_autopsy_store::{Filter, Store};

use crate::record::manifest_record;
use crate::replay::{RunResult, measure, to_json};
use crate::{Loaded, Slot, load, now_rfc3339, resolve_inside};

pub const RUNS_SCHEMA: &str = "token-autopsy-runs/1";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManualRun {
    pub arm_id: String,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub trace: Option<String>,
    /// The folder the agent worked in, for `benchmark verify`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    /// Acceptance checked by the trusted runner in `workspace` after the
    /// session (written by `benchmark verify`). It takes precedence over
    /// checks observed in the log, which only match the exact command text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified: Option<Verified>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Verified {
    /// RFC 3339 time of the runner check.
    pub at: String,
    /// check_id → passed (`null` = ran, outcome unknown).
    pub checks: BTreeMap<String, Option<bool>>,
}

/// Replaces a run's acceptance status with the runner's. Runs that errored,
/// were censored or cancelled keep their status: a later check does not
/// undo a budget stop.
pub fn apply_verified(
    mut r: RunResult,
    spec: &token_autopsy_analysis::progress::AcceptanceSpec,
    v: &Verified,
) -> RunResult {
    use crate::replay::Status;
    use token_autopsy_analysis::progress::{CheckResult, Provenance};
    if !matches!(
        r.status,
        Status::Succeeded | Status::Failed | Status::Unverified
    ) {
        return r;
    }
    let results: Vec<CheckResult> = v
        .checks
        .iter()
        .map(|(id, passed)| CheckResult {
            check_id: id.clone(),
            passed: *passed,
            at: Some(v.at.clone()),
            at_ms: token_autopsy_air::parse_rfc3339_ms(&v.at),
            provenance: Provenance::Runner,
            evidence: format!("runner:{}", v.at),
        })
        .collect();
    // Any failed runner check fails the run, required or not: `frozen` is
    // optional only because a log cannot show it, and a runner can.
    let status = if v.checks.values().any(|p| *p == Some(false)) {
        Status::Failed
    } else {
        crate::replay::final_status(spec, &results)
    };
    r.tokens_to_acceptance = match status {
        // A pass seen in the log is earlier than the runner's; otherwise the
        // whole session counts, since the runner checked after it ended.
        Status::Succeeded => r.tokens_to_acceptance.or(Some(r.tokens_known)),
        _ => None,
    };
    if status != r.status {
        let msg = format!(
            "acceptance verified by the runner after the session: {} (log alone: {})",
            status.as_str(),
            r.status.as_str()
        );
        r.note = if r.note.is_empty() {
            msg
        } else {
            format!("{}; {msg}", r.note)
        };
    }
    r.status = status;
    r
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunsFile {
    pub schema: String,
    /// Manifest path, relative to the runs file.
    pub manifest: String,
    /// Needed when any run uses `trace`.
    #[serde(default)]
    pub provider: Option<String>,
    pub runs: Vec<ManualRun>,
}

impl RunsFile {
    pub fn parse(text: &str) -> Result<Self, String> {
        let f: RunsFile = serde_json::from_str(text).map_err(|e| format!("runs file: {e}"))?;
        if f.schema != RUNS_SCHEMA {
            return Err(format!("runs file: schema must be {RUNS_SCHEMA:?}"));
        }
        if f.runs.is_empty() || f.runs.len() > 8000 {
            return Err("runs file: 1–8000 runs are needed".into());
        }
        let mut seen = BTreeSet::new();
        for (i, r) in f.runs.iter().enumerate() {
            match (&r.session_id, &r.trace) {
                (Some(s), None) if !s.trim().is_empty() && s.len() <= 256 => {
                    if !seen.insert(format!("s:{s}")) {
                        return Err(format!("runs file: session {s:?} is listed twice"));
                    }
                }
                (None, Some(t)) => {
                    if !seen.insert(format!("t:{t}")) {
                        return Err(format!("runs file: trace {t:?} is listed twice"));
                    }
                }
                _ => {
                    return Err(format!(
                        "runs file: run {} needs exactly one of session_id or trace",
                        i + 1
                    ));
                }
            }
        }
        if f.runs.iter().any(|r| r.trace.is_some())
            && !matches!(f.provider.as_deref(), Some("claude_code" | "codex"))
        {
            return Err(
                "runs file: provider must be \"claude_code\" or \"codex\" when traces are used"
                    .into(),
            );
        }
        Ok(f)
    }
}

pub struct Imported {
    pub batch_id: String,
    pub runs: Vec<RunResult>,
    pub registered_before_runs: bool,
    pub order_note: Option<String>,
}

/// Checks how the arms were ordered in time. Blocks (all of one arm, then
/// all of another) do not control for time effects.
fn order_note(runs: &[RunResult]) -> Option<String> {
    let mut timed: Vec<(i64, &str)> = runs
        .iter()
        .filter_map(|r| r.started_ms.map(|t| (t, r.arm_id.as_str())))
        .collect();
    if timed.len() < 2 {
        return Some("run order unknown (no timestamps)".into());
    }
    timed.sort();
    let switches = timed.windows(2).filter(|w| w[0].1 != w[1].1).count();
    let arms = timed.iter().map(|x| x.1).collect::<BTreeSet<_>>().len();
    if switches < arms {
        Some("the arms were run in blocks, not interleaved: time effects (model or service changes) are not controlled".into())
    } else {
        None
    }
}

/// Imports a runs file: validates it against its manifest, measures every
/// run, records planned-but-missing runs as `cancelled`, and stores a
/// `live` batch with metadata.
pub fn import(store: &Store, runs_path: &Path, prices: &PriceTable) -> Result<Imported, String> {
    let meta = std::fs::metadata(runs_path).map_err(|e| format!("{}: {e}", runs_path.display()))?;
    if meta.len() > 1024 * 1024 {
        return Err("runs file larger than 1 MiB".into());
    }
    let text = std::fs::read_to_string(runs_path).map_err(|e| e.to_string())?;
    let file = RunsFile::parse(&text)?;
    let dir = runs_path
        .parent()
        .unwrap_or(Path::new("."))
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let loaded: Loaded = load(&resolve_inside(&dir, &file.manifest)?)?;
    import_runs(store, &loaded, &file, Some(&dir), &text, prices)
}

/// Imports runs that name sessions already in the database only (used by
/// the Web page, which never sends file paths). `loaded` comes from a
/// registered manifest.
pub fn import_sessions(
    store: &Store,
    loaded: &Loaded,
    runs: Vec<ManualRun>,
    prices: &PriceTable,
) -> Result<Imported, String> {
    if runs.iter().any(|r| r.trace.is_some()) {
        return Err("only session IDs can be imported here".into());
    }
    let file = RunsFile {
        schema: RUNS_SCHEMA.into(),
        manifest: String::new(),
        provider: None,
        runs,
    };
    let text = serde_json::to_string(&file).map_err(|e| e.to_string())?;
    let file = RunsFile::parse(&text)?;
    import_runs(store, loaded, &file, None, &text, prices)
}

fn import_runs(
    store: &Store,
    loaded: &Loaded,
    file: &RunsFile,
    dir: Option<&Path>,
    text: &str,
    prices: &PriceTable,
) -> Result<Imported, String> {
    let m = &loaded.manifest;
    let arms: BTreeSet<&str> = m.arms.iter().map(|a| a.arm_id.as_str()).collect();
    let mut per_arm: BTreeMap<&str, u32> = BTreeMap::new();
    for r in &file.runs {
        if !arms.contains(r.arm_id.as_str()) {
            return Err(format!("runs file: manifest has no arm {:?}", r.arm_id));
        }
        let n = per_arm.entry(r.arm_id.as_str()).or_insert(0);
        *n += 1;
        if *n > m.repeats {
            return Err(format!(
                "runs file: arm {} has more runs than the manifest's repeats ({})",
                r.arm_id, m.repeats
            ));
        }
    }

    // Measure each run.
    let provider = file.provider.as_deref().map(Provider::parse);
    let mut next_repeat: BTreeMap<&str, u32> = BTreeMap::new();
    let mut runs = Vec::new();
    for (i, r) in file.runs.iter().enumerate() {
        let rep = next_repeat.entry(r.arm_id.as_str()).or_insert(0);
        let slot = Slot {
            seq: i as u32,
            arm_id: r.arm_id.clone(),
            repeat: *rep,
        };
        *rep += 1;
        let result = if let Some(sid) = &r.session_id {
            let f = Filter {
                session_id: Some(sid.clone()),
                ..Default::default()
            };
            match store.event_count(&f) {
                Ok(0) => {
                    return Err(format!(
                        "session {sid} is not in the database (run `token-autopsy scan` first)"
                    ));
                }
                Ok(_) => measure(store, &f, loaded, &slot, prices),
                Err(e) => return Err(e.to_string()),
            }
        } else {
            let rel = r.trace.as_deref().expect("validated");
            let dir = dir.ok_or("trace files can only be imported from the CLI")?;
            let path = resolve_inside(dir, rel)?;
            let mut tmp = Store::open_in_memory().map_err(|e| e.to_string())?;
            tmp.ingest_file(provider.expect("validated"), &path)
                .map_err(|e| format!("{rel}: {e}"))?;
            let mut res = measure(&tmp, &Filter::default(), loaded, &slot, prices);
            let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
            res.input_digest = Some(crate::digest_hex(&bytes, 16));
            res
        };
        let result = match &r.verified {
            Some(v) => apply_verified(result, &loaded.spec, v),
            None => result,
        };
        runs.push(result);
    }
    // Planned runs that were not done still count in the denominator.
    let mut seq = runs.len() as u32;
    for a in &m.arms {
        let done = per_arm.get(a.arm_id.as_str()).copied().unwrap_or(0);
        for rep in done..m.repeats {
            let slot = Slot {
                seq,
                arm_id: a.arm_id.clone(),
                repeat: rep,
            };
            seq += 1;
            runs.push(RunResult::cancelled(
                &slot,
                "planned in the manifest but not imported",
            ));
        }
    }

    // Was the manifest registered (stored) before the first run started?
    let e = |x: token_autopsy_store::StoreError| x.to_string();
    let registered_at = store.manifest_created_at(&loaded.manifest_id).map_err(e)?;
    let first_run = runs.iter().filter_map(|r| r.started_ms).min();
    let registered_before_runs =
        matches!((registered_at, first_run), (Some(reg), Some(first)) if reg * 1000 < first);
    let note = order_note(&runs);

    store
        .save_manifest(
            &loaded.manifest_id,
            &m.experiment_id,
            &manifest_record(loaded).to_string(),
        )
        .map_err(e)?;
    let started_at = now_rfc3339();
    let compact: String = started_at.chars().filter(char::is_ascii_digit).collect();
    let mut batch_id = format!("{}-live-{compact}", m.experiment_id);
    let existing: BTreeSet<String> = store
        .batches()
        .map_err(e)?
        .into_iter()
        .map(|b| b.batch_id)
        .collect();
    let mut n = 1;
    while existing.contains(&batch_id) {
        n += 1;
        batch_id = format!("{}-live-{compact}-{n}", m.experiment_id);
    }
    let meta = json!({
        "import": "manual",
        "runs_file_digest": crate::digest_hex(text.as_bytes(), 16),
        "registered_before_runs": registered_before_runs,
        "order_note": note,
    });
    store
        .create_batch(
            &batch_id,
            &loaded.manifest_id,
            "live",
            &started_at,
            Some(&meta.to_string()),
        )
        .map_err(e)?;
    for r in &runs {
        store
            .add_run(
                &batch_id,
                r.seq,
                &r.arm_id,
                r.repeat,
                r.status.as_str(),
                &to_json(r).to_string(),
            )
            .map_err(e)?;
    }
    store
        .finish_batch(
            &batch_id,
            "finished",
            &now_rfc3339(),
            Some("manual live import"),
        )
        .map_err(e)?;
    Ok(Imported {
        batch_id,
        runs,
        registered_before_runs,
        order_note: note,
    })
}

/// Stores a manifest now, so that later runs can show it was registered
/// before they started (pre-registration). Returns false if it was stored before.
pub fn register(store: &Store, loaded: &Loaded) -> Result<bool, String> {
    store
        .save_manifest(
            &loaded.manifest_id,
            &loaded.manifest.experiment_id,
            &manifest_record(loaded).to_string(),
        )
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::replay::Status;
    use token_autopsy_analysis::progress::AcceptanceSpec;

    const SPEC: &str = r#"{"schema":"token-autopsy-acceptance/1","task_id":"T",
      "checks":[
        {"check_id":"done","description":"d","weight":3,"required":true,
         "observe":{"command":"python -m unittest"},
         "runner":{"argv":["python","-m","unittest"],"timeout_s":60},"expected_exit_code":0},
        {"check_id":"frozen","description":"f","weight":1,
         "runner":{"argv":["python","tools/check_frozen.py"],"timeout_s":60},"expected_exit_code":0}]}"#;

    fn spec() -> AcceptanceSpec {
        AcceptanceSpec::parse(SPEC).unwrap()
    }

    fn run(status: Status) -> RunResult {
        let slot = Slot {
            seq: 0,
            arm_id: "A".into(),
            repeat: 0,
        };
        let mut r = RunResult::cancelled(&slot, "");
        r.status = status;
        r.note.clear();
        r.tokens_known = 380_500;
        r
    }

    fn verified(done: Option<bool>, frozen: Option<bool>) -> Verified {
        let mut checks = BTreeMap::new();
        checks.insert("done".into(), done);
        if let Some(f) = frozen {
            checks.insert("frozen".into(), Some(f));
        }
        Verified {
            at: "2026-11-30T09:00:00Z".into(),
            checks,
        }
    }

    /// The T03 pilot: the agent chained the done command with others, so the
    /// log alone left the run unverified although the tests passed.
    #[test]
    fn runner_pass_settles_a_chained_command() {
        let r = apply_verified(
            run(Status::Unverified),
            &spec(),
            &verified(Some(true), Some(true)),
        );
        assert_eq!(r.status, Status::Succeeded);
        assert_eq!(r.tokens_to_acceptance, Some(380_500));
        assert!(r.note.contains("verified by the runner"));
    }

    #[test]
    fn runner_failure_overrides_an_observed_pass() {
        let mut ok = run(Status::Succeeded);
        ok.tokens_to_acceptance = Some(200_000);
        let r = apply_verified(ok, &spec(), &verified(Some(false), Some(true)));
        assert_eq!(r.status, Status::Failed);
        assert_eq!(r.tokens_to_acceptance, None);
    }

    #[test]
    fn edited_acceptance_files_fail_the_run() {
        let r = apply_verified(
            run(Status::Unverified),
            &spec(),
            &verified(Some(true), Some(false)),
        );
        assert_eq!(
            r.status,
            Status::Failed,
            "frozen is optional for logs, not for the runner"
        );
    }

    #[test]
    fn an_earlier_observed_pass_keeps_its_tokens() {
        let mut ok = run(Status::Succeeded);
        ok.tokens_to_acceptance = Some(200_000);
        let r = apply_verified(ok, &spec(), &verified(Some(true), Some(true)));
        assert_eq!(r.status, Status::Succeeded);
        assert_eq!(r.tokens_to_acceptance, Some(200_000));
        assert!(r.note.is_empty(), "no note when the status is unchanged");
    }

    #[test]
    fn unknown_outcome_stays_unverified() {
        let r = apply_verified(run(Status::Unverified), &spec(), &verified(None, None));
        assert_eq!(r.status, Status::Unverified);
    }

    #[test]
    fn censored_and_cancelled_runs_keep_their_status() {
        for st in [Status::Censored, Status::Cancelled, Status::Error] {
            let r = apply_verified(run(st), &spec(), &verified(Some(true), Some(true)));
            assert_eq!(r.status, st);
        }
    }

    #[test]
    fn runs_file_accepts_workspace_and_verified() {
        let f = RunsFile::parse(
            r#"{"schema":"token-autopsy-runs/1","manifest":"manifest.json","runs":[
              {"arm_id":"A","session_id":"s1","workspace":"E:/ta-runs/A-01",
               "verified":{"at":"2026-11-30T09:00:00Z","checks":{"done":true,"frozen":null}}}]}"#,
        )
        .unwrap();
        let v = f.runs[0].verified.as_ref().unwrap();
        assert_eq!(v.checks["done"], Some(true));
        assert_eq!(v.checks["frozen"], None);
    }
}
