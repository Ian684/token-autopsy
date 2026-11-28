//! Session timeline and wall time (AGENTS.md §6.1).
//!
//! Tool spans come from TOOL_CALL → TOOL_RESULT pairs with the same
//! `tool_call_id`. Parallel tools overlap, so their wall time is the **union**
//! of intervals; `tool_work_ms` (the plain sum) is reported separately and is
//! always ≥ the union. Events whose timestamp cannot be parsed are counted,
//! never placed at a guessed time.

use serde::Serialize;
use token_autopsy_air::parse_rfc3339_ms;

/// One event as the timeline needs it (decoupled from the store's row type).
#[derive(Debug, Clone)]
pub struct TimedEvent {
    pub event_type: String,
    pub timestamp_utc: Option<String>,
    pub tool_call_id: Option<String>,
    pub tool_name: Option<String>,
    pub is_error: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ToolSpan {
    pub tool_call_id: String,
    pub tool_name: Option<String>,
    pub start_ms: i64,
    pub end_ms: i64,
    pub is_error: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Gap {
    pub start_ms: i64,
    pub end_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Timeline {
    pub events: u64,
    pub untimed_events: u64,
    pub first_ms: Option<i64>,
    pub last_ms: Option<i64>,
    /// last − first over timed events.
    pub span_ms: Option<i64>,
    pub tool_calls: u64,
    pub tool_results: u64,
    pub paired_tools: u64,
    /// Calls without a result (still running, cancelled, or not logged).
    pub unpaired_calls: u64,
    /// Results without a matching call in this session.
    pub orphan_results: u64,
    /// Result observed before its call (clock or ordering issue); excluded from spans.
    pub negative_spans: u64,
    pub tool_wall_ms: i64,
    pub tool_work_ms: i64,
    pub max_concurrency: u64,
    pub tool_errors: u64,
    /// Longest gaps between consecutive timed events at or above the threshold.
    pub idle_gaps: Vec<Gap>,
    pub idle_threshold_ms: i64,
    pub spans: Vec<ToolSpan>,
}

/// Merges intervals and returns the total covered length.
pub fn union_ms(spans: &[(i64, i64)]) -> i64 {
    let mut v: Vec<(i64, i64)> = spans.iter().copied().filter(|(s, e)| e >= s).collect();
    v.sort_unstable();
    let mut total = 0;
    let mut cur: Option<(i64, i64)> = None;
    for (s, e) in v {
        cur = match cur {
            Some((cs, ce)) if s <= ce => Some((cs, ce.max(e))),
            Some((cs, ce)) => {
                total += ce - cs;
                Some((s, e))
            }
            None => Some((s, e)),
        };
    }
    if let Some((cs, ce)) = cur {
        total += ce - cs;
    }
    total
}

/// Maximum number of simultaneously open intervals (end is exclusive).
pub fn max_concurrency(spans: &[(i64, i64)]) -> u64 {
    let mut pts: Vec<(i64, i32)> = Vec::with_capacity(spans.len() * 2);
    for &(s, e) in spans {
        if e > s {
            pts.push((s, 1));
            pts.push((e, -1));
        }
    }
    pts.sort_unstable(); // at equal time, -1 sorts before +1: touching spans do not overlap
    let (mut cur, mut best) = (0i64, 0i64);
    for (_, d) in pts {
        cur += i64::from(d);
        best = best.max(cur);
    }
    best as u64
}

pub fn build(events: &[TimedEvent], idle_threshold_ms: i64, max_gaps: usize) -> Timeline {
    let mut times: Vec<i64> = Vec::new();
    let mut untimed = 0u64;
    let mut calls: std::collections::BTreeMap<String, (Option<i64>, Option<String>)> =
        Default::default();
    let mut spans = Vec::new();
    let (mut n_calls, mut n_results, mut orphans, mut negative, mut errors) = (0, 0, 0, 0, 0);

    for e in events {
        let t = e.timestamp_utc.as_deref().and_then(parse_rfc3339_ms);
        match t {
            Some(t) => times.push(t),
            None => untimed += 1,
        }
        match e.event_type.as_str() {
            "TOOL_CALL" => {
                n_calls += 1;
                if let Some(id) = &e.tool_call_id {
                    calls.insert(id.clone(), (t, e.tool_name.clone()));
                }
            }
            "TOOL_RESULT" => {
                n_results += 1;
                if e.is_error == Some(true) {
                    errors += 1;
                }
                match e
                    .tool_call_id
                    .as_ref()
                    .and_then(|id| calls.remove(id).map(|c| (id, c)))
                {
                    Some((id, (Some(s), name))) => match t {
                        Some(end) if end >= s => spans.push(ToolSpan {
                            tool_call_id: id.clone(),
                            tool_name: name,
                            start_ms: s,
                            end_ms: end,
                            is_error: e.is_error,
                        }),
                        Some(_) => negative += 1,
                        None => {}
                    },
                    Some((_, (None, _))) => {}
                    None => orphans += 1,
                }
            }
            _ => {}
        }
    }

    times.sort_unstable();
    let mut gaps: Vec<Gap> = times
        .windows(2)
        .filter(|w| w[1] - w[0] >= idle_threshold_ms)
        .map(|w| Gap {
            start_ms: w[0],
            end_ms: w[1],
        })
        .collect();
    gaps.sort_by_key(|g| std::cmp::Reverse(g.end_ms - g.start_ms));
    gaps.truncate(max_gaps);

    let pairs: Vec<(i64, i64)> = spans.iter().map(|s| (s.start_ms, s.end_ms)).collect();
    Timeline {
        events: events.len() as u64,
        untimed_events: untimed,
        first_ms: times.first().copied(),
        last_ms: times.last().copied(),
        span_ms: times.first().zip(times.last()).map(|(a, b)| b - a),
        tool_calls: n_calls,
        tool_results: n_results,
        paired_tools: spans.len() as u64 + negative,
        unpaired_calls: calls.len() as u64,
        orphan_results: orphans,
        negative_spans: negative,
        tool_wall_ms: union_ms(&pairs),
        tool_work_ms: pairs.iter().map(|(s, e)| e - s).sum(),
        max_concurrency: max_concurrency(&pairs),
        tool_errors: errors,
        idle_gaps: gaps,
        idle_threshold_ms,
        spans,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(kind: &str, ts: &str, id: Option<&str>) -> TimedEvent {
        TimedEvent {
            event_type: kind.into(),
            timestamp_utc: (!ts.is_empty()).then(|| ts.to_owned()),
            tool_call_id: id.map(str::to_owned),
            tool_name: Some("t".into()),
            is_error: None,
        }
    }

    #[test]
    fn union_and_concurrency() {
        let s = [(0, 10), (5, 15), (20, 25)];
        assert_eq!(union_ms(&s), 20);
        assert_eq!(max_concurrency(&s), 2);
        assert_eq!(union_ms(&[(0, 10), (10, 20)]), 20);
        assert_eq!(
            max_concurrency(&[(0, 10), (10, 20)]),
            1,
            "touching is not overlapping"
        );
        assert_eq!(union_ms(&[(0, 100), (10, 20), (30, 40)]), 100);
        assert_eq!(union_ms(&[]), 0);
    }

    #[test]
    fn union_never_exceeds_sum_or_span() {
        // Deterministic pseudo-random intervals.
        let mut x: u64 = 42;
        for _ in 0..500 {
            let mut v = Vec::new();
            for _ in 0..(x % 12) {
                x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
                let s = (x >> 40) as i64 % 1000;
                let l = (x >> 20) as i64 % 300;
                v.push((s, s + l));
            }
            let sum: i64 = v.iter().map(|(s, e)| e - s).sum();
            let u = union_ms(&v);
            assert!(u <= sum);
            if let (Some(min), Some(max)) =
                (v.iter().map(|p| p.0).min(), v.iter().map(|p| p.1).max())
            {
                assert!(u <= max - min);
            }
            assert!(max_concurrency(&v) as usize <= v.len());
        }
    }

    #[test]
    fn pairs_parallel_tools_and_counts_gaps() {
        let evs = vec![
            ev("USER_REQUEST", "2026-11-01T00:00:00Z", None),
            ev("TOOL_CALL", "2026-11-01T00:00:01Z", Some("a")),
            ev("TOOL_CALL", "2026-11-01T00:00:02Z", Some("b")),
            ev("TOOL_RESULT", "2026-11-01T00:00:05Z", Some("a")),
            ev("TOOL_RESULT", "2026-11-01T00:00:06Z", Some("b")),
            ev("TOOL_CALL", "2026-11-01T00:10:00Z", Some("c")), // no result
            ev("TOOL_RESULT", "2026-11-01T00:10:01Z", Some("zzz")), // orphan
            ev("TOOL_CALL", "2026-11-01T00:10:02Z", Some("d")),
            ev("TOOL_RESULT", "2026-11-01T00:10:01Z", Some("d")), // before its call
            ev("MODEL_USAGE", "not a time", None),
        ];
        let t = build(&evs, 5 * 60_000, 3);
        assert_eq!(t.tool_calls, 4);
        assert_eq!(t.paired_tools, 3);
        assert_eq!(t.unpaired_calls, 1);
        assert_eq!(t.orphan_results, 1);
        assert_eq!(t.negative_spans, 1);
        assert_eq!(t.tool_work_ms, 4_000 + 4_000);
        assert_eq!(t.tool_wall_ms, 5_000); // [1,5] ∪ [2,6]
        assert_eq!(t.max_concurrency, 2);
        assert_eq!(t.untimed_events, 1);
        assert_eq!(t.span_ms, Some(602_000));
        assert_eq!(t.idle_gaps.len(), 1);
        assert_eq!(t.idle_gaps[0].end_ms - t.idle_gaps[0].start_ms, 594_000);
    }
}
