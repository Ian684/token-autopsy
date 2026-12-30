//! Live waste guard for `token-autopsy watch --guard`.
//!
//! Runs state-aware waste diagnosis (R01–R06) and rolling cache-read ratio
//! checks on sessions touched by each poll, deduplicating alerts by finding ID.

use std::collections::BTreeSet;

use serde::Serialize;
use token_autopsy_analysis::diagnose::Level;
use token_autopsy_server::service::run_diagnosis;
use token_autopsy_store::{Filter, Store};

#[derive(Debug, Clone)]
pub struct GuardConfig {
    pub min_confidence: Level,
    pub min_cache_share: f64,
}

impl Default for GuardConfig {
    fn default() -> Self {
        GuardConfig {
            min_confidence: Level::Medium,
            min_cache_share: 0.30,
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

/// Evaluate touched sessions against waste rules and cache-read ratio floor.
/// Inserts newly reported keys into `seen` so each alert fires once.
pub fn evaluate_guard(
    store: &Store,
    sessions: &[String],
    seen: &mut BTreeSet<String>,
    cfg: &GuardConfig,
) -> Vec<GuardAlert> {
    let mut alerts = Vec::new();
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
            if totals.requests >= 2 && inp > 0 {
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
        }
    }
    alerts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_flags_low_cache_share_once() {
        let dir = std::env::temp_dir().join(format!(
            "ta-guard-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("test.db");
        let log = dir.join("s.jsonl");
        let lines = concat!(
            r#"{"sessionId":"gs-low","id":"r1","type":"gemini","model":"gemini-2.5-pro","timestamp":"2026-12-30T10:00:00Z","usageMetadata":{"promptTokenCount":1000,"cachedContentTokenCount":50,"candidatesTokenCount":100}}"#,
            "\n",
            r#"{"sessionId":"gs-low","id":"r2","type":"gemini","model":"gemini-2.5-pro","timestamp":"2026-12-30T10:00:05Z","usageMetadata":{"promptTokenCount":1000,"cachedContentTokenCount":50,"candidatesTokenCount":100}}"#,
            "\n"
        );
        std::fs::write(&log, lines).unwrap();
        let mut store = Store::open(&db).unwrap();
        let rep = store.ingest_file_agent("gemini", &log).unwrap();
        assert_eq!(rep.usage_inserted, 2);

        let mut seen = BTreeSet::new();
        let cfg = GuardConfig::default();
        let first = evaluate_guard(&store, &["gs-low".into()], &mut seen, &cfg);
        assert!(first.iter().any(|a| a.kind == "cache_read_drop"));

        // Second evaluation with same `seen` must not re-fire the same alert.
        let second = evaluate_guard(&store, &["gs-low".into()], &mut seen, &cfg);
        assert!(second.iter().all(|a| a.kind != "cache_read_drop"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
