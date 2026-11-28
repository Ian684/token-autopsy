//! Non-token measures for the flame graph (AGENTS.md §3 Token Profiler:
//! cost and time). Both are additive per request, so the tree stays
//! conserved; both say when a value is unknown.

use std::collections::HashMap;

use token_autopsy_air::Usage;

use crate::pricing::PriceTable;

/// Cost of each request in micro-USD (list-price estimate). `None` when the
/// request cannot be priced (unknown model, incomplete usage, …).
pub fn cost_micro_usd(table: &PriceTable, u: &Usage) -> Option<u64> {
    // femto-USD → micro-USD, rounded to nearest.
    table
        .price(u)
        .ok()
        .map(|f| ((f + 500_000_000) / 1_000_000_000) as u64)
}

/// Inferred active time per request: from its timestamp to the next request
/// of the same session, capped at `cap_ms` (longer gaps are idle, not work).
/// The last request of a session, and untimed requests, are unknown.
pub fn active_ms(usages: &[Usage], cap_ms: i64) -> HashMap<String, u64> {
    let mut by: HashMap<(&str, &str), Vec<(i64, &str)>> = HashMap::new();
    for u in usages {
        if let Some(t) = u
            .timestamp_utc
            .as_deref()
            .and_then(token_autopsy_air::parse_rfc3339_ms)
        {
            by.entry((u.provider.as_str(), u.session_id.as_str()))
                .or_default()
                .push((t, u.request_key.as_str()));
        }
    }
    let mut out = HashMap::new();
    for (_, mut v) in by {
        v.sort();
        for w in v.windows(2) {
            out.insert(w[0].1.to_owned(), (w[1].0 - w[0].0).clamp(0, cap_ms) as u64);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{build_tree_by, reconcile_by};
    use token_autopsy_air::{Provider, SourceMode, SourceRef};

    fn u(key: &str, sid: &str, ts: Option<&str>) -> Usage {
        Usage {
            request_key: key.into(),
            provider: Provider::ClaudeCode,
            session_id: sid.into(),
            agent_id: None,
            turn_id: None,
            timestamp_utc: ts.map(str::to_owned),
            model: Some("unpriced-model".into()),
            input_uncached: Some(1),
            input_cache_read: Some(0),
            input_cache_write: Some(0),
            output_total: Some(1),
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

    #[test]
    fn active_time_is_capped_unknown_at_the_end_and_conserved() {
        let us = vec![
            u("a", "s", Some("2026-11-01T10:00:00Z")),
            u("b", "s", Some("2026-11-01T10:00:30Z")),
            u("c", "s", Some("2026-11-01T11:00:00Z")), // 59.5 min gap → capped
            u("d", "s", None),
            u("e", "t", Some("2026-11-01T10:00:00Z")),
        ];
        let m = active_ms(&us, 5 * 60_000);
        assert_eq!(m.get("a"), Some(&30_000));
        assert_eq!(m.get("b"), Some(&300_000));
        assert_eq!((m.get("c"), m.get("d"), m.get("e")), (None, None, None));
        let f = |x: &Usage| m.get(&x.request_key).copied();
        let tree = build_tree_by(&us, &f, "all");
        let r = reconcile_by(&tree, &us, &f);
        assert!(r.conserved);
        assert_eq!((r.tree_known, r.tree_unknown_requests), (330_000, 3));
    }

    #[test]
    fn unpriced_requests_have_unknown_cost() {
        let t = PriceTable::builtin();
        assert_eq!(cost_micro_usd(&t, &u("a", "s", None)), None);
    }
}
