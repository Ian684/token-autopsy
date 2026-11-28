//! E3 gate: every attribution level conserves the totals on every dataset,
//! and the finer levels place a stated share of known tokens.

#[test]
fn attribution_levels_conserve_and_report_coverage() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let rows = token_autopsy_bench::e3::run(&root);
    assert_eq!(rows.len(), 7);
    for r in &rows {
        assert!(r.tree_conserved, "{}: tree not conserved", r.dataset);
        assert!(
            r.categories_conserved,
            "{}: categories not conserved",
            r.dataset
        );
        assert!((0.0..=1.0).contains(&r.turn_coverage), "{}", r.dataset);
        assert!((0.0..=1.0).contains(&r.category_coverage), "{}", r.dataset);
    }
    // The synthetic scenarios carry turns and tool calls: the finer levels
    // must place most known tokens there.
    let syn = rows.last().unwrap();
    assert!(
        syn.turn_coverage > 0.9,
        "turn coverage {}",
        syn.turn_coverage
    );
    assert!(
        syn.category_coverage > 0.9,
        "category coverage {}",
        syn.category_coverage
    );
    assert!(syn.graph_linked_tool_calls.unwrap() > 0.5);
}
