//! Progress-aware analysis (AGENTS.md §6.4).
//!
//! * An [`AcceptanceSpec`] is frozen: its version is a hash of its canonical
//!   content, so any edit makes a new version and old curves are never joined.
//! * `progress = Σ weights of passed checks / Σ all weights`, reported as a
//!   lower bound (unknown = not passed) and an upper bound (unknown = passed).
//!   With no spec there is no percentage at all.
//! * Results come from three sources that are kept apart: `observed` (the
//!   agent's own runs matched from logs), `runner` (the user's trusted runner)
//!   and `manual` (the user's marks). Progress can go down: regressions are
//!   recorded, never smoothed away.
//! * R08 (progress stall) is a *candidate*: checks were observed repeatedly
//!   without any progress while tokens kept being spent. It abstains when no
//!   check was observed in the window. Correlation with tokens is not
//!   causation (§6.4); proving improvement belongs to experiments (§6.5).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Runner {
    /// Program and arguments, run without a shell.
    pub argv: Vec<String>,
    /// Working directory relative to the repository given at run time.
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default = "default_timeout")]
    pub timeout_s: u64,
}

fn default_timeout() -> u64 {
    600
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observe {
    /// The command line exactly as the agent runs it (whitespace is normalized).
    pub command: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    pub check_id: String,
    pub description: String,
    pub weight: f64,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub runner: Option<Runner>,
    #[serde(default)]
    pub expected_exit_code: Option<i64>,
    #[serde(default)]
    pub observe: Option<Observe>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcceptanceSpec {
    pub schema: String,
    pub task_id: String,
    #[serde(default)]
    pub baseline: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    pub checks: Vec<Check>,
}

impl AcceptanceSpec {
    /// Parses and validates a spec file (`token-autopsy-acceptance/1` JSON).
    pub fn parse(text: &str) -> Result<Self, String> {
        let s: AcceptanceSpec =
            serde_json::from_str(text).map_err(|e| format!("acceptance spec: {e}"))?;
        if s.schema != "token-autopsy-acceptance/1" {
            return Err("acceptance spec: schema must be \"token-autopsy-acceptance/1\"".into());
        }
        if s.task_id.trim().is_empty() || s.task_id.len() > 128 {
            return Err("acceptance spec: task_id must be 1–128 characters".into());
        }
        if s.checks.is_empty() {
            return Err("acceptance spec: at least one check is needed".into());
        }
        let mut ids = BTreeSet::new();
        for c in &s.checks {
            if !ids.insert(c.check_id.as_str()) {
                return Err(format!(
                    "acceptance spec: duplicate check_id {:?}",
                    c.check_id
                ));
            }
            if c.check_id.trim().is_empty() || c.check_id.len() > 128 {
                return Err("acceptance spec: check_id must be 1–128 characters".into());
            }
            if !(c.weight.is_finite() && c.weight > 0.0) {
                return Err(format!(
                    "acceptance spec: check {:?} needs a weight > 0",
                    c.check_id
                ));
            }
            if let Some(r) = &c.runner {
                if r.argv.is_empty() || r.argv[0].trim().is_empty() {
                    return Err(format!(
                        "acceptance spec: check {:?} runner.argv is empty",
                        c.check_id
                    ));
                }
                if r.timeout_s == 0 || r.timeout_s > 24 * 3600 {
                    return Err(format!(
                        "acceptance spec: check {:?} timeout_s must be 1..86400",
                        c.check_id
                    ));
                }
                if let Some(cwd) = &r.cwd
                    && (cwd.contains("..") || std::path::Path::new(cwd).is_absolute())
                {
                    return Err(format!(
                        "acceptance spec: check {:?} runner.cwd must stay inside the repository",
                        c.check_id
                    ));
                }
            }
            if c.runner.is_none() && c.observe.is_none() {
                // Manual-only checks are allowed; they can only be marked by hand.
            }
        }
        Ok(s)
    }

    /// Content version: changes whenever anything in the spec changes.
    pub fn version(&self) -> String {
        let canonical = serde_json::to_value(self)
            .map(|v| v.to_string())
            .unwrap_or_default();
        Sha256::digest(canonical.as_bytes())
            .iter()
            .take(6)
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    pub fn id(&self) -> String {
        format!("{}@{}", self.task_id, self.version())
    }

    pub fn total_weight(&self) -> f64 {
        self.checks.iter().map(|c| c.weight).sum()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provenance {
    Observed,
    Runner,
    Manual,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CheckResult {
    pub check_id: String,
    /// `None` = ran but the outcome is unknown (e.g. no exit status).
    pub passed: Option<bool>,
    pub at: Option<String>,
    pub at_ms: Option<i64>,
    pub provenance: Provenance,
    /// Event ID (observed), run ID (runner) or mark ID (manual).
    pub evidence: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Point {
    pub at: Option<String>,
    pub check_id: String,
    pub passed: Option<bool>,
    pub provenance: Provenance,
    pub lower: f64,
    pub upper: f64,
    /// This result turned a passing check into a failing one.
    pub regression: bool,
    pub evidence: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Series {
    pub spec_id: String,
    pub total_weight: f64,
    pub points: Vec<Point>,
    pub final_lower: f64,
    pub final_upper: f64,
    /// First time every required check passed at once (and all checks if none are required).
    pub accepted_at: Option<String>,
    pub regressions: usize,
    /// Checks whose result flipped pass→fail→pass (flaky candidates).
    pub flaky_suspects: Vec<String>,
}

/// Builds the progress curve from results of **one** provenance stream.
/// Results are processed in time order; untimed results go last.
pub fn series(spec: &AcceptanceSpec, results: &[CheckResult]) -> Series {
    let weights: BTreeMap<&str, f64> = spec
        .checks
        .iter()
        .map(|c| (c.check_id.as_str(), c.weight))
        .collect();
    let required: Vec<&str> = {
        let r: Vec<&str> = spec
            .checks
            .iter()
            .filter(|c| c.required)
            .map(|c| c.check_id.as_str())
            .collect();
        if r.is_empty() {
            spec.checks.iter().map(|c| c.check_id.as_str()).collect()
        } else {
            r
        }
    };
    let total = spec.total_weight();
    let mut rs: Vec<&CheckResult> = results
        .iter()
        .filter(|r| weights.contains_key(r.check_id.as_str()))
        .collect();
    rs.sort_by(|a, b| match (a.at_ms, b.at_ms) {
        (Some(x), Some(y)) => x.cmp(&y),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    });
    // Current state per check: None = never observed / unknown.
    let mut state: BTreeMap<&str, Option<bool>> = weights.keys().map(|k| (*k, None)).collect();
    let mut history: BTreeMap<&str, Vec<bool>> = BTreeMap::new();
    let mut points = Vec::new();
    let mut accepted_at = None;
    let mut regressions = 0;
    for r in rs {
        let prev = state.get(r.check_id.as_str()).copied().flatten();
        let regression = prev == Some(true) && r.passed == Some(false);
        if regression {
            regressions += 1;
        }
        state.insert(r.check_id.as_str(), r.passed);
        if let Some(p) = r.passed {
            history.entry(r.check_id.as_str()).or_default().push(p);
        }
        let (lower, upper) = bounds(&state, &weights, total);
        if accepted_at.is_none()
            && required
                .iter()
                .all(|c| state.get(c).copied().flatten() == Some(true))
        {
            accepted_at = r.at.clone();
        }
        points.push(Point {
            at: r.at.clone(),
            check_id: r.check_id.clone(),
            passed: r.passed,
            provenance: r.provenance,
            lower,
            upper,
            regression,
            evidence: r.evidence.clone(),
        });
    }
    let (final_lower, final_upper) = bounds(&state, &weights, total);
    let flaky_suspects = history
        .iter()
        .filter(|(_, h)| h.windows(3).any(|w| w[0] && !w[1] && w[2]))
        .map(|(k, _)| (*k).to_owned())
        .collect();
    Series {
        spec_id: spec.id(),
        total_weight: total,
        points,
        final_lower,
        final_upper,
        accepted_at,
        regressions,
        flaky_suspects,
    }
}

fn bounds(
    state: &BTreeMap<&str, Option<bool>>,
    weights: &BTreeMap<&str, f64>,
    total: f64,
) -> (f64, f64) {
    let mut passed = 0.0;
    let mut unknown = 0.0;
    for (k, s) in state {
        let w = weights[k];
        match s {
            Some(true) => passed += w,
            None => unknown += w,
            Some(false) => {}
        }
    }
    (passed / total, (passed + unknown) / total)
}

/// Token usage aligned with the curve: known tokens spent until acceptance
/// and per progress segment. Usage rows are (timestamp_ms, known total, is_known).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TokenView {
    pub tokens_to_acceptance: Option<u64>,
    pub requests_to_acceptance: Option<u64>,
    pub unknown_requests_before_acceptance: u64,
    pub tokens_total: u64,
    pub unknown_requests_total: u64,
}

pub fn token_view(series: &Series, usage: &[(i64, Option<u64>)]) -> TokenView {
    let accepted_ms = series
        .accepted_at
        .as_deref()
        .and_then(token_autopsy_air::parse_rfc3339_ms);
    let mut v = TokenView {
        tokens_to_acceptance: None,
        requests_to_acceptance: None,
        unknown_requests_before_acceptance: 0,
        tokens_total: 0,
        unknown_requests_total: 0,
    };
    let (mut before, mut before_n) = (0u64, 0u64);
    for &(t, tok) in usage {
        match tok {
            Some(x) => v.tokens_total += x,
            None => v.unknown_requests_total += 1,
        }
        if accepted_ms.is_some_and(|a| t <= a) {
            before_n += 1;
            match tok {
                Some(x) => before += x,
                None => v.unknown_requests_before_acceptance += 1,
            }
        }
    }
    if accepted_ms.is_some() {
        v.tokens_to_acceptance = Some(before);
        v.requests_to_acceptance = Some(before_n);
    }
    v
}

/// Time view of one progress stream (AGENTS.md §6.4: time-to-first-pass,
/// regression/recovery). Times are in ms from `start` (the session's first
/// event). Anything that depends on a missing timestamp is `None` (unknown),
/// never 0.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TimeView {
    /// First result where any check passed.
    pub time_to_first_pass_ms: Option<i64>,
    /// When the acceptance condition first held (see `Series::accepted_at`).
    pub time_to_acceptance_ms: Option<i64>,
    pub recoveries: Vec<Recovery>,
    /// Regressions with no later pass of the same check.
    pub unrecovered_regressions: usize,
    /// Median of the known recovery times.
    pub median_recovery_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Recovery {
    pub check_id: String,
    pub regressed_at: Option<String>,
    pub recovered_at: Option<String>,
    /// `None` when either side has no timestamp.
    pub recovery_ms: Option<i64>,
    pub evidence: (String, String),
}

pub fn time_view(series: &Series, start_ms: Option<i64>) -> TimeView {
    let ms = |at: &Option<String>| at.as_deref().and_then(token_autopsy_air::parse_rfc3339_ms);
    let since = |t: Option<i64>| match (t, start_ms) {
        (Some(t), Some(s)) => Some(t - s),
        _ => None,
    };
    let first_pass = series.points.iter().find(|p| p.passed == Some(true));
    let mut recoveries = Vec::new();
    let mut unrecovered = 0;
    for (i, p) in series.points.iter().enumerate() {
        if !p.regression {
            continue;
        }
        match series.points[i + 1..]
            .iter()
            .find(|q| q.check_id == p.check_id && q.passed == Some(true))
        {
            Some(q) => recoveries.push(Recovery {
                check_id: p.check_id.clone(),
                regressed_at: p.at.clone(),
                recovered_at: q.at.clone(),
                recovery_ms: match (ms(&p.at), ms(&q.at)) {
                    (Some(a), Some(b)) => Some(b - a),
                    _ => None,
                },
                evidence: (p.evidence.clone(), q.evidence.clone()),
            }),
            None => unrecovered += 1,
        }
    }
    let mut known: Vec<i64> = recoveries.iter().filter_map(|r| r.recovery_ms).collect();
    known.sort_unstable();
    let median_recovery_ms = match known.len() {
        0 => None,
        n if n % 2 == 1 => Some(known[n / 2]),
        n => Some((known[n / 2 - 1] + known[n / 2]) / 2),
    };
    TimeView {
        time_to_first_pass_ms: first_pass.and_then(|p| since(ms(&p.at))),
        time_to_acceptance_ms: since(ms(&series.accepted_at)),
        recoveries,
        unrecovered_regressions: unrecovered,
        median_recovery_ms,
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct StallConfig {
    pub min_tokens: u64,
    pub min_requests: usize,
    pub min_observations: usize,
}

impl Default for StallConfig {
    fn default() -> Self {
        StallConfig {
            min_tokens: 200_000,
            min_requests: 10,
            min_observations: 2,
        }
    }
}

/// R08 candidate: a stretch where the checks were observed at least
/// `min_observations` times, the progress bounds never moved, and at least
/// `min_tokens` known tokens over `min_requests` requests were spent.
#[derive(Debug, Clone, Serialize)]
pub struct Stall {
    pub rule_id: &'static str,
    pub from: Option<String>,
    pub to: Option<String>,
    pub lower: f64,
    pub upper: f64,
    pub observations: usize,
    pub tokens: u64,
    pub requests: usize,
    pub unknown_requests: usize,
    pub evidence: Vec<String>,
    pub confidence_level: &'static str,
    pub confidence_basis: &'static str,
    pub counterevidence: Vec<String>,
}

pub fn stalls(
    series: &Series,
    usage: &[(i64, Option<u64>)],
    edits_ms: &[i64],
    cfg: &StallConfig,
) -> Vec<Stall> {
    let mut out = Vec::new();
    let timed: Vec<(i64, &Point)> = series
        .points
        .iter()
        .filter_map(|p| {
            p.at.as_deref()
                .and_then(token_autopsy_air::parse_rfc3339_ms)
                .map(|t| (t, p))
        })
        .collect();
    let mut i = 0;
    while i < timed.len() {
        // Extend while the bounds stay the same.
        let (start_t, start) = timed[i];
        let mut j = i;
        while j + 1 < timed.len()
            && timed[j + 1].1.lower == start.lower
            && timed[j + 1].1.upper == start.upper
        {
            j += 1;
        }
        let end_t = timed[j].0;
        let obs = j - i + 1;
        if obs >= cfg.min_observations && start.lower < 1.0 {
            let in_window: Vec<&(i64, Option<u64>)> = usage
                .iter()
                .filter(|(t, _)| *t >= start_t && *t <= end_t)
                .collect();
            let tokens: u64 = in_window.iter().filter_map(|(_, x)| *x).sum();
            let unknown = in_window.iter().filter(|(_, x)| x.is_none()).count();
            if tokens >= cfg.min_tokens && in_window.len() >= cfg.min_requests {
                let edits = edits_ms
                    .iter()
                    .filter(|e| **e >= start_t && **e <= end_t)
                    .count();
                let mut counter = vec![
                    "no progress was observed, which does not prove the work had no value"
                        .to_owned(),
                ];
                let conf = if edits == 0 {
                    counter.push(
                        "no edits in this stretch: it may be exploration or investigation".into(),
                    );
                    "low"
                } else {
                    "medium"
                };
                out.push(Stall {
                    rule_id: "R08",
                    from: start.at.clone(),
                    to: timed[j].1.at.clone(),
                    lower: start.lower,
                    upper: start.upper,
                    observations: obs,
                    tokens,
                    requests: in_window.len(),
                    unknown_requests: unknown,
                    evidence: timed[i..=j].iter().map(|(_, p)| p.evidence.clone()).collect(),
                    confidence_level: conf,
                    confidence_basis: "acceptance checks were run repeatedly with unchanged results while tokens were spent",
                    counterevidence: counter,
                });
            }
        }
        i = j + 1;
    }
    out
}

/// (event_type, payload, timestamp, event_id, tool_call_id), in log order.
pub type ObservedEvent = (String, Value, Option<String>, String, Option<String>);

/// Matches observed exec results to checks by the command fingerprint.
/// `events` are (event_type, payload, timestamp, event_id, tool_call_id) in order;
/// `command_fps` maps check_id → expected `command_fp`.
pub fn observed_results(
    spec: &AcceptanceSpec,
    command_fps: &BTreeMap<String, String>,
    events: &[ObservedEvent],
) -> Vec<CheckResult> {
    let by_fp: BTreeMap<&str, &Check> = spec
        .checks
        .iter()
        .filter_map(|c| command_fps.get(&c.check_id).map(|fp| (fp.as_str(), c)))
        .collect();
    let mut pending: BTreeMap<String, &Check> = BTreeMap::new();
    let mut out = Vec::new();
    for (kind, payload, at, eid, call_id) in events {
        match kind.as_str() {
            "TOOL_CALL" => {
                if let (Some(fp), Some(cid)) =
                    (payload.get("command_fp").and_then(Value::as_str), call_id)
                    && let Some(c) = by_fp.get(fp)
                {
                    pending.insert(cid.clone(), c);
                }
            }
            "TOOL_RESULT" => {
                if let Some(c) = call_id.as_ref().and_then(|cid| pending.remove(cid)) {
                    let exit = payload.get("exit_code").and_then(Value::as_i64);
                    let is_error = payload.get("is_error").and_then(Value::as_bool);
                    let passed = match (c.expected_exit_code, exit) {
                        (Some(want), Some(got)) => Some(want == got),
                        (Some(_), None) => None,
                        (None, _) => is_error.map(|e| !e),
                    };
                    out.push(CheckResult {
                        check_id: c.check_id.clone(),
                        passed,
                        at: at.clone(),
                        at_ms: at.as_deref().and_then(token_autopsy_air::parse_rfc3339_ms),
                        provenance: Provenance::Observed,
                        evidence: eid.clone(),
                    });
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(checks: &str) -> AcceptanceSpec {
        AcceptanceSpec::parse(&format!(
            r#"{{"schema":"token-autopsy-acceptance/1","task_id":"t1","checks":{checks}}}"#
        ))
        .unwrap()
    }

    fn res(id: &str, passed: Option<bool>, minute: u32) -> CheckResult {
        let at = format!("2026-11-01T10:{minute:02}:00Z");
        CheckResult {
            check_id: id.into(),
            passed,
            at_ms: token_autopsy_air::parse_rfc3339_ms(&at),
            at: Some(at),
            provenance: Provenance::Observed,
            evidence: format!("e{minute}"),
        }
    }

    const TWO: &str = r#"[{"check_id":"build","description":"builds","weight":1,"required":true},
                          {"check_id":"tests","description":"tests pass","weight":3,"required":true}]"#;

    #[test]
    fn validation_rejects_bad_specs() {
        let bad = [
            r#"{"schema":"x","task_id":"t","checks":[{"check_id":"a","description":"","weight":1}]}"#,
            r#"{"schema":"token-autopsy-acceptance/1","task_id":"","checks":[{"check_id":"a","description":"","weight":1}]}"#,
            r#"{"schema":"token-autopsy-acceptance/1","task_id":"t","checks":[]}"#,
            r#"{"schema":"token-autopsy-acceptance/1","task_id":"t","checks":[{"check_id":"a","description":"","weight":0}]}"#,
            r#"{"schema":"token-autopsy-acceptance/1","task_id":"t","checks":[{"check_id":"a","description":"","weight":1},{"check_id":"a","description":"","weight":1}]}"#,
            r#"{"schema":"token-autopsy-acceptance/1","task_id":"t","checks":[{"check_id":"a","description":"","weight":1,"runner":{"argv":[]}}]}"#,
            r#"{"schema":"token-autopsy-acceptance/1","task_id":"t","checks":[{"check_id":"a","description":"","weight":1,"runner":{"argv":["x"],"cwd":"../up"}}]}"#,
            r#"{"schema":"token-autopsy-acceptance/1","task_id":"t","checks":[{"check_id":"a","description":"","weight":1,"surprise":true}]}"#,
        ];
        for b in bad {
            assert!(AcceptanceSpec::parse(b).is_err(), "{b}");
        }
    }

    #[test]
    fn version_changes_with_any_edit() {
        let a = spec(TWO);
        let b = spec(&TWO.replace("\"weight\":3", "\"weight\":2"));
        assert_ne!(a.version(), b.version());
        assert_eq!(a.version(), spec(TWO).version());
        assert!(a.id().starts_with("t1@"));
    }

    #[test]
    fn bounds_regression_and_acceptance() {
        let s = spec(TWO);
        let rs = vec![
            res("build", Some(false), 1),
            res("build", Some(true), 2),  // 1/4 .. 4/4
            res("tests", Some(false), 3), // 1/4 .. 1/4
            res("tests", Some(true), 4),  // 4/4 accepted
            res("tests", Some(false), 5), // regression → 1/4
        ];
        let x = series(&s, &rs);
        let b: Vec<(f64, f64)> = x.points.iter().map(|p| (p.lower, p.upper)).collect();
        assert_eq!(
            b,
            vec![
                (0.0, 0.75),
                (0.25, 1.0),
                (0.25, 0.25),
                (1.0, 1.0),
                (0.25, 0.25)
            ]
        );
        assert_eq!(x.accepted_at.as_deref(), Some("2026-11-01T10:04:00Z"));
        assert_eq!(x.regressions, 1);
        assert!(x.points[4].regression);
        assert_eq!((x.final_lower, x.final_upper), (0.25, 0.25));
    }

    #[test]
    fn unknown_outcomes_widen_the_bounds_and_flaky_is_flagged() {
        let s = spec(TWO);
        let x = series(&s, &[res("tests", Some(true), 1), res("tests", None, 2)]);
        assert_eq!((x.points[1].lower, x.points[1].upper), (0.0, 1.0));
        let f = series(
            &s,
            &[
                res("tests", Some(true), 1),
                res("tests", Some(false), 2),
                res("tests", Some(true), 3),
            ],
        );
        assert_eq!(f.flaky_suspects, vec!["tests".to_owned()]);
    }

    #[test]
    fn tokens_to_acceptance_counts_only_until_acceptance() {
        let s = spec(TWO);
        let x = series(
            &s,
            &[res("build", Some(true), 1), res("tests", Some(true), 3)],
        );
        let t = |m: u32| {
            token_autopsy_air::parse_rfc3339_ms(&format!("2026-11-01T10:{m:02}:00Z")).unwrap()
        };
        let usage = vec![
            (t(0), Some(100)),
            (t(2), None),
            (t(3), Some(50)),
            (t(9), Some(1000)),
        ];
        let v = token_view(&x, &usage);
        assert_eq!(v.tokens_to_acceptance, Some(150));
        assert_eq!(v.requests_to_acceptance, Some(3));
        assert_eq!(v.unknown_requests_before_acceptance, 1);
        assert_eq!(v.tokens_total, 1150);
        // Never accepted → no tokens-to-acceptance (failure is not zero cost).
        let y = series(&s, &[res("build", Some(true), 1)]);
        assert_eq!(token_view(&y, &usage).tokens_to_acceptance, None);
    }

    #[test]
    fn time_to_first_pass_acceptance_and_recovery() {
        let s = spec(TWO);
        let start = token_autopsy_air::parse_rfc3339_ms("2026-11-01T10:00:00Z");
        let x = series(
            &s,
            &[
                res("build", Some(false), 1),
                res("build", Some(true), 2),  // first pass at +2 min
                res("tests", Some(true), 4),  // accepted at +4 min
                res("tests", Some(false), 5), // regression
                res("tests", Some(true), 8),  // recovered after 3 min
                res("build", Some(true), 9),
                res("build", Some(false), 10), // regression, never recovered
            ],
        );
        let v = time_view(&x, start);
        assert_eq!(v.time_to_first_pass_ms, Some(2 * 60_000));
        assert_eq!(v.time_to_acceptance_ms, Some(4 * 60_000));
        assert_eq!(v.recoveries.len(), 1);
        assert_eq!(v.recoveries[0].recovery_ms, Some(3 * 60_000));
        assert_eq!(v.unrecovered_regressions, 1);
        assert_eq!(v.median_recovery_ms, Some(3 * 60_000));
        // No session start known: durations are unknown, not 0.
        let u = time_view(&x, None);
        assert_eq!(
            (u.time_to_first_pass_ms, u.time_to_acceptance_ms),
            (None, None)
        );
        assert_eq!(
            u.median_recovery_ms,
            Some(3 * 60_000),
            "recovery needs no start"
        );
    }

    #[test]
    fn stall_needs_observations_and_spend() {
        let s = spec(TWO);
        let x = series(
            &s,
            &[
                res("build", Some(true), 1),
                res("tests", Some(false), 2),
                res("tests", Some(false), 30),
                res("tests", Some(false), 50),
            ],
        );
        let t = |m: u32| {
            token_autopsy_air::parse_rfc3339_ms(&format!("2026-11-01T10:{m:02}:00Z")).unwrap()
        };
        let usage: Vec<(i64, Option<u64>)> = (2..52).map(|m| (t(m), Some(30_000))).collect();
        let cfg = StallConfig::default();
        let st = stalls(&x, &usage, &[t(10), t(40)], &cfg);
        assert_eq!(st.len(), 1);
        assert_eq!(st[0].observations, 3);
        assert_eq!(st[0].confidence_level, "medium");
        assert!(st[0].tokens >= 200_000);
        // Without edits in the stretch: only low confidence.
        assert_eq!(stalls(&x, &usage, &[], &cfg)[0].confidence_level, "low");
        // Too little spend → no finding.
        let small: Vec<(i64, Option<u64>)> = (2..52).map(|m| (t(m), Some(10))).collect();
        assert!(stalls(&x, &small, &[], &cfg).is_empty());
        // A single observation → abstain.
        let one = series(&s, &[res("tests", Some(false), 2)]);
        assert!(stalls(&one, &usage, &[], &cfg).is_empty());
    }

    #[test]
    fn observed_results_match_by_command_and_exit_code() {
        let s = spec(
            r#"[{"check_id":"tests","description":"","weight":1,"expected_exit_code":0,"observe":{"command":"cargo test"}}]"#,
        );
        let fps = BTreeMap::from([("tests".to_owned(), "fpA".to_owned())]);
        let ev = |k: &str, p: Value, m: u32, id: &str, cid: &str| {
            (
                k.to_owned(),
                p,
                Some(format!("2026-11-01T10:{m:02}:00Z")),
                id.to_owned(),
                Some(cid.to_owned()),
            )
        };
        let events = vec![
            ev(
                "TOOL_CALL",
                serde_json::json!({"command_fp":"fpA"}),
                1,
                "c1",
                "x1",
            ),
            ev(
                "TOOL_RESULT",
                serde_json::json!({"exit_code":101,"is_error":true}),
                2,
                "r1",
                "x1",
            ),
            ev(
                "TOOL_CALL",
                serde_json::json!({"command_fp":"other"}),
                3,
                "c2",
                "x2",
            ),
            ev(
                "TOOL_RESULT",
                serde_json::json!({"exit_code":0}),
                4,
                "r2",
                "x2",
            ),
            ev(
                "TOOL_CALL",
                serde_json::json!({"command_fp":"fpA"}),
                5,
                "c3",
                "x3",
            ),
            ev(
                "TOOL_RESULT",
                serde_json::json!({"is_error":false}),
                6,
                "r3",
                "x3",
            ),
            ev(
                "TOOL_CALL",
                serde_json::json!({"command_fp":"fpA"}),
                7,
                "c4",
                "x4",
            ),
            ev(
                "TOOL_RESULT",
                serde_json::json!({"exit_code":0}),
                8,
                "r4",
                "x4",
            ),
        ];
        let r = observed_results(&s, &fps, &events);
        let got: Vec<(Option<bool>, &str)> =
            r.iter().map(|x| (x.passed, x.evidence.as_str())).collect();
        // r3 has no exit code while one is expected → unknown, not guessed.
        assert_eq!(
            got,
            vec![(Some(false), "r1"), (None, "r3"), (Some(true), "r4")]
        );
    }
}
