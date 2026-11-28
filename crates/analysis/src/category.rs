//! Primary category attribution (AGENTS.md §6.1 "診斷分類").
//!
//! Every model request gets exactly one **primary** category, so category
//! shares add up to the total (conservation), plus any number of secondary
//! **labels** for search. Categories: exploration, implementation,
//! verification, recovery, suspected_redundant, overhead, unknown.
//!
//! A request's tool calls are the TOOL_CALL events after its timestamp and
//! before the next request of the same session (its response). This link is
//! inferred from order, so every result says so. Primary precedence, from
//! most to least specific:
//! 1. `suspected_redundant`: every call of the request is redundant according
//!    to a waste finding;
//! 2. `recovery`: the session's previous tool result failed;
//! 3. `verification`: a test, build or lint command;
//! 4. `implementation`: an edit or write;
//! 5. `exploration`: reads, searches, other shell commands;
//! 6. `overhead`: no tool call, or only planning/polling tools;
//! 7. `unknown`: no timestamp, or no events for the session.
//!
//! Shares are reported in tokens and requests. They describe where tokens
//! went; they are not savings.

use std::collections::{BTreeMap, HashSet};

use serde::Serialize;
use serde_json::Value;
use token_autopsy_air::{Tally, Usage};

use crate::diagnose::DiagEvent;

pub const CATEGORIES: [&str; 7] = [
    "exploration",
    "implementation",
    "verification",
    "recovery",
    "suspected_redundant",
    "overhead",
    "unknown",
];

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct CategoryTotals {
    pub requests: u64,
    pub tokens: Tally,
    /// Requests that also carry this label (secondary, overlapping).
    pub labelled_requests: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Attribution {
    pub categories: BTreeMap<String, CategoryTotals>,
    pub total: CategoryTotals,
    pub basis: Vec<&'static str>,
}

fn ms(ts: &Option<String>) -> Option<i64> {
    ts.as_deref().and_then(token_autopsy_air::parse_rfc3339_ms)
}

/// Labels and primary category for one request, given its calls and whether
/// the previous tool result failed.
fn classify(
    calls: &[&DiagEvent],
    after_failure: bool,
    redundant: &HashSet<&str>,
) -> (Vec<&'static str>, &'static str) {
    let mut labels = Vec::new();
    let mut push = |l: &'static str| {
        if !labels.contains(&l) {
            labels.push(l);
        }
    };
    let mut substantive = 0;
    let mut redundant_calls = 0;
    for c in calls {
        let class = c
            .payload
            .get("tool_class")
            .and_then(Value::as_str)
            .unwrap_or("other");
        let kind = c.payload.get("cmd_kind").and_then(Value::as_str);
        match class {
            "edit" | "write" => push("implementation"),
            "read" | "search" => push("exploration"),
            "exec" => match kind {
                Some("test" | "build" | "lint") => push("verification"),
                _ => push("exploration"),
            },
            "plan" | "poll" => {}
            _ => push("exploration"),
        }
        if !matches!(class, "plan" | "poll") {
            substantive += 1;
            if redundant.contains(c.event_id.as_str()) {
                redundant_calls += 1;
            }
        }
    }
    if after_failure {
        push("recovery");
    }
    if substantive > 0 && redundant_calls == substantive {
        push("suspected_redundant");
    }
    if substantive == 0 {
        push("overhead");
    }
    let primary = [
        "suspected_redundant",
        "recovery",
        "verification",
        "implementation",
        "exploration",
        "overhead",
    ]
    .into_iter()
    .find(|p| labels.contains(p))
    .unwrap_or("overhead");
    (labels, primary)
}

/// `events` are one session's events; `usages` that session's requests.
fn session(
    usages: &[&Usage],
    events: &[DiagEvent],
    redundant: &HashSet<&str>,
    out: &mut Attribution,
) {
    let mut evs: Vec<(i64, &DiagEvent)> = events
        .iter()
        .filter_map(|e| ms(&e.timestamp_utc).map(|t| (t, e)))
        .collect();
    evs.sort_by_key(|x| x.0);
    let mut reqs: Vec<(Option<i64>, &Usage)> =
        usages.iter().map(|u| (ms(&u.timestamp_utc), *u)).collect();
    reqs.sort_by_key(|x| x.0);
    let timed: Vec<(i64, &Usage)> = reqs
        .iter()
        .filter_map(|(t, u)| t.map(|t| (t, *u)))
        .collect();
    for (_, u) in reqs.iter().filter(|(t, _)| t.is_none()) {
        add(out, "unknown", &[], u);
    }
    if evs.is_empty() {
        for (_, u) in &timed {
            add(out, "unknown", &[], u);
        }
        return;
    }
    for (i, (t, u)) in timed.iter().enumerate() {
        let end = timed.get(i + 1).map_or(i64::MAX, |x| x.0);
        let calls: Vec<&DiagEvent> = evs
            .iter()
            .filter(|(et, e)| *et >= *t && *et < end && e.event_type == "TOOL_CALL")
            .map(|x| x.1)
            .collect();
        // The last tool result before this request.
        let after_failure = evs
            .iter()
            .rev()
            .find(|(et, e)| *et < *t && e.event_type == "TOOL_RESULT")
            .is_some_and(|(_, e)| {
                e.payload.get("is_error").and_then(Value::as_bool) == Some(true)
                    || e.payload
                        .get("exit_code")
                        .and_then(Value::as_i64)
                        .is_some_and(|c| c != 0)
            });
        let (labels, primary) = classify(&calls, after_failure, redundant);
        add(out, primary, &labels, u);
    }
}

fn add(out: &mut Attribution, primary: &str, labels: &[&'static str], u: &Usage) {
    let c = out.categories.entry(primary.to_owned()).or_default();
    c.requests += 1;
    c.tokens.add(u.total());
    for l in labels {
        out.categories
            .entry((*l).to_owned())
            .or_default()
            .labelled_requests += 1;
    }
    out.total.requests += 1;
    out.total.tokens.add(u.total());
}

/// Attribution over all sessions. `events` maps session id → events;
/// `redundant` holds event IDs that waste findings marked redundant.
pub fn attribute(
    usages: &[Usage],
    events: &BTreeMap<String, Vec<DiagEvent>>,
    redundant: &HashSet<&str>,
) -> Attribution {
    let mut out = Attribution {
        categories: CATEGORIES
            .iter()
            .map(|c| ((*c).to_owned(), CategoryTotals::default()))
            .collect(),
        total: CategoryTotals::default(),
        basis: vec![
            "A request's tool calls are inferred from order: the TOOL_CALL events between it and the next request of the session.",
            "Primary precedence: suspected_redundant > recovery > verification > implementation > exploration > overhead; unknown when the request or session has no timestamps/events.",
            "verification needs a recognised test/build/lint command (cmd_kind); data imported before cmd_kind existed counts shell commands as exploration until re-imported.",
            "Shares describe where known tokens went; they are not savings.",
        ],
    };
    let mut by_session: BTreeMap<&str, Vec<&Usage>> = BTreeMap::new();
    for u in usages {
        by_session.entry(u.session_id.as_str()).or_default().push(u);
    }
    let empty = Vec::new();
    for (sid, us) in by_session {
        session(&us, events.get(sid).unwrap_or(&empty), redundant, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use token_autopsy_air::{Provider, SourceMode, SourceRef};

    fn u(key: &str, sid: &str, minute: Option<u32>, total: Option<u64>) -> Usage {
        Usage {
            request_key: key.into(),
            provider: Provider::ClaudeCode,
            session_id: sid.into(),
            agent_id: None,
            turn_id: None,
            timestamp_utc: minute.map(|m| format!("2026-11-01T10:{m:02}:00Z")),
            model: None,
            input_uncached: total,
            input_cache_read: Some(0),
            input_cache_write: Some(0),
            output_total: Some(0),
            reasoning_subset: None,
            raw_total: None,
            cache_write_1h: None,
            speed: None,
            inference_geo: None,
            source_mode: SourceMode::Delta,
            source_ref: SourceRef {
                source_id: "s".into(),
                record_offset: None,
                record_id: None,
                digest: None,
            },
            quality_flags: vec![],
        }
    }
    fn e(id: &str, ty: &str, minute: u32, sec: u32, payload: Value) -> DiagEvent {
        DiagEvent {
            event_id: id.into(),
            event_type: ty.into(),
            timestamp_utc: Some(format!("2026-11-01T10:{minute:02}:{sec:02}Z")),
            tool_call_id: None,
            request_id: None,
            payload,
        }
    }

    #[test]
    fn primary_categories_are_exclusive_and_conserve_tokens() {
        let usages = vec![
            u("r1", "s", Some(0), Some(100)), // read → exploration
            u("r2", "s", Some(1), Some(200)), // edit → implementation
            u("r3", "s", Some(2), Some(300)), // cargo test (fails) → verification
            u("r4", "s", Some(3), Some(400)), // after failure, edit → recovery
            u("r5", "s", Some(4), None),      // no calls → overhead, unknown tokens
            u("r6", "s", Some(5), Some(50)),  // redundant read → suspected_redundant
            u("r7", "s", None, Some(7)),      // no timestamp → unknown
            u("r8", "t", Some(0), Some(8)),   // session without events → unknown
        ];
        let mut ev = BTreeMap::new();
        ev.insert(
            "s".to_owned(),
            vec![
                e("c1", "TOOL_CALL", 0, 5, json!({"tool_class": "read"})),
                e("c2", "TOOL_CALL", 1, 5, json!({"tool_class": "edit"})),
                e(
                    "c3",
                    "TOOL_CALL",
                    2,
                    5,
                    json!({"tool_class": "exec", "cmd_kind": "test"}),
                ),
                e("x3", "TOOL_RESULT", 2, 30, json!({"is_error": true})),
                e("c4", "TOOL_CALL", 3, 5, json!({"tool_class": "edit"})),
                e("x4", "TOOL_RESULT", 3, 30, json!({"is_error": false})),
                e("c6", "TOOL_CALL", 5, 5, json!({"tool_class": "read"})),
            ],
        );
        let redundant: HashSet<&str> = ["c6"].into_iter().collect();
        let a = attribute(&usages, &ev, &redundant);
        let req = |c: &str| a.categories[c].requests;
        assert_eq!(
            (
                req("exploration"),
                req("implementation"),
                req("verification"),
                req("recovery"),
                req("overhead"),
                req("suspected_redundant"),
                req("unknown")
            ),
            (1, 1, 1, 1, 1, 1, 2)
        );
        // Conservation: primary shares add up to the total, known and unknown.
        let sum_req: u64 = a.categories.values().map(|c| c.requests).sum();
        let sum_tok: u64 = a.categories.values().map(|c| c.tokens.known).sum();
        let sum_unk: u64 = a.categories.values().map(|c| c.tokens.unknown_count).sum();
        assert_eq!(
            (sum_req, sum_tok, sum_unk),
            (8, 100 + 200 + 300 + 400 + 50 + 7 + 8, 1)
        );
        assert_eq!((a.total.requests, a.total.tokens.known), (8, 1065));
        // Secondary labels overlap: the recovery request is also implementation.
        assert_eq!(a.categories["implementation"].labelled_requests, 2);
    }
}
