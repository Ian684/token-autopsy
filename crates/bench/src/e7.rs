//! E7 robustness (AGENTS.md §9): the same fixtures, perturbed the way real
//! logs go wrong, through the real import pipeline. For each perturbation we
//! record whether import succeeded, how known totals and unknown counts moved
//! against the clean import, what the diagnostics counted, and (for the
//! waste fixture) how many findings survived.
//!
//! Expected behaviour, asserted by `tests/e7.rs`:
//! * duplicated lines, injected corrupt / blank / unknown-type lines and
//!   adjacent reordering leave known totals unchanged;
//! * a cut at an arbitrary byte (partial last line) never fails and never
//!   increases totals;
//! * removing timestamps leaves token totals unchanged (time-based analyses
//!   then report unknown);
//! * an oversized line is skipped and counted.

use std::path::Path;

use serde::Serialize;
use token_autopsy_air::Provider;
use token_autopsy_analysis::diagnose::{Config, DiagEvent, diagnose_session};
use token_autopsy_store::{Filter, Store};

pub const PERTURBATIONS: [&str; 9] = [
    "clean",
    "duplicate_every_line",
    "inject_corrupt",
    "inject_blank",
    "inject_unknown_type",
    "swap_adjacent",
    "truncate_mid_line",
    "strip_timestamps",
    "oversized_line",
];

/// Deterministic perturbation of a JSONL text.
pub fn perturb(text: &str, kind: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let join = |v: Vec<String>| v.join("\n") + "\n";
    match kind {
        "duplicate_every_line" => join(lines.iter().flat_map(|l| [l.to_string(), l.to_string()]).collect()),
        "inject_corrupt" => join(lines.iter().flat_map(|l| [l.to_string(), "{\"type\": broken".to_owned()]).collect()),
        "inject_blank" => join(lines.iter().flat_map(|l| [l.to_string(), "   ".to_owned()]).collect()),
        "inject_unknown_type" => join(
            lines
                .iter()
                .flat_map(|l| [l.to_string(), "{\"type\":\"future_kind_v9\",\"timestamp\":\"2026-11-01T00:00:00Z\",\"x\":1}".to_owned()])
                .collect(),
        ),
        "swap_adjacent" => {
            let mut v: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
            let mut i = 1;
            while i + 1 < v.len() {
                v.swap(i, i + 1);
                i += 3;
            }
            join(v)
        }
        "truncate_mid_line" => {
            // Cut 60% into the text, wherever that falls (usually mid-line).
            let cut = text.len() * 6 / 10;
            let mut c = cut;
            while !text.is_char_boundary(c) {
                c -= 1;
            }
            text[..c].to_owned()
        }
        "strip_timestamps" => join(
            lines
                .iter()
                .map(|l| match serde_json::from_str::<serde_json::Value>(l) {
                    Ok(mut v) => {
                        if let Some(m) = v.as_object_mut() {
                            for k in ["timestamp", "timestamp_utc"] {
                                m.remove(k);
                            }
                        }
                        v.to_string()
                    }
                    Err(_) => l.to_string(),
                })
                .collect(),
        ),
        "oversized_line" => {
            let big = format!("{{\"type\":\"x\",\"pad\":\"{}\"}}", "a".repeat(token_autopsy_adapters::MAX_LINE_BYTES + 16));
            let mut v: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
            v.insert(v.len() / 2, big);
            join(v)
        }
        _ => text.to_owned(),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Outcome {
    pub fixture: String,
    pub perturbation: &'static str,
    pub import_ok: bool,
    pub error: Option<String>,
    pub requests: u64,
    pub known_total: u64,
    pub unknown_requests: u64,
    pub events: u64,
    pub corrupt_lines: u64,
    pub oversized_lines: u64,
    pub unknown_kinds: u64,
    pub findings: usize,
}

fn measure(
    dir: &Path,
    provider: Provider,
    fixture: &str,
    kind: &'static str,
    text: &str,
) -> Outcome {
    let path = dir.join(format!("{}-{kind}.jsonl", fixture.replace('/', "_")));
    std::fs::write(&path, perturb(text, kind)).expect("write");
    let mut store = Store::open_in_memory().expect("store");
    let mut o = Outcome {
        fixture: fixture.to_owned(),
        perturbation: kind,
        import_ok: true,
        error: None,
        requests: 0,
        known_total: 0,
        unknown_requests: 0,
        events: 0,
        corrupt_lines: 0,
        oversized_lines: 0,
        unknown_kinds: 0,
        findings: 0,
    };
    if let Err(e) = store.ingest_file(provider, &path) {
        o.import_ok = false;
        o.error = Some(e.to_string());
        return o;
    }
    let all = Filter::default();
    let t = store.usage_totals(&all).expect("totals");
    o.requests = t.requests;
    o.known_total = t.total.known;
    o.unknown_requests = t.total.unknown_count;
    o.events = store.event_count(&all).expect("events");
    let d = store.import_diagnostics().expect("diag");
    o.corrupt_lines = d.corrupt_lines;
    o.oversized_lines = d.oversized_lines;
    o.unknown_kinds = d.unknown_types.values().sum();
    for s in store.sessions(&all).expect("sessions") {
        let f = Filter {
            session_id: Some(s.session_id.clone()),
            ..Default::default()
        };
        let evs: Vec<DiagEvent> = store
            .events(&f)
            .expect("events")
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
        let rows = store.usage_rows(&f).expect("rows");
        o.findings += diagnose_session(&s.session_id, &evs, &rows, &Config::default()).len();
    }
    let _ = std::fs::remove_file(&path);
    o
}

/// All fixtures × all perturbations.
pub fn run(root: &Path, dir: &Path) -> Vec<Outcome> {
    let fixtures = [
        (Provider::Codex, "codex/normal.jsonl"),
        (Provider::Codex, "codex/edge.jsonl"),
        (Provider::ClaudeCode, "claude/normal.jsonl"),
        (Provider::ClaudeCode, "claude/edge.jsonl"),
        (Provider::ClaudeCode, "claude/waste.jsonl"),
        (Provider::Other, "air/normal.jsonl"),
    ];
    let mut out = Vec::new();
    for (p, rel) in fixtures {
        let text =
            std::fs::read_to_string(root.join("fixtures/synthetic").join(rel)).expect("fixture");
        for kind in PERTURBATIONS {
            out.push(measure(dir, p, rel, kind, &text));
        }
    }
    out
}
