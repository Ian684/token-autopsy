//! Coarse performance regression gate (AGENTS.md §10 "perf regression").
//! ~30k events must import and answer warm queries far inside generous
//! limits on any CI machine (debug build). The limits catch
//! order-of-magnitude regressions such as an accidental O(n²) path; real
//! numbers are measured by `token-autopsy-bench --perf` (E8).

#[test]
fn thirty_thousand_events_import_and_query_quickly() {
    let dir = std::env::temp_dir().join(format!("token-autopsy-perf-gate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let r = token_autopsy_bench::perf::run(&dir, 20_000, 5).unwrap();
    assert!(r.events >= 25_000, "{} events", r.events);
    assert!(
        r.import_seconds < 60.0,
        "import took {:.1}s",
        r.import_seconds
    );
    assert!(
        r.reimport_seconds < 10.0,
        "re-import took {:.1}s",
        r.reimport_seconds
    );
    for q in &r.queries {
        assert!(q.p95_ms < 3_000.0, "{}: p95 {:.0} ms", q.name, q.p95_ms);
    }
    std::fs::remove_dir_all(dir).unwrap();
}
