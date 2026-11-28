//! Replay runner: each run ingests one recorded trace into a fresh, empty
//! in-memory store (no history mixed in) and measures it with the same
//! pipeline as everything else. Limits are applied at the observable
//! request boundary, exactly as a live runner would have to.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use token_autopsy_adapters::fingerprint::norm_ws;
use token_autopsy_air::{Provider, Usage, parse_rfc3339_ms};
use token_autopsy_analysis::pricing::{self, PriceTable};
use token_autopsy_analysis::progress::{self as pg, AcceptanceSpec, CheckResult};
use token_autopsy_store::{Filter, Store};

use crate::{Loaded, Slot, resolve_inside, schedule};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Every required check passed at the end of the run.
    Succeeded,
    /// A required check's last result was a failure.
    Failed,
    /// No failure, but some required check was never verified.
    Unverified,
    /// Stopped by a limit before acceptance.
    Censored,
    /// Not run (cancelled, or the batch budget was used up).
    Cancelled,
    /// The trace could not be read.
    Error,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Succeeded => "succeeded",
            Status::Failed => "failed",
            Status::Unverified => "unverified",
            Status::Censored => "censored",
            Status::Cancelled => "cancelled",
            Status::Error => "error",
        }
    }
}

/// Sanitized result of one run: counts and statuses only, no content.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunResult {
    pub seq: u32,
    pub arm_id: String,
    pub repeat: u32,
    pub status: Status,
    /// Known tokens counted up to the stop point.
    pub tokens_known: u64,
    pub requests: u64,
    pub unknown_requests: u64,
    pub tokens_to_acceptance: Option<u64>,
    pub wall_ms: Option<i64>,
    pub regressions: usize,
    pub final_lower: Option<f64>,
    pub final_upper: Option<f64>,
    /// API-equivalent cost estimate (USD); None unless every request was priced.
    pub cost_usd: Option<String>,
    pub cost_coverage: String,
    pub censored_by: Option<String>,
    pub note: String,
    pub input_digest: Option<String>,
    /// First observed event time (Unix ms), used to check the run order.
    #[serde(default)]
    pub started_ms: Option<i64>,
}

impl RunResult {
    /// A planned run that never ran.
    pub fn cancelled(slot: &Slot, note: &str) -> Self {
        Self::empty(slot, Status::Cancelled, note.to_owned())
    }

    fn empty(slot: &Slot, status: Status, note: String) -> Self {
        RunResult {
            seq: slot.seq,
            arm_id: slot.arm_id.clone(),
            repeat: slot.repeat,
            status,
            tokens_known: 0,
            requests: 0,
            unknown_requests: 0,
            tokens_to_acceptance: None,
            wall_ms: None,
            regressions: 0,
            final_lower: None,
            final_upper: None,
            cost_usd: None,
            cost_coverage: "none".into(),
            censored_by: None,
            note,
            input_digest: None,
            started_ms: None,
        }
    }
}

/// Final acceptance status from the last result of each check.
pub fn final_status(spec: &AcceptanceSpec, results: &[CheckResult]) -> Status {
    let mut last: BTreeMap<&str, Option<bool>> = BTreeMap::new();
    for r in results {
        last.insert(r.check_id.as_str(), r.passed);
    }
    let required: Vec<&str> = if spec.checks.iter().any(|c| c.required) {
        spec.checks
            .iter()
            .filter(|c| c.required)
            .map(|c| c.check_id.as_str())
            .collect()
    } else {
        spec.checks.iter().map(|c| c.check_id.as_str()).collect()
    };
    if required
        .iter()
        .all(|c| last.get(c).copied().flatten() == Some(true))
    {
        Status::Succeeded
    } else if required
        .iter()
        .any(|c| last.get(c).copied().flatten() == Some(false))
    {
        Status::Failed
    } else {
        Status::Unverified
    }
}

/// Measures one recorded trace.
pub fn measure_trace(
    loaded: &Loaded,
    slot: &Slot,
    provider: Provider,
    rel: &str,
    prices: &PriceTable,
) -> RunResult {
    let fail = |note: String| RunResult::empty(slot, Status::Error, note);
    let path = match resolve_inside(&loaded.dir, rel) {
        Ok(p) => p,
        Err(e) => return fail(e),
    };
    let mut store = match Store::open_in_memory() {
        Ok(s) => s,
        Err(e) => return fail(format!("store: {e}")),
    };
    if let Err(e) = store.ingest_file(provider, &path) {
        return fail(format!("could not read trace: {e}"));
    }
    let mut r = measure(&store, &Filter::default(), loaded, slot, prices);
    r.input_digest = loaded.digests.get(rel).cloned();
    r
}

/// Measures the events and usage selected by `filter` in `store` (a fresh
/// replay store, or one session of the user's scanned database).
pub fn measure(
    store: &Store,
    filter: &Filter,
    loaded: &Loaded,
    slot: &Slot,
    prices: &PriceTable,
) -> RunResult {
    let fail = |note: String| RunResult::empty(slot, Status::Error, note);
    let all = filter;
    let (events, usages) = match (store.events(all), store.usage_rows(all)) {
        (Ok(e), Ok(u)) => (e, u),
        (Err(e), _) | (_, Err(e)) => return fail(format!("store: {e}")),
    };
    let spec = &loaded.spec;
    let limits = &loaded.manifest.limits;

    // Time-ordered usage; untimed rows cannot be placed against a limit.
    let mut timed: Vec<(i64, &Usage)> = Vec::new();
    let mut untimed: Vec<&Usage> = Vec::new();
    for u in &usages {
        match u.timestamp_utc.as_deref().and_then(parse_rfc3339_ms) {
            Some(t) => timed.push((t, u)),
            None => untimed.push(u),
        }
    }
    timed.sort_by_key(|(t, _)| *t);
    let event_times: Vec<i64> = events
        .iter()
        .filter_map(|e| e.timestamp_utc.as_deref().and_then(parse_rfc3339_ms))
        .collect();
    let start = event_times.iter().min().copied();
    let end = event_times.iter().max().copied();

    // Stop point: the first observable boundary where a limit is reached.
    let mut cut: Option<i64> = None;
    let mut censored_by: Option<String> = None;
    if let Some(max) = limits.max_tokens_per_run {
        let mut sum = 0u64;
        for (t, u) in &timed {
            sum += u.total().unwrap_or(0);
            if sum >= max {
                cut = Some(*t);
                censored_by = Some(format!(
                    "max_tokens_per_run {max} reached at a request boundary (the last request may exceed it)"
                ));
                break;
            }
        }
    }
    if let (Some(max_s), Some(s), Some(e)) = (limits.max_wall_s_per_run, start, end) {
        let limit_at = s + (max_s as i64) * 1000;
        if e > limit_at && cut.is_none_or(|c| limit_at < c) {
            cut = Some(limit_at);
            censored_by = Some(format!("max_wall_s_per_run {max_s} reached"));
        }
    }
    let within = |t: Option<i64>| match (cut, t) {
        (None, _) => true,
        (Some(c), Some(t)) => t <= c,
        (Some(_), None) => false,
    };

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
    let results: Vec<CheckResult> = pg::observed_results(spec, &fps, &evs)
        .into_iter()
        .filter(|r| within(r.at_ms))
        .collect();
    let series = pg::series(spec, &results);

    let kept: Vec<Usage> = timed
        .iter()
        .filter(|(t, _)| within(Some(*t)))
        .map(|(_, u)| (*u).clone())
        .chain(
            untimed
                .iter()
                .filter(|_| cut.is_none())
                .map(|u| (*u).clone()),
        )
        .collect();
    let usage_pts: Vec<(i64, Option<u64>)> = timed
        .iter()
        .filter(|(t, _)| within(Some(*t)))
        .map(|(t, u)| (*t, u.total()))
        .collect();
    let tv = pg::token_view(&series, &usage_pts);
    let cost = pricing::summarize(prices, &kept);

    let mut status = final_status(spec, &results);
    if censored_by.is_some() && status != Status::Succeeded {
        status = Status::Censored;
    }
    let observed = !series.points.is_empty();
    let mut notes = Vec::new();
    if !untimed.is_empty() {
        notes.push(format!(
            "{} requests had no timestamp{}",
            untimed.len(),
            if cut.is_some() {
                " and were left out after the stop point"
            } else {
                ""
            }
        ));
    }
    if !observed {
        notes.push("no acceptance check was observed in this trace".into());
    }
    let stop = cut.or(end);
    RunResult {
        seq: slot.seq,
        arm_id: slot.arm_id.clone(),
        repeat: slot.repeat,
        status,
        tokens_known: kept.iter().filter_map(Usage::total).sum(),
        requests: kept.len() as u64,
        unknown_requests: kept.iter().filter(|u| u.total().is_none()).count() as u64,
        tokens_to_acceptance: tv
            .tokens_to_acceptance
            .filter(|_| status == Status::Succeeded),
        wall_ms: match (start, stop) {
            (Some(s), Some(e)) => Some(e - s),
            _ => None,
        },
        regressions: series.regressions,
        final_lower: observed.then_some(series.final_lower),
        final_upper: observed.then_some(series.final_upper),
        cost_usd: (cost.coverage == "complete").then(|| cost.usd.clone()),
        cost_coverage: cost.coverage.to_owned(),
        censored_by,
        note: notes.join("; "),
        input_digest: None,
        started_ms: start,
    }
}

/// Runs the whole batch in schedule order. `on_run` is called after every
/// run (so callers can persist progress); `cancel` is checked between runs.
pub fn run_replay(
    loaded: &Loaded,
    prices: &PriceTable,
    cancel: &AtomicBool,
    mut on_run: impl FnMut(&RunResult),
) -> Result<Vec<RunResult>, String> {
    let replay = loaded
        .manifest
        .replay
        .as_ref()
        .ok_or("this manifest has no `replay` section")?;
    let provider = Provider::parse(&replay.provider);
    let mut out = Vec::new();
    let mut batch_tokens = 0u64;
    for slot in schedule(&loaded.manifest) {
        let budget_hit = loaded
            .manifest
            .limits
            .max_total_tokens
            .is_some_and(|m| batch_tokens >= m);
        let r = if cancel.load(Ordering::Relaxed) {
            RunResult::empty(
                &slot,
                Status::Cancelled,
                "cancelled before it started".into(),
            )
        } else if budget_hit {
            RunResult::empty(
                &slot,
                Status::Cancelled,
                "batch token budget (max_total_tokens) used up".into(),
            )
        } else {
            let rel = &replay.traces[&slot.arm_id][slot.repeat as usize];
            measure_trace(loaded, &slot, provider, rel, prices)
        };
        batch_tokens += r.tokens_known;
        on_run(&r);
        out.push(r);
    }
    Ok(out)
}

/// Sanitized JSON of a run, as stored.
pub fn to_json(r: &RunResult) -> Value {
    serde_json::to_value(r).unwrap_or(Value::Null)
}
