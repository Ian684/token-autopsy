//! Arm comparison (AGENTS.md §6.5): success rate over all runs, token and
//! time distributions, regressions, and a verdict that never claims more
//! than the evidence supports.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::replay::{RunResult, Status};
use crate::stats::{Dist, bootstrap_median_diff, dist, median, wilson};

#[derive(Debug, Clone, Serialize)]
pub struct ArmStats {
    pub arm_id: String,
    /// All scheduled runs, cancelled and failed ones included.
    pub runs: usize,
    pub status_counts: BTreeMap<String, usize>,
    pub successes: usize,
    pub success_rate: Option<f64>,
    pub success_ci95: Option<(f64, f64)>,
    /// Known tokens per run that actually ran (censored runs count what was
    /// spent up to the stop point, so this is a lower bound for them).
    pub tokens_total: Dist,
    /// Successful runs only; read with `n`.
    pub tokens_to_acceptance: Dist,
    pub wall_ms: Dist,
    pub regressions: usize,
    pub unknown_requests: u64,
    /// Runs whose cost was fully priced.
    pub cost_usd: Dist,
}

fn ran(r: &RunResult) -> bool {
    !matches!(r.status, Status::Cancelled | Status::Error)
}

pub fn arm_stats(arm_id: &str, runs: &[&RunResult]) -> ArmStats {
    let mut counts = BTreeMap::new();
    for r in runs {
        *counts.entry(r.status.as_str().to_owned()).or_insert(0) += 1;
    }
    let successes = runs
        .iter()
        .filter(|r| r.status == Status::Succeeded)
        .count();
    let tokens: Vec<f64> = runs
        .iter()
        .filter(|r| ran(r))
        .map(|r| r.tokens_known as f64)
        .collect();
    let tta: Vec<f64> = runs
        .iter()
        .filter_map(|r| r.tokens_to_acceptance.map(|t| t as f64))
        .collect();
    let wall: Vec<f64> = runs
        .iter()
        .filter(|r| ran(r))
        .filter_map(|r| r.wall_ms.map(|w| w as f64))
        .collect();
    let cost: Vec<f64> = runs
        .iter()
        .filter_map(|r| r.cost_usd.as_deref().and_then(|c| c.parse().ok()))
        .collect();
    ArmStats {
        arm_id: arm_id.to_owned(),
        runs: runs.len(),
        status_counts: counts,
        successes,
        success_rate: (!runs.is_empty()).then_some(successes as f64 / runs.len() as f64),
        success_ci95: wilson(successes, runs.len()),
        tokens_total: dist(&tokens),
        tokens_to_acceptance: dist(&tta),
        wall_ms: dist(&wall),
        regressions: runs.iter().map(|r| r.regressions).sum(),
        unknown_requests: runs.iter().map(|r| r.unknown_requests).sum(),
        cost_usd: dist(&cost),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Different task, spec, agent/model or runner: no comparison made.
    NotComparable,
    /// The candidate lost success rate beyond the margin or added regressions.
    QualityNotMaintained,
    /// Too few runs or a replay: direction only, not evidence.
    ObservedTrend,
    /// The CI of the difference includes zero.
    NoDifferenceDetected,
    /// The candidate used more tokens.
    CandidateUsesMore,
    /// Pre-registered gate, enough live runs, CI entirely below zero.
    VerifiedImprovement,
}

#[derive(Debug, Clone, Serialize)]
pub struct Comparison {
    pub baseline: ArmStats,
    pub candidate: ArmStats,
    pub runner: String,
    /// median(candidate tokens) − median(baseline tokens).
    pub median_tokens_delta: Option<f64>,
    pub delta_ci95: Option<(f64, f64)>,
    pub bootstrap_resamples: usize,
    /// `1 − candidate/baseline` on median total tokens; only reported when
    /// quality was maintained and the data are comparable.
    pub savings_ratio: Option<f64>,
    pub quality_maintained: bool,
    pub exploratory: bool,
    pub verdict: Verdict,
    pub reasons: Vec<String>,
}

pub struct CompareInput<'a> {
    pub baseline_id: &'a str,
    pub candidate_id: &'a str,
    pub baseline: Vec<&'a RunResult>,
    pub candidate: Vec<&'a RunResult>,
    pub runner: &'a str,
    pub margin: f64,
    pub pre_registered: bool,
    pub min_runs: usize,
    pub seed: u64,
    /// Reasons the two sides are not comparable (empty = comparable).
    pub incomparable: Vec<String>,
    /// Caveats that do not block the comparison.
    pub notes: Vec<String>,
}

/// Runs per arm below which no CI is computed, whatever the manifest says:
/// a bootstrap over one or two runs gives a zero-width interval.
pub const MIN_RUNS_FOR_CI: usize = 5;

pub fn compare(i: CompareInput) -> Comparison {
    const RESAMPLES: usize = 2000;
    let base = arm_stats(i.baseline_id, &i.baseline);
    let cand = arm_stats(i.candidate_id, &i.candidate);
    let tok = |v: &[&RunResult]| -> Vec<f64> {
        v.iter()
            .filter(|r| ran(r))
            .map(|r| r.tokens_known as f64)
            .collect()
    };
    let (ta, tb) = (tok(&i.baseline), tok(&i.candidate));
    let delta = match (median(&ta), median(&tb)) {
        (Some(a), Some(b)) => Some(b - a),
        _ => None,
    };
    let min_runs = i.min_runs.max(MIN_RUNS_FOR_CI);
    let exploratory = base.runs < min_runs || cand.runs < min_runs;
    let ci = if exploratory {
        None
    } else {
        bootstrap_median_diff(&ta, &tb, RESAMPLES, i.seed)
    };
    let mut reasons = i.incomparable.clone();
    let comparable = reasons.is_empty();
    reasons.extend(i.notes.iter().cloned());
    let rate = |s: &ArmStats| s.success_rate.unwrap_or(0.0);
    let per_run = |s: &ArmStats| s.regressions as f64 / s.runs.max(1) as f64;
    // With no observed success in either arm, "quality maintained" would only
    // mean both arms are equally unverified: not evidence of anything.
    let any_success = base.successes + cand.successes > 0;
    let quality = comparable
        && any_success
        && rate(&cand) + 1e-12 >= rate(&base) - i.margin
        && per_run(&cand) <= per_run(&base) + 1e-12;
    if comparable && !any_success {
        reasons.push(
            "no run passed acceptance in either arm (failed or unverified): quality cannot be judged"
                .into(),
        );
    } else if comparable && !quality {
        reasons.push(format!(
            "success rate {:.0}% vs baseline {:.0}% (margin {:.0} points), regressions per run {:.2} vs {:.2}",
            rate(&cand) * 100.0,
            rate(&base) * 100.0,
            i.margin * 100.0,
            per_run(&cand),
            per_run(&base)
        ));
    }
    let base_med = base.tokens_total.median.filter(|m| *m > 0.0);
    let savings = match (quality, base_med, cand.tokens_total.median) {
        (true, Some(a), Some(b)) => Some(1.0 - b / a),
        _ => None,
    };
    let verdict = if !comparable {
        Verdict::NotComparable
    } else if !any_success {
        Verdict::ObservedTrend
    } else if !quality {
        Verdict::QualityNotMaintained
    } else if exploratory {
        reasons.push(format!("fewer than {min_runs} runs per arm: exploratory"));
        Verdict::ObservedTrend
    } else {
        match ci {
            Some((lo, _)) if lo > 0.0 => Verdict::CandidateUsesMore,
            Some((_, hi)) if hi < 0.0 => {
                if i.runner != "live" {
                    reasons.push(
                        "replayed traces validate the pipeline; they cannot show that the strategy makes a model use fewer tokens"
                            .into(),
                    );
                    Verdict::ObservedTrend
                } else if !i.pre_registered {
                    reasons.push("the quality gate was not pre-registered".into());
                    Verdict::ObservedTrend
                } else {
                    Verdict::VerifiedImprovement
                }
            }
            Some(_) => Verdict::NoDifferenceDetected,
            None => {
                reasons.push("no token data to compare".into());
                Verdict::NoDifferenceDetected
            }
        }
    };
    Comparison {
        baseline: base,
        candidate: cand,
        runner: i.runner.to_owned(),
        median_tokens_delta: delta,
        delta_ci95: ci,
        bootstrap_resamples: if ci.is_some() { RESAMPLES } else { 0 },
        savings_ratio: savings,
        quality_maintained: quality,
        exploratory,
        verdict,
        reasons,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(arm: &str, status: Status, tokens: u64, regs: usize) -> RunResult {
        RunResult {
            seq: 0,
            arm_id: arm.into(),
            repeat: 0,
            status,
            tokens_known: tokens,
            requests: 1,
            unknown_requests: 0,
            tokens_to_acceptance: (status == Status::Succeeded).then_some(tokens),
            wall_ms: Some(1000),
            regressions: regs,
            final_lower: Some(1.0),
            final_upper: Some(1.0),
            cost_usd: None,
            cost_coverage: "none".into(),
            censored_by: None,
            note: String::new(),
            input_digest: None,
            started_ms: None,
        }
    }

    fn input<'a>(
        a: &'a [RunResult],
        b: &'a [RunResult],
        runner: &'a str,
        pre: bool,
    ) -> CompareInput<'a> {
        CompareInput {
            baseline_id: "A",
            candidate_id: "B",
            baseline: a.iter().collect(),
            candidate: b.iter().collect(),
            runner,
            margin: 0.0,
            pre_registered: pre,
            min_runs: 10,
            seed: 1,
            incomparable: vec![],
            notes: vec![],
        }
    }

    fn arms(n: usize, b_tokens: u64, b_fail: usize) -> (Vec<RunResult>, Vec<RunResult>) {
        let a = (0..n)
            .map(|i| run("A", Status::Succeeded, 10_000 + i as u64 * 100, 0))
            .collect();
        let b = (0..n)
            .map(|i| {
                let st = if i < b_fail {
                    Status::Failed
                } else {
                    Status::Succeeded
                };
                run("B", st, b_tokens + i as u64 * 100, 0)
            })
            .collect();
        (a, b)
    }

    #[test]
    fn replay_never_verifies() {
        let (a, b) = arms(12, 6_000, 0);
        let c = compare(input(&a, &b, "replay", true));
        assert_eq!(c.verdict, Verdict::ObservedTrend);
        assert!(c.delta_ci95.unwrap().1 < 0.0);
        assert!(c.savings_ratio.unwrap() > 0.3);
    }

    #[test]
    fn live_with_preregistration_can_verify() {
        let (a, b) = arms(12, 6_000, 0);
        assert_eq!(
            compare(input(&a, &b, "live", true)).verdict,
            Verdict::VerifiedImprovement
        );
        assert_eq!(
            compare(input(&a, &b, "live", false)).verdict,
            Verdict::ObservedTrend
        );
    }

    #[test]
    fn cheaper_but_worse_is_not_a_saving() {
        let (a, b) = arms(12, 3_000, 4);
        let c = compare(input(&a, &b, "live", true));
        assert_eq!(c.verdict, Verdict::QualityNotMaintained);
        assert_eq!(
            c.savings_ratio, None,
            "no savings figure when quality drops"
        );
        // Failures stay in the denominator.
        assert_eq!(c.candidate.runs, 12);
        assert!((c.candidate.success_rate.unwrap() - 8.0 / 12.0).abs() < 1e-9);
    }

    /// The T03 pilot (2026-11-30): one unverified run per arm and a manifest
    /// asking for only 1 run per arm was reported as a verified improvement.
    #[test]
    fn one_unverified_run_per_arm_never_verifies() {
        let a = [run("A", Status::Unverified, 380_500, 0)];
        let b = [run("B", Status::Unverified, 378_398, 0)];
        let mut inp = input(&a, &b, "live", true);
        inp.min_runs = 1;
        let c = compare(inp);
        assert_eq!(c.verdict, Verdict::ObservedTrend);
        assert!(c.delta_ci95.is_none());
        assert_eq!(c.savings_ratio, None);
        assert!(c.reasons.iter().any(|r| r.contains("no run passed")));
    }

    #[test]
    fn a_manifest_cannot_lower_the_runs_needed_for_a_ci() {
        let (a, b) = arms(3, 6_000, 0);
        let mut inp = input(&a, &b, "live", true);
        inp.min_runs = 1;
        let c = compare(inp);
        assert_eq!(c.verdict, Verdict::ObservedTrend);
        assert!(c.delta_ci95.is_none());
        assert!(c.reasons.iter().any(|r| r.contains("fewer than 5 runs")));
    }

    #[test]
    fn no_success_in_either_arm_never_verifies() {
        let a: Vec<_> = (0..12)
            .map(|i| run("A", Status::Failed, 10_000 + i * 100, 0))
            .collect();
        let b: Vec<_> = (0..12)
            .map(|i| run("B", Status::Failed, 6_000 + i * 100, 0))
            .collect();
        let c = compare(input(&a, &b, "live", true));
        assert_eq!(c.verdict, Verdict::ObservedTrend);
        assert_eq!(c.savings_ratio, None);
    }

    #[test]
    fn small_samples_are_exploratory() {
        let (a, b) = arms(4, 6_000, 0);
        let c = compare(input(&a, &b, "live", true));
        assert!(c.exploratory);
        assert_eq!(c.delta_ci95, None);
        assert_eq!(c.verdict, Verdict::ObservedTrend);
    }

    #[test]
    fn overlapping_arms_show_no_difference() {
        let (a, b) = arms(12, 10_000, 0);
        assert_eq!(
            compare(input(&a, &b, "live", true)).verdict,
            Verdict::NoDifferenceDetected
        );
    }

    #[test]
    fn cancelled_runs_count_in_success_rate_not_tokens() {
        let a = [
            run("A", Status::Succeeded, 100, 0),
            run("A", Status::Cancelled, 0, 0),
        ];
        let s = arm_stats("A", &a.iter().collect::<Vec<_>>());
        assert_eq!(s.success_rate, Some(0.5));
        assert_eq!(s.tokens_total.n, 1);
    }

    #[test]
    fn incomparable_inputs_get_no_verdict() {
        let (a, b) = arms(12, 6_000, 0);
        let mut i = input(&a, &b, "live", true);
        i.incomparable = vec!["different acceptance spec".into()];
        let c = compare(i);
        assert_eq!(c.verdict, Verdict::NotComparable);
        assert_eq!(c.savings_ratio, None);
    }
}
