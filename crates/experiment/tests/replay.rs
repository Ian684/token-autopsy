//! Replay E2E on the bundled synthetic Arena fixture: manifest → traces →
//! ingest → progress → stored runs → comparison.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use token_autopsy_air::Provider;
use token_autopsy_analysis::pricing::PriceTable;
use token_autopsy_experiment::compare::Verdict;
use token_autopsy_experiment::record::{compare_refs, load_batch, run_and_record};
use token_autopsy_experiment::replay::Status;
use token_autopsy_experiment::{load, schedule};
use token_autopsy_store::{Filter, Store};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/synthetic/arena")
}

/// Copies the fixture into a fresh temp folder that tests may modify.
fn copy_fixture(tag: &str) -> PathBuf {
    let dst =
        std::env::temp_dir().join(format!("token-autopsy-arena-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dst);
    std::fs::create_dir_all(dst.join("traces")).unwrap();
    for e in std::fs::read_dir(fixture()).unwrap() {
        let e = e.unwrap();
        if e.path().is_file() {
            std::fs::copy(e.path(), dst.join(e.file_name())).unwrap();
        }
    }
    for e in std::fs::read_dir(fixture().join("traces")).unwrap() {
        let e = e.unwrap();
        std::fs::copy(e.path(), dst.join("traces").join(e.file_name())).unwrap();
    }
    dst
}

fn count(runs: &[token_autopsy_experiment::replay::RunResult], arm: &str, st: Status) -> usize {
    runs.iter()
        .filter(|r| r.arm_id == arm && r.status == st)
        .count()
}

#[test]
fn replay_batch_end_to_end() {
    let l = load(&fixture().join("manifest.json")).unwrap();
    let store = Store::open_in_memory().unwrap();
    let cancel = AtomicBool::new(false);
    let mut seen = 0;
    let (batch, runs) =
        run_and_record(&store, &l, &PriceTable::builtin(), &cancel, |_| seen += 1).unwrap();
    assert_eq!(runs.len(), 24);
    assert_eq!(seen, 24, "callback per run");
    // Schedule order is kept.
    let order: Vec<_> = schedule(&l.manifest).into_iter().map(|s| s.seq).collect();
    assert_eq!(order, runs.iter().map(|r| r.seq).collect::<Vec<_>>());
    // Hand-checked against the generator (seed 2026): A has one failed run and
    // one run stopped by the 400k-token limit; B has one failed run.
    assert_eq!(count(&runs, "A", Status::Succeeded), 10);
    assert_eq!(count(&runs, "A", Status::Failed), 1);
    assert_eq!(count(&runs, "A", Status::Censored), 1);
    assert_eq!(count(&runs, "B", Status::Succeeded), 11);
    assert_eq!(count(&runs, "B", Status::Failed), 1);
    for r in &runs {
        assert_eq!(
            r.status == Status::Succeeded,
            r.tokens_to_acceptance.is_some()
        );
        assert!(r.input_digest.is_some());
        assert_eq!(
            r.cost_usd, None,
            "synthetic model is unpriced: N/A, never $0"
        );
    }
    let censored = runs.iter().find(|r| r.status == Status::Censored).unwrap();
    assert!(censored.tokens_known >= 400_000);
    assert!(
        censored
            .censored_by
            .as_deref()
            .unwrap()
            .contains("may exceed")
    );

    // Stored, reloadable, and every run kept.
    let b = load_batch(&store, &batch).unwrap();
    assert_eq!(b.runs, runs);
    assert_eq!(store.batches().unwrap()[0].status, "finished");

    let c = compare_refs(&store, None, None).unwrap();
    assert_eq!(c.baseline.arm_id, "A");
    assert_eq!(
        c.baseline.runs, 12,
        "failed and censored runs stay in the denominator"
    );
    assert_eq!(c.verdict, Verdict::ObservedTrend, "replay can never verify");
    assert!(c.delta_ci95.unwrap().1 < 0.0);
    // Same comparison via explicit refs.
    let c2 = compare_refs(&store, Some(&format!("{batch}:A")), Some("B")).unwrap();
    assert_eq!(c2.median_tokens_delta, c.median_tokens_delta);
}

#[test]
fn replay_tokens_equal_a_normal_import() {
    // An uncensored run's known tokens equal what `scan` + `usage` would report.
    let l = load(&fixture().join("manifest.json")).unwrap();
    let store = Store::open_in_memory().unwrap();
    let (_, runs) = run_and_record(
        &store,
        &l,
        &PriceTable::builtin(),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    let r = runs
        .iter()
        .find(|r| r.arm_id == "B" && r.repeat == 0)
        .unwrap();
    let mut plain = Store::open_in_memory().unwrap();
    plain
        .ingest_file(Provider::ClaudeCode, &fixture().join("traces/B-01.jsonl"))
        .unwrap();
    let t = plain.usage_totals(&Filter::default()).unwrap();
    assert_eq!(t.total.unknown_count, 0);
    assert_eq!(r.tokens_known, t.total.known);
    assert_eq!(r.requests, t.requests);
}

#[test]
fn cancel_and_batch_budget_keep_every_run() {
    let l = load(&fixture().join("manifest.json")).unwrap();
    let store = Store::open_in_memory().unwrap();
    let cancel = AtomicBool::new(false);
    let (_, runs) = run_and_record(&store, &l, &PriceTable::builtin(), &cancel, |r| {
        if r.seq == 2 {
            cancel.store(true, Ordering::Relaxed);
        }
    })
    .unwrap();
    assert_eq!(runs.len(), 24, "cancelled runs are recorded, not dropped");
    assert!(runs[..3].iter().all(|r| r.status != Status::Cancelled));
    assert!(runs[3..].iter().all(|r| r.status == Status::Cancelled));
    assert_eq!(store.batches().unwrap()[0].status, "cancelled");

    let mut l2 = l.clone();
    l2.manifest.limits.max_total_tokens = Some(500_000);
    let (_, runs) = run_and_record(
        &store,
        &l2,
        &PriceTable::builtin(),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    let ran: u64 = runs
        .iter()
        .filter(|r| r.status != Status::Cancelled)
        .map(|r| r.tokens_known)
        .sum();
    assert!(runs.iter().any(|r| r.status == Status::Cancelled));
    // Stops at the first run boundary at or over the budget.
    let last_ran = runs
        .iter()
        .rposition(|r| r.status != Status::Cancelled)
        .unwrap();
    let before: u64 = runs[..last_ran].iter().map(|r| r.tokens_known).sum();
    assert!(before < 500_000 && ran >= 500_000);
}

#[test]
fn changed_inputs_change_the_manifest_id() {
    let dir = copy_fixture("digest");
    let a = load(&dir.join("manifest.json")).unwrap();
    let t = dir.join("traces/A-01.jsonl");
    let mut body = std::fs::read_to_string(&t).unwrap();
    body.push('\n');
    std::fs::write(&t, body).unwrap();
    let b = load(&dir.join("manifest.json")).unwrap();
    assert_ne!(a.manifest_id, b.manifest_id);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn manifests_cannot_reach_outside_their_folder() {
    let dir = copy_fixture("escape");
    let m = std::fs::read_to_string(dir.join("manifest.json")).unwrap();
    for bad in [
        "../spec.json",
        "/etc/passwd",
        "C:\\\\Windows\\\\win.ini",
        "traces/../../x.json",
    ] {
        let changed = m.replace(
            "\"acceptance\": \"spec.json\"",
            &format!("\"acceptance\": \"{bad}\""),
        );
        assert_ne!(changed, m);
        std::fs::write(dir.join("manifest.json"), &changed).unwrap();
        let err = load(&dir.join("manifest.json")).unwrap_err();
        assert!(
            err.contains("inside the manifest folder") || err.contains("outside"),
            "{bad}: {err}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_bad_trace_is_an_error_run_not_a_crash() {
    let dir = copy_fixture("bad");
    std::fs::write(dir.join("traces/B-03.jsonl"), "not json\n{\"half\":").unwrap();
    let l = load(&dir.join("manifest.json")).unwrap();
    let store = Store::open_in_memory().unwrap();
    let (_, runs) = run_and_record(
        &store,
        &l,
        &PriceTable::builtin(),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    let r = runs
        .iter()
        .find(|r| r.arm_id == "B" && r.repeat == 2)
        .unwrap();
    // Corrupt lines are skipped by the adapter, so the run is measured as
    // having no evidence at all: unverified, with nothing invented.
    assert_eq!(r.status, Status::Unverified);
    assert_eq!(r.tokens_known, 0);
    assert_eq!(r.final_lower, None);
    let _ = std::fs::remove_dir_all(&dir);
}
