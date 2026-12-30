//! E3 attribution study (AGENTS.md §9): how much of the known token usage
//! each attribution level can place, and whether totals are conserved.
//!
//! Levels compared on the same data:
//! * **session only** (baseline): every request belongs to its session, so
//!   coverage is 100% by construction, at one level of detail;
//! * **request tree** (session → turn → [subagent] → request): the share of
//!   known tokens under a real turn rather than `(unattributed)`;
//! * **primary category**: the share of known tokens with a category other
//!   than `unknown`;
//! * **behaviour graph**: the share of tool calls that the graph links to a
//!   model request (`request_tool` edges).
//!
//! Conservation is checked at every level (tree reconciliation and category
//! sums). There is no second annotator, so no agreement figure is reported
//! (AGENTS.md v1.1 §9: the fixed fixture oracle is the evidence).

use std::collections::{BTreeMap, HashSet};

use serde::Serialize;
use token_autopsy_air::{Provider, Usage};
use token_autopsy_analysis::category::attribute;
use token_autopsy_analysis::diagnose::DiagEvent;
use token_autopsy_analysis::{Metric, build_tree, graph, reconcile};
use token_autopsy_store::{Filter, Store};

#[derive(Debug, Serialize)]
pub struct Row {
    pub dataset: String,
    pub sessions: usize,
    pub requests: u64,
    pub known_tokens: u64,
    pub unknown_requests: u64,
    pub session_coverage: f64,
    pub turn_coverage: f64,
    pub category_coverage: f64,
    pub graph_linked_tool_calls: Option<f64>,
    pub tree_conserved: bool,
    pub categories_conserved: bool,
}

fn ratio(a: u64, b: u64) -> f64 {
    if b == 0 { 0.0 } else { a as f64 / b as f64 }
}

fn events_by_session(store: &Store) -> BTreeMap<String, Vec<DiagEvent>> {
    let mut m: BTreeMap<String, Vec<DiagEvent>> = BTreeMap::new();
    for e in store.events(&Filter::default()).expect("events") {
        m.entry(e.session_id.clone()).or_default().push(DiagEvent {
            event_id: e.event_id,
            event_type: e.event_type,
            timestamp_utc: e.timestamp_utc,
            tool_call_id: e.tool_call_id,
            request_id: e.request_id,
            payload: e.payload,
        });
    }
    m
}

pub fn measure(name: &str, store: &Store) -> Row {
    let usages: Vec<Usage> = store.usage_rows(&Filter::default()).expect("usage");
    let tree = build_tree(&usages, Metric::Total, "all");
    let rec = reconcile(&tree, &usages, Metric::Total);
    let known = rec.direct_known;
    let events = events_by_session(store);
    let cats = attribute(&usages, &events, &HashSet::new());
    let cat_sum: u64 = cats.categories.values().map(|c| c.tokens.known).sum();
    let cat_req: u64 = cats.categories.values().map(|c| c.requests).sum();
    let (mut calls, mut linked) = (0usize, 0usize);
    for evs in events.values() {
        let g = graph::build(evs);
        calls += g.summary.nodes.get("tool_call").copied().unwrap_or(0);
        // Summary keys are "<kind>/<provenance>", e.g. "requesttool/observed".
        linked += g
            .summary
            .edges
            .iter()
            .filter(|(k, _)| k.starts_with("requesttool/"))
            .map(|(_, n)| n)
            .sum::<usize>();
    }
    Row {
        dataset: name.to_owned(),
        sessions: store.sessions(&Filter::default()).expect("sessions").len(),
        requests: rec.requests,
        known_tokens: known,
        unknown_requests: rec.direct_unknown_requests,
        session_coverage: if usages.is_empty() { 0.0 } else { 1.0 },
        turn_coverage: ratio(known - rec.unattributed_known, known),
        category_coverage: ratio(known - cats.categories["unknown"].tokens.known, known),
        graph_linked_tool_calls: (calls > 0).then_some((linked.min(calls)) as f64 / calls as f64),
        tree_conserved: rec.conserved,
        categories_conserved: cat_sum == known && cat_req == rec.requests,
    }
}

/// Fixtures one by one, then all 42 synthetic scenarios together.
pub fn run(root: &std::path::Path) -> Vec<Row> {
    let mut out = Vec::new();
    for (p, rel) in [
        (Provider::Codex, "codex/normal.jsonl"),
        (Provider::Codex, "codex/edge.jsonl"),
        (Provider::ClaudeCode, "claude/normal.jsonl"),
        (Provider::ClaudeCode, "claude/edge.jsonl"),
        (Provider::ClaudeCode, "claude/mixed.jsonl"),
        (Provider::Other, "air/normal.jsonl"),
    ] {
        let mut store = Store::open_in_memory().expect("store");
        store
            .ingest_file(p, &root.join("fixtures/synthetic").join(rel))
            .expect("ingest");
        out.push(measure(rel, &store));
    }
    let dir = std::env::temp_dir().join(format!("token-autopsy-e3-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let mut store = Store::open_in_memory().expect("store");
    for s in crate::scenarios::all() {
        let path = dir.join(format!("{}.jsonl", s.name));
        std::fs::write(&path, &s.jsonl).expect("write");
        store
            .ingest_file(Provider::ClaudeCode, &path)
            .expect("ingest");
    }
    out.push(measure("synthetic scenarios (42)", &store));
    let _ = std::fs::remove_dir_all(&dir);
    out
}
