//! Regression gate on the synthetic set (AGENTS.md §9 initial thresholds).
//! Synthetic-only: this guards behaviour, it does not prove real-world accuracy.

use agentdoctor_analysis::diagnose::Config;
use agentdoctor_bench::{Mode, run_all, scenarios, score, unknown_violations};

#[test]
fn synthetic_gate() {
    let all = scenarios::all();
    assert!(all.len() >= 40, "spec asks for at least 40 scenarios");
    let names: std::collections::BTreeSet<_> = all.iter().map(|s| s.name).collect();
    assert_eq!(names.len(), all.len(), "scenario names are unique");

    let runs = run_all(&Config::default());
    for split in [None, Some(true)] {
        let m = score(&runs, Mode::High, split);
        assert!(
            m.overall.precision().unwrap_or(0.0) >= 0.90,
            "{split:?}: {m:?}"
        );
        assert!(
            m.overall.recall().unwrap_or(0.0) >= 0.75,
            "{split:?}: {m:?}"
        );
    }
    assert!(unknown_violations(&runs).is_empty());
    // The state-aware rules must beat the count-only baseline on precision.
    let naive = score(&runs, Mode::Naive, None);
    let high = score(&runs, Mode::High, None);
    assert!(high.overall.precision() > naive.overall.precision());
}
