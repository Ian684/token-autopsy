//! Live waste guard for `token-autopsy watch --guard`.
//!
//! Runs state-aware waste diagnosis (R01–R06), rolling cache-read ratio
//! checks (after warmup), and optional token/cost budget checks on sessions
//! touched by each poll, deduplicating alerts by key.

use std::collections::BTreeSet;

use serde::Serialize;
use token_autopsy_analysis::diagnose::Level;
use token_autopsy_analysis::pricing::{self, PriceTable};
use token_autopsy_server::service::run_diagnosis;
use token_autopsy_store::{Filter, Store};

#[derive(Debug, Clone)]
pub struct GuardConfig {
    pub min_confidence: Level,
    pub min_cache_share: f64,
    /// Minimum request count before checking cache-read share (warmup guard).
    pub min_requests_for_cache: u64,
    /// Optional per-session token budget ceiling (sum of known token parts).
    pub max_tokens: Option<u64>,
    /// Optional per-session list-price API-equivalent cost ceiling in USD.
    pub max_cost_usd: Option<f64>,
    /// Exit non-zero when any guard alert fires (for CI / scripts).
    pub fail_on_alert: bool,
}

impl Default for GuardConfig {
    fn default() -> Self {
        GuardConfig {
            min_confidence: Level::Medium,
            min_cache_share: 0.30,
            min_requests_for_cache: 4,
            max_tokens: None,
            max_cost_usd: None,
            fail_on_alert: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GuardAlert {
    pub kind: &'static str,
    pub session_id: String,
    pub rule_id: String,
    pub severity: String,
    pub summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimated_context_tokens: Option<u64>,
}

/// Evaluate touched sessions against waste rules, cache-read ratio floor,
/// and optional token/cost budgets. Inserts newly reported keys into `seen`
/// so each alert fires once.
pub fn evaluate_guard(
    store: &Store,
    sessions: &[String],
    seen: &mut BTreeSet<String>,
    cfg: &GuardConfig,
) -> Vec<GuardAlert> {
    let mut alerts = Vec::new();
    let table = cfg.max_cost_usd.map(|_| PriceTable::builtin());
    for sid in sessions {
        let f = Filter {
            session_id: Some(sid.clone()),
            ..Default::default()
        };
        if let Ok((findings, _)) = run_diagnosis(store, &f) {
            for finding in findings {
                if finding.confidence_level < cfg.min_confidence {
                    continue;
                }
                if !seen.insert(finding.finding_id.clone()) {
                    continue;
                }
                alerts.push(GuardAlert {
                    kind: "waste_finding",
                    session_id: sid.clone(),
                    rule_id: finding.rule_id.to_owned(),
                    severity: format!("{:?}", finding.severity).to_ascii_lowercase(),
                    summary: finding.rule_name.to_owned(),
                    estimated_context_tokens: finding.impact.estimated_context_tokens,
                });
            }
        }
        if let Ok(totals) = store.usage_totals(&f) {
            let inp = totals.input_uncached.known
                + totals.input_cache_read.known
                + totals.input_cache_write.known;
            let known_total = inp + totals.output_total.known;
            if totals.requests >= cfg.min_requests_for_cache && inp > 0 {
                let share = totals.input_cache_read.known as f64 / inp as f64;
                let key = format!("cache_drop:{sid}");
                if share < cfg.min_cache_share && seen.insert(key) {
                    alerts.push(GuardAlert {
                        kind: "cache_read_drop",
                        session_id: sid.clone(),
                        rule_id: "CACHE".to_owned(),
                        severity: "medium".to_owned(),
                        summary: format!(
                            "cache-read share dropped to {:.1}% (floor {:.1}%)",
                            share * 100.0,
                            cfg.min_cache_share * 100.0
                        ),
                        estimated_context_tokens: Some(totals.input_uncached.known),
                    });
                }
            }
            if let Some(limit) = cfg.max_tokens {
                let key = format!("budget_tokens:{sid}");
                if known_total > limit && seen.insert(key) {
                    alerts.push(GuardAlert {
                        kind: "token_budget_exceeded",
                        session_id: sid.clone(),
                        rule_id: "BUDGET_TOKENS".to_owned(),
                        severity: "high".to_owned(),
                        summary: format!("session tokens reached {known_total} (budget {limit})"),
                        estimated_context_tokens: Some(known_total),
                    });
                }
            }
        }
        if let (Some(limit), Some(tbl)) = (cfg.max_cost_usd, &table)
            && let Ok(rows) = store.usage_rows(&f)
        {
            let cost = pricing::summarize(tbl, &rows);
            if cost.coverage != "none"
                && let Ok(usd) = cost.usd.parse::<f64>()
                && usd > limit
                && seen.insert(format!("budget_cost:{sid}"))
            {
                alerts.push(GuardAlert {
                    kind: "cost_budget_exceeded",
                    session_id: sid.clone(),
                    rule_id: "BUDGET_COST".to_owned(),
                    severity: "high".to_owned(),
                    summary: format!(
                        "estimated cost reached ${usd:.4} (budget ${limit:.4}, coverage: {})",
                        cost.coverage
                    ),
                    estimated_context_tokens: None,
                });
            }
        }
    }
    alerts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(tag: &str, lines: &str) -> (std::path::PathBuf, Store) {
        let dir = std::env::temp_dir().join(format!(
            "ta-guard-{tag}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("test.db");
        let log = dir.join("s.jsonl");
        std::fs::write(&log, lines).unwrap();
        let mut store = Store::open(&db).unwrap();
        store.ingest_file_agent("gemini", &log).unwrap();
        (dir, store)
    }

    #[test]
    fn guard_suppresses_early_warmup_and_flags_after_threshold() {
        let lines = concat!(
            r#"{"sessionId":"gs-low","id":"r1","type":"gemini","model":"gemini-2.5-pro","timestamp":"2026-12-30T10:00:00Z","usageMetadata":{"promptTokenCount":1000,"cachedContentTokenCount":50,"candidatesTokenCount":100}}"#,
            "\n",
            r#"{"sessionId":"gs-low","id":"r2","type":"gemini","model":"gemini-2.5-pro","timestamp":"2026-12-30T10:00:05Z","usageMetadata":{"promptTokenCount":1000,"cachedContentTokenCount":50,"candidatesTokenCount":100}}"#,
            "\n"
        );
        let (dir, store) = temp_store("warmup", lines);
        let mut seen = BTreeSet::new();

        // Default warmup threshold is 4 requests: 2 requests must stay silent.
        let cfg = GuardConfig::default();
        assert!(
            evaluate_guard(&store, &["gs-low".into()], &mut seen, &cfg)
                .iter()
                .all(|a| a.kind != "cache_read_drop")
        );

        // Lowering min_requests_for_cache to 2 fires the alert once.
        let active_cfg = GuardConfig {
            min_requests_for_cache: 2,
            ..cfg
        };
        let first = evaluate_guard(&store, &["gs-low".into()], &mut seen, &active_cfg);
        assert!(first.iter().any(|a| a.kind == "cache_read_drop"));

        // Second evaluation with same `seen` must not re-fire the same alert.
        let second = evaluate_guard(&store, &["gs-low".into()], &mut seen, &active_cfg);
        assert!(second.iter().all(|a| a.kind != "cache_read_drop"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn guard_flags_token_budget_even_with_unknown_cache_write() {
        let lines = concat!(
            r#"{"sessionId":"gs-bud","id":"r1","type":"gemini","model":"gemini-2.5-pro","timestamp":"2026-12-30T10:00:00Z","usageMetadata":{"promptTokenCount":1000,"cachedContentTokenCount":900,"candidatesTokenCount":200}}"#,
            "\n"
        );
        let (dir, store) = temp_store("budget", lines);
        let mut seen = BTreeSet::new();
        let cfg = GuardConfig {
            max_tokens: Some(1000),
            ..Default::default()
        };
        let alerts = evaluate_guard(&store, &["gs-bud".into()], &mut seen, &cfg);
        assert!(alerts.iter().any(|a| a.kind == "token_budget_exceeded"));
        let again = evaluate_guard(&store, &["gs-bud".into()], &mut seen, &cfg);
        assert!(again.iter().all(|a| a.kind != "token_budget_exceeded"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn guard_flags_cost_budget_on_priced_claude_usage() {
        let dir = std::env::temp_dir().join(format!(
            "ta-guard-cost-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("test.db");
        let log = dir.join("claude.jsonl");
        let line = concat!(
            r#"{"sessionId":"cs-cost","type":"assistant","timestamp":"2026-12-30T10:00:00Z","message":{"id":"msg_1","model":"claude-sonnet-5-5","usage":{"input_tokens":100000,"cache_read_input_tokens":0,"cache_creation_input_tokens":0,"output_tokens":10000}}}"#,
            "\n"
        );
        std::fs::write(&log, line).unwrap();
        let mut store = Store::open(&db).unwrap();
        store
            .ingest_file(token_autopsy_air::Provider::ClaudeCode, &log)
            .unwrap();
        let mut seen = BTreeSet::new();
        let cfg = GuardConfig {
            max_cost_usd: Some(0.01),
            ..Default::default()
        };
        let alerts = evaluate_guard(&store, &["cs-cost".into()], &mut seen, &cfg);
        assert!(
            alerts.iter().any(|a| a.kind == "cost_budget_exceeded"),
            "expected cost alert, got {alerts:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
