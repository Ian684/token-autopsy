//! E7 robustness gate: perturbed fixtures behave as documented in
//! `crates/bench/src/e7.rs`.

use token_autopsy_bench::e7::{Outcome, run};

#[test]
fn perturbed_logs_keep_totals_or_degrade_safely() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = std::env::temp_dir().join(format!("token-autopsy-e7-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let all = run(&root, &dir);
    let get = |fx: &str, k: &str| -> &Outcome {
        all.iter()
            .find(|o| o.fixture == fx && o.perturbation == k)
            .unwrap()
    };
    let fixtures: Vec<String> = all
        .iter()
        .map(|o| o.fixture.clone())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    for fx in &fixtures {
        let clean = get(fx, "clean");
        assert!(clean.import_ok, "{fx}");
        for o in all.iter().filter(|o| &o.fixture == fx) {
            assert!(
                o.import_ok,
                "{fx} {}: import failed: {:?}",
                o.perturbation, o.error
            );
        }
        for k in [
            "duplicate_every_line",
            "inject_corrupt",
            "inject_blank",
            "inject_unknown_type",
            "swap_adjacent",
            "strip_timestamps",
            "oversized_line",
        ] {
            let o = get(fx, k);
            assert_eq!(
                (o.requests, o.known_total, o.unknown_requests),
                (clean.requests, clean.known_total, clean.unknown_requests),
                "{fx} {k}: totals must not move"
            );
        }
        assert!(
            get(fx, "inject_corrupt").corrupt_lines > clean.corrupt_lines,
            "{fx}: corrupt lines counted"
        );
        assert!(
            get(fx, "inject_unknown_type").unknown_kinds > clean.unknown_kinds
                || fx.starts_with("air/"),
            "{fx}: unknown kinds counted"
        );
        assert_eq!(
            get(fx, "oversized_line").oversized_lines,
            clean.oversized_lines + 1,
            "{fx}"
        );
        let t = get(fx, "truncate_mid_line");
        assert!(
            t.known_total <= clean.known_total && t.requests <= clean.requests,
            "{fx}: truncation never adds"
        );
    }
    // Duplicated lines do not create findings out of nothing: repeated
    // emissions are deduplicated before the rules run.
    let w = get("claude/waste.jsonl", "clean").findings;
    assert!(w > 0);
    assert_eq!(
        get("claude/waste.jsonl", "duplicate_every_line").findings,
        w
    );
    std::fs::remove_dir_all(dir).unwrap();
}
