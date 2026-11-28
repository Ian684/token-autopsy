//! Behaviour graph tests on the labelled scenarios (full pipeline).

use std::collections::HashSet;

use token_autopsy_air::Provider;
use token_autopsy_analysis::diagnose::DiagEvent;
use token_autopsy_analysis::graph::{self, BehaviorGraph, EdgeKind, NodeKind};
use token_autopsy_bench::scenarios;
use token_autopsy_store::{Filter, Store};

fn session(name: &str) -> (Vec<DiagEvent>, BehaviorGraph) {
    let s = scenarios::all()
        .into_iter()
        .find(|s| s.name == name)
        .expect("scenario");
    // Unique per call: tests run in parallel and may load the same scenario.
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let k = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "token-autopsy-graph-{}-{k}-{name}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("s.jsonl");
    std::fs::write(&p, &s.jsonl).unwrap();
    let mut store = Store::open_in_memory().unwrap();
    store.ingest_file(Provider::ClaudeCode, &p).unwrap();
    let events: Vec<DiagEvent> = store
        .events(&Filter {
            session_id: Some(name.into()),
            ..Default::default()
        })
        .unwrap()
        .into_iter()
        .map(|e| DiagEvent {
            event_id: e.event_id,
            event_type: e.event_type,
            timestamp_utc: e.timestamp_utc,
            tool_call_id: e.tool_call_id,
            request_id: e.request_id,
            payload: e.payload,
        })
        .collect();
    std::fs::remove_dir_all(dir).unwrap();
    let g = graph::build(&events);
    (events, g)
}

fn count_edges(g: &BehaviorGraph, k: EdgeKind) -> usize {
    g.graph.edge_weights().filter(|e| e.kind == k).count()
}

#[test]
fn invariants_hold_on_every_scenario() {
    for s in scenarios::all() {
        let (events, g) = session(s.name);
        let ids: HashSet<&str> = events.iter().map(|e| e.event_id.as_str()).collect();
        // Every edge rests on events that exist.
        for e in g.graph.edge_weights() {
            assert!(!e.evidence.is_empty(), "{}: edge without evidence", s.name);
            for id in &e.evidence {
                assert!(
                    ids.contains(id.as_str()),
                    "{}: unknown evidence {id}",
                    s.name
                );
            }
            assert!(matches!(e.provenance, "observed" | "inferred"));
        }
        // Exactly one node per tool call.
        let calls = events
            .iter()
            .filter(|e| e.event_type == "TOOL_CALL")
            .count();
        let call_nodes = g
            .graph
            .node_weights()
            .filter(|n| matches!(n.kind, NodeKind::ToolCall { .. }))
            .count();
        assert_eq!(calls, call_nodes, "{}", s.name);
        // Node ids are unique.
        let mut seen = HashSet::new();
        for n in g.graph.node_weights() {
            assert!(
                seen.insert(n.id.clone()),
                "{}: duplicate node id {}",
                s.name,
                n.id
            );
        }
        // Cycle evidence points at real events, and every cycle has ≥2 states.
        for c in &g.summary.cycles {
            assert!(c.states >= 2 && c.visits >= 3, "{}: {c:?}", s.name);
            assert!(c.evidence.iter().all(|e| ids.contains(e.as_str())));
        }
        // Output formats never contain raw content.
        let dot = g.to_dot();
        let json = g.to_json().to_string();
        for leak in [
            "src/",
            "cargo",
            "Cannot find",
            "Permission denied",
            "SYNTHETIC",
        ] {
            assert!(
                !dot.contains(leak) && !json.contains(leak),
                "{}: leaks {leak}",
                s.name
            );
        }
    }
}

#[test]
fn undo_cycles_are_found_and_progress_is_not() {
    let (_, g) = session("r04_pos_edit_pingpong");
    assert_eq!(g.summary.cycles.len(), 1, "{:?}", g.summary);
    assert_eq!(g.summary.distinct_states, 2);
    let (_, g) = session("r04_pos_write_pingpong");
    assert_eq!(g.summary.cycles.len(), 1);
    let (_, g) = session("r04_neg_progressive_edits");
    assert!(g.summary.cycles.is_empty());
    // A failure loop with different edits each time never revisits a state.
    let (_, g) = session("r03_pos_3_cycles");
    assert!(g.summary.cycles.is_empty());
}

#[test]
fn dependencies_retries_and_error_clusters() {
    // Read after each edit: each re-read depends on the edit before it.
    let (_, g) = session("r01_neg_edit_between");
    assert_eq!(
        count_edges(&g, EdgeKind::InferredDependency),
        3,
        "read2 <- edit1, edit2 <- edit1 (it edits the version edit1 wrote), read3 <- edit2; \
         the first edit reads the initial version, which nobody wrote"
    );
    assert_eq!(
        g.graph
            .node_weights()
            .filter(|n| matches!(n.kind, NodeKind::FileVersion { .. }))
            .count(),
        3
    );
    // Identical commands are linked as retries.
    let (_, g) = session("r02_pos_test_3x");
    assert_eq!(count_edges(&g, EdgeKind::RetryOf), 2);
    // Same error signature → one cluster; different errors → separate clusters.
    let (_, g) = session("r03_pos_3_cycles");
    assert_eq!(
        g.graph
            .node_weights()
            .filter(|n| matches!(n.kind, NodeKind::ErrorCluster { .. }))
            .count(),
        1
    );
    assert_eq!(count_edges(&g, EdgeKind::ProducedError), 3);
    let (_, g) = session("r03_neg_error_changes");
    assert_eq!(
        g.graph
            .node_weights()
            .filter(|n| matches!(n.kind, NodeKind::ErrorCluster { .. }))
            .count(),
        3
    );
    // Every call has a request edge (Claude logs carry request ids).
    let (events, g) = session("ok_feature");
    let calls = events
        .iter()
        .filter(|e| e.event_type == "TOOL_CALL")
        .count();
    assert_eq!(count_edges(&g, EdgeKind::RequestTool), calls);
}

#[test]
fn large_session_builds_in_linear_time() {
    // 20k tool calls touching 50 files: must finish quickly (no O(n²) scans).
    let mut events = Vec::new();
    for i in 0..20_000 {
        let path = format!("p{}", i % 50);
        let class = if i % 3 == 0 { "edit" } else { "read" };
        events.push(DiagEvent {
            event_id: format!("c{i}"),
            event_type: "TOOL_CALL".into(),
            timestamp_utc: None,
            tool_call_id: Some(format!("t{i}")),
            request_id: Some(format!("r{}", i / 2)),
            payload: serde_json::json!({"tool_name": "X", "tool_class": class, "path_fp": path, "target_fp": format!("t{}", i % 500),
                "edit_fp": format!("e{i}"), "reverse_edit_fp": format!("r{i}")}),
        });
        events.push(DiagEvent {
            event_id: format!("r{i}"),
            event_type: "TOOL_RESULT".into(),
            timestamp_utc: None,
            tool_call_id: Some(format!("t{i}")),
            request_id: None,
            payload: serde_json::json!({"is_error": false, "result_fp": "x"}),
        });
    }
    let t = std::time::Instant::now();
    let g = graph::build(&events);
    let elapsed = t.elapsed();
    assert!(g.graph.node_count() > 20_000);
    assert!(elapsed.as_secs_f64() < 10.0, "took {elapsed:?}");
}
