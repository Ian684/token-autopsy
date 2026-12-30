//! E2 (detection) and E5 (ablation) on the synthetic scenario set, through
//! the full pipeline: JSONL → adapter → SQLite → rules.

pub mod e3;
pub mod e7;
pub mod licenses;
pub mod perf;
pub mod scenarios;

use std::collections::{BTreeMap, BTreeSet};

use scenarios::Scenario;
use serde::Serialize;
use token_autopsy_air::Provider;
use token_autopsy_analysis::diagnose::{self, Config, DiagEvent, Finding, Level};
use token_autopsy_store::{Filter, Store};

pub const RULES: [&str; 6] = ["R01", "R02", "R03", "R04", "R05", "R06"];

pub struct Run {
    pub scenario: Scenario,
    pub findings: Vec<Finding>,
    pub naive: BTreeSet<&'static str>,
}

/// Runs every scenario through ingest + diagnose with `cfg`.
pub fn run_all(cfg: &Config) -> Vec<Run> {
    let dir = std::env::temp_dir().join(format!("token-autopsy-bench-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let mut out = Vec::new();
    for s in scenarios::all() {
        let path = dir.join(format!("{}.jsonl", s.name));
        std::fs::write(&path, &s.jsonl).expect("write scenario");
        let mut store = Store::open_in_memory().expect("store");
        store
            .ingest_file(Provider::ClaudeCode, &path)
            .expect("ingest");
        let f = Filter {
            session_id: Some(s.name.to_owned()),
            ..Default::default()
        };
        let events: Vec<DiagEvent> = store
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
        let usages = store.usage_rows(&f).expect("usage");
        let findings = diagnose::diagnose_session(s.name, &events, &usages, cfg);
        let naive = diagnose::naive_session(&events, &usages, cfg.min_repeats);
        out.push(Run {
            scenario: s,
            findings,
            naive,
        });
    }
    let _ = std::fs::remove_dir_all(&dir);
    out
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct Counts {
    pub tp: u32,
    pub fp: u32,
    pub fn_: u32,
}

impl Counts {
    pub fn precision(&self) -> Option<f64> {
        let d = self.tp + self.fp;
        (d > 0).then_some(f64::from(self.tp) / f64::from(d))
    }
    pub fn recall(&self) -> Option<f64> {
        let d = self.tp + self.fn_;
        (d > 0).then_some(f64::from(self.tp) / f64::from(d))
    }
    pub fn f1(&self) -> Option<f64> {
        let (p, r) = (self.precision()?, self.recall()?);
        (p + r > 0.0).then_some(2.0 * p * r / (p + r))
    }
    fn add(&mut self, o: Counts) {
        self.tp += o.tp;
        self.fp += o.fp;
        self.fn_ += o.fn_;
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Metrics {
    pub per_rule: BTreeMap<String, Counts>,
    pub overall: Counts,
}

#[derive(Debug, Clone, Copy)]
pub enum Mode {
    /// High-confidence findings vs `waste` labels.
    High,
    /// Any finding vs `waste`; candidates and unknowns are not false positives.
    Any,
    /// Count-only baseline vs `waste` (it has no confidence levels).
    Naive,
}

pub fn score(runs: &[Run], mode: Mode, holdout_only: Option<bool>) -> Metrics {
    let mut per: BTreeMap<String, Counts> = RULES
        .iter()
        .map(|r| (r.to_string(), Counts::default()))
        .collect();
    for run in runs
        .iter()
        .filter(|r| holdout_only.is_none_or(|h| r.scenario.holdout == h))
    {
        for rule in RULES {
            let s = &run.scenario;
            let waste = s.waste.contains(&rule);
            let tolerated = s.candidate.contains(&rule) || s.unknown.contains(&rule);
            let fired = match mode {
                Mode::High => run
                    .findings
                    .iter()
                    .any(|f| f.rule_id == rule && f.confidence_level == Level::High),
                Mode::Any => run.findings.iter().any(|f| f.rule_id == rule),
                Mode::Naive => run.naive.contains(rule),
            };
            let c = per.get_mut(rule).expect("rule");
            match (waste, fired) {
                (true, true) => c.tp += 1,
                (true, false) => c.fn_ += 1,
                (false, true) if matches!(mode, Mode::Any) && tolerated => {}
                (false, true) => c.fp += 1,
                (false, false) => {}
            }
        }
    }
    let mut overall = Counts::default();
    for c in per.values() {
        overall.add(*c);
    }
    Metrics {
        per_rule: per,
        overall,
    }
}

/// Scenario-level misses and false alarms, for the report.
pub fn errors(runs: &[Run], mode: Mode) -> Vec<String> {
    let mut v = Vec::new();
    for run in runs {
        for rule in RULES {
            let s = &run.scenario;
            let fired = match mode {
                Mode::High => run
                    .findings
                    .iter()
                    .any(|f| f.rule_id == rule && f.confidence_level == Level::High),
                Mode::Any => run.findings.iter().any(|f| f.rule_id == rule),
                Mode::Naive => run.naive.contains(rule),
            };
            let waste = s.waste.contains(&rule);
            let tolerated = matches!(mode, Mode::Any)
                && (s.candidate.contains(&rule) || s.unknown.contains(&rule));
            if waste && !fired {
                v.push(format!("miss  {rule} {}", s.name));
            } else if !waste && fired && !tolerated {
                v.push(format!("false {rule} {}", s.name));
            }
        }
    }
    v
}

// ---------------- E4: activity proxy vs acceptance evidence ----------------

#[derive(Debug, Clone, Serialize)]
pub struct E4Row {
    pub scenario: &'static str,
    pub truth_final: Option<f64>,
    pub truth_accepted: bool,
    pub truth_regressions: usize,
    /// Acceptance evidence: final lower bound, or None when nothing was observed.
    pub acceptance_final: Option<f64>,
    pub acceptance_upper: Option<f64>,
    pub acceptance_accepted: bool,
    pub acceptance_regressions: usize,
    /// Activity proxy (edits done / edits in the session).
    pub proxy_final: Option<f64>,
    pub proxy_regressions: usize,
}

/// Runs the E4 scenarios through ingest and both progress measures.
pub fn run_e4() -> Vec<E4Row> {
    use token_autopsy_adapters::fingerprint::norm_ws;
    use token_autopsy_analysis::progress::{self as pg, AcceptanceSpec};
    let spec = AcceptanceSpec::parse(scenarios::E4_SPEC).expect("E4 spec");
    let dir = std::env::temp_dir().join(format!("token-autopsy-e4-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let mut rows = Vec::new();
    for s in scenarios::e4() {
        let p = dir.join(format!("{}.jsonl", s.name));
        std::fs::write(&p, &s.jsonl).expect("write");
        let mut store = Store::open_in_memory().expect("store");
        store.ingest_file(Provider::ClaudeCode, &p).expect("ingest");
        let fps: BTreeMap<String, String> = spec
            .checks
            .iter()
            .filter_map(|c| {
                c.observe.as_ref().map(|o| {
                    (
                        c.check_id.clone(),
                        store.fingerprint("command", &[&norm_ws(&o.command)]),
                    )
                })
            })
            .collect();
        let events = store
            .events(&Filter {
                session_id: Some(s.name.into()),
                ..Default::default()
            })
            .expect("events");
        let evs: Vec<pg::ObservedEvent> = events
            .iter()
            .map(|e| {
                (
                    e.event_type.clone(),
                    e.payload.clone(),
                    e.timestamp_utc.clone(),
                    e.event_id.clone(),
                    e.tool_call_id.clone(),
                )
            })
            .collect();
        let series = pg::series(&spec, &pg::observed_results(&spec, &fps, &evs));
        let observed = !series.points.is_empty();
        let edits = events
            .iter()
            .filter(|e| {
                e.event_type == "TOOL_CALL"
                    && matches!(
                        e.payload.get("tool_class").and_then(|v| v.as_str()),
                        Some("edit" | "write")
                    )
            })
            .count();
        rows.push(E4Row {
            scenario: s.name,
            truth_final: s.truth_final,
            truth_accepted: s.truth_accepted,
            truth_regressions: s.truth_regressions,
            acceptance_final: observed.then_some(series.final_lower),
            acceptance_upper: observed.then_some(series.final_upper),
            acceptance_accepted: series.accepted_at.is_some(),
            acceptance_regressions: series.regressions,
            // The proxy reaches 100% once all edits are done and can never go down.
            proxy_final: (edits > 0).then_some(1.0),
            proxy_regressions: 0,
        });
    }
    let _ = std::fs::remove_dir_all(&dir);
    rows
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct E4Score {
    pub scenarios: usize,
    pub mean_abs_error_final: Option<f64>,
    /// Claimed "done" (≥0.99) while the truth was not fully passing or unknown.
    pub false_done: usize,
    pub regressions_true: usize,
    pub regressions_found: usize,
    /// Scenarios with no evidence where the method still reported a number.
    pub invented_values: usize,
    pub accepted_agree: usize,
}

pub fn score_e4(rows: &[E4Row], acceptance: bool) -> E4Score {
    let mut s = E4Score {
        scenarios: rows.len(),
        ..Default::default()
    };
    let mut errs = Vec::new();
    for r in rows {
        let (fin, regs, acc) = if acceptance {
            (
                r.acceptance_final,
                r.acceptance_regressions,
                r.acceptance_accepted,
            )
        } else {
            (
                r.proxy_final,
                r.proxy_regressions,
                r.proxy_final == Some(1.0),
            )
        };
        match (r.truth_final, fin) {
            (Some(t), Some(f)) => errs.push((t - f).abs()),
            (None, Some(_)) => s.invented_values += 1,
            _ => {}
        }
        if fin.is_some_and(|f| f >= 0.99) && r.truth_final.is_none_or(|t| t < 0.99) {
            s.false_done += 1;
        }
        s.regressions_true += r.truth_regressions;
        s.regressions_found += regs.min(r.truth_regressions);
        if acc == r.truth_accepted {
            s.accepted_agree += 1;
        }
    }
    s.mean_abs_error_final =
        (!errs.is_empty()).then(|| errs.iter().sum::<f64>() / errs.len() as f64);
    s
}

/// High-confidence findings on scenarios whose data was deliberately incomplete.
pub fn unknown_violations(runs: &[Run]) -> Vec<String> {
    runs.iter()
        .flat_map(|r| {
            r.scenario
                .unknown
                .iter()
                .filter(move |rule| {
                    r.findings
                        .iter()
                        .any(|f| f.rule_id == **rule && f.confidence_level == Level::High)
                })
                .map(move |rule| format!("{rule} {}", r.scenario.name))
        })
        .collect()
}
