//! E2 (detection) and E5 (ablation) on the synthetic scenario set, through
//! the full pipeline: JSONL → adapter → SQLite → rules.

pub mod scenarios;

use std::collections::{BTreeMap, BTreeSet};

use agentdoctor_air::Provider;
use agentdoctor_analysis::diagnose::{self, Config, DiagEvent, Finding, Level};
use agentdoctor_store::{Filter, Store};
use scenarios::Scenario;
use serde::Serialize;

pub const RULES: [&str; 6] = ["R01", "R02", "R03", "R04", "R05", "R06"];

pub struct Run {
    pub scenario: Scenario,
    pub findings: Vec<Finding>,
    pub naive: BTreeSet<&'static str>,
}

/// Runs every scenario through ingest + diagnose with `cfg`.
pub fn run_all(cfg: &Config) -> Vec<Run> {
    let dir = std::env::temp_dir().join(format!("agentdoctor-bench-{}", std::process::id()));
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
        (d > 0).then(|| f64::from(self.tp) / f64::from(d))
    }
    pub fn recall(&self) -> Option<f64> {
        let d = self.tp + self.fn_;
        (d > 0).then(|| f64::from(self.tp) / f64::from(d))
    }
    pub fn f1(&self) -> Option<f64> {
        let (p, r) = (self.precision()?, self.recall()?);
        (p + r > 0.0).then(|| 2.0 * p * r / (p + r))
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
