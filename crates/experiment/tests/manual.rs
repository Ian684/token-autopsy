//! Manual live import: runs the user executed by hand, measured from their own
//! session logs (by session ID from the database, or by trace file).

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use token_autopsy_air::Provider;
use token_autopsy_analysis::pricing::PriceTable;
use token_autopsy_experiment::load;
use token_autopsy_experiment::manual::{import, register};
use token_autopsy_experiment::record::{compare_refs, run_and_record};
use token_autopsy_experiment::replay::Status;
use token_autopsy_store::Store;

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/synthetic/arena")
}

fn workdir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("token-autopsy-manual-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("traces")).unwrap();
    for f in ["manifest.json", "spec.json"] {
        std::fs::copy(fixture().join(f), d.join(f)).unwrap();
    }
    for e in std::fs::read_dir(fixture().join("traces")).unwrap() {
        let e = e.unwrap();
        std::fs::copy(e.path(), d.join("traces").join(e.file_name())).unwrap();
    }
    d
}

#[test]
fn imported_runs_match_replay_and_missing_runs_count() {
    let dir = workdir("match");
    // Two runs come from sessions already scanned into the database, the rest from files.
    let mut store = Store::open_in_memory().unwrap();
    store
        .ingest_file(Provider::ClaudeCode, &dir.join("traces/A-01.jsonl"))
        .unwrap();
    store
        .ingest_file(Provider::ClaudeCode, &dir.join("traces/B-01.jsonl"))
        .unwrap();
    let mut runs = vec![
        r#"{"arm_id":"A","session_id":"arena-A-01"}"#.to_owned(),
        r#"{"arm_id":"B","session_id":"arena-B-01"}"#.to_owned(),
    ];
    for i in 2..=10 {
        runs.push(format!(
            r#"{{"arm_id":"A","trace":"traces/A-{i:02}.jsonl"}}"#
        ));
        runs.push(format!(
            r#"{{"arm_id":"B","trace":"traces/B-{i:02}.jsonl"}}"#
        ));
    }
    std::fs::write(
        dir.join("runs.json"),
        format!(
            r#"{{"schema":"token-autopsy-runs/1","manifest":"manifest.json","provider":"claude_code","runs":[{}]}}"#,
            runs.join(",")
        ),
    )
    .unwrap();
    let imp = import(&store, &dir.join("runs.json"), &PriceTable::builtin()).unwrap();
    assert_eq!(
        imp.runs.len(),
        24,
        "10 imported + 2 planned-but-missing per arm"
    );
    let cancelled = imp
        .runs
        .iter()
        .filter(|r| r.status == Status::Cancelled)
        .count();
    assert_eq!(cancelled, 4);

    // Same numbers as the replay of the same traces.
    let l = load(&dir.join("manifest.json")).unwrap();
    let replay_store = Store::open_in_memory().unwrap();
    let (_, replayed) = run_and_record(
        &replay_store,
        &l,
        &PriceTable::builtin(),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    for r in imp.runs.iter().filter(|r| r.status != Status::Cancelled) {
        let twin = replayed
            .iter()
            .find(|x| x.arm_id == r.arm_id && x.repeat == r.repeat)
            .unwrap();
        assert_eq!(
            (
                r.status,
                r.tokens_known,
                r.tokens_to_acceptance,
                r.regressions
            ),
            (
                twin.status,
                twin.tokens_known,
                twin.tokens_to_acceptance,
                twin.regressions
            ),
            "{}{}",
            r.arm_id,
            r.repeat
        );
    }

    // Stored as a live batch; the gate is not pre-registered because the
    // manifest was not registered before the runs started.
    assert!(!imp.registered_before_runs);
    let c = compare_refs(&store, None, None).unwrap();
    assert_eq!(c.runner, "live");
    assert_eq!(c.baseline.runs, 12, "missing runs stay in the denominator");
    assert!(
        c.reasons
            .iter()
            .any(|r| r.contains("not registered before the runs")),
        "{:?}",
        c.reasons
    );
    assert_ne!(
        serde_json::to_value(c.verdict).unwrap(),
        "verified_improvement"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn blocked_order_is_reported() {
    let dir = workdir("order");
    let store = Store::open_in_memory().unwrap();
    let runs: Vec<String> = (1..=3)
        .map(|i| format!(r#"{{"arm_id":"A","trace":"traces/A-{i:02}.jsonl"}}"#))
        .chain((1..=3).map(|i| format!(r#"{{"arm_id":"B","trace":"traces/B-{i:02}.jsonl"}}"#)))
        .collect();
    std::fs::write(
        dir.join("runs.json"),
        format!(
            r#"{{"schema":"token-autopsy-runs/1","manifest":"manifest.json","provider":"claude_code","runs":[{}]}}"#,
            runs.join(",")
        ),
    )
    .unwrap();
    let imp = import(&store, &dir.join("runs.json"), &PriceTable::builtin()).unwrap();
    // The synthetic traces all start at the same instant, so in time order the
    // arms form blocks (one switch): not interleaved.
    assert!(imp.order_note.is_some(), "order note expected");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bad_runs_files_are_rejected() {
    let dir = workdir("bad");
    let store = Store::open_in_memory().unwrap();
    let cases = [
        (
            r#"{"schema":"x","manifest":"manifest.json","runs":[{"arm_id":"A","session_id":"s"}]}"#,
            "schema",
        ),
        (
            r#"{"schema":"token-autopsy-runs/1","manifest":"manifest.json","runs":[{"arm_id":"Z","session_id":"s"}]}"#,
            "no arm",
        ),
        (
            r#"{"schema":"token-autopsy-runs/1","manifest":"manifest.json","runs":[{"arm_id":"A"}]}"#,
            "exactly one",
        ),
        (
            r#"{"schema":"token-autopsy-runs/1","manifest":"manifest.json","runs":[{"arm_id":"A","session_id":"s","trace":"t"}]}"#,
            "exactly one",
        ),
        (
            r#"{"schema":"token-autopsy-runs/1","manifest":"manifest.json","runs":[{"arm_id":"A","session_id":"s"},{"arm_id":"B","session_id":"s"}]}"#,
            "twice",
        ),
        (
            r#"{"schema":"token-autopsy-runs/1","manifest":"manifest.json","runs":[{"arm_id":"A","trace":"traces/A-01.jsonl"}]}"#,
            "provider",
        ),
        (
            r#"{"schema":"token-autopsy-runs/1","manifest":"manifest.json","runs":[{"arm_id":"A","session_id":"not-scanned"}]}"#,
            "not in the database",
        ),
        (
            r#"{"schema":"token-autopsy-runs/1","manifest":"../manifest.json","runs":[{"arm_id":"A","session_id":"s"}]}"#,
            "inside",
        ),
        (
            r#"{"schema":"token-autopsy-runs/1","manifest":"manifest.json","provider":"claude_code","runs":[{"arm_id":"A","trace":"../x.jsonl"}]}"#,
            "inside",
        ),
    ];
    for (body, want) in cases {
        std::fs::write(dir.join("runs.json"), body).unwrap();
        let err = import(&store, &dir.join("runs.json"), &PriceTable::builtin())
            .err()
            .unwrap_or_default();
        assert!(err.contains(want), "{body}: {err}");
    }
    assert!(
        store.batches().unwrap().is_empty(),
        "nothing stored on error"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn register_is_idempotent() {
    let l = load(&fixture().join("manifest.json")).unwrap();
    let store = Store::open_in_memory().unwrap();
    assert!(register(&store, &l).unwrap());
    assert!(!register(&store, &l).unwrap());
    assert!(store.manifest_created_at(&l.manifest_id).unwrap().is_some());
}
