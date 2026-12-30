//! Query logic shared by the CLI and the HTTP API, so both always return
//! the same numbers (AGENTS.md §10: "同一資料 CLI/UI 數字一致").

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use serde::Serialize;
use serde_json::{Value, json};
use token_autopsy_air::{Provider, UsageTotals};
use token_autopsy_analysis::diagnose::{self, Config as DiagConfig, DiagEvent, Finding};
use token_autopsy_analysis::pricing::PriceTable;
use token_autopsy_analysis::timeline::{self, TimedEvent, Timeline};
use token_autopsy_store::{EventRow, Filter, Store};

pub type R<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub fn session_events(
    store: &Store,
    f: &Filter,
) -> R<BTreeMap<(Provider, String), Vec<DiagEvent>>> {
    let mut groups: BTreeMap<(Provider, String), Vec<DiagEvent>> = BTreeMap::new();
    for e in store.events(f)? {
        groups
            .entry((e.provider, e.session_id.clone()))
            .or_default()
            .push(DiagEvent {
                event_id: e.event_id,
                event_type: e.event_type,
                timestamp_utc: e.timestamp_utc,
                tool_call_id: e.tool_call_id,
                request_id: e.request_id,
                payload: e.payload,
            });
    }
    Ok(groups)
}

/// All findings for the filter, plus result sizes for the impact union.
pub fn run_diagnosis(store: &Store, f: &Filter) -> R<(Vec<Finding>, HashMap<String, u64>)> {
    let groups = session_events(store, f)?;
    let mut bytes = HashMap::new();
    for evs in groups.values() {
        for e in evs {
            if let Some(b) = e.payload.get("result_bytes").and_then(Value::as_u64) {
                bytes.insert(e.event_id.clone(), b);
            }
        }
    }
    let cfg = DiagConfig::default();
    let mut all = Vec::new();
    for ((p, sid), evs) in groups {
        let usages = store.usage_rows(&Filter {
            provider: Some(p),
            session_id: Some(sid.clone()),
            ..Default::default()
        })?;
        all.extend(diagnose::diagnose_session(&sid, &evs, &usages, &cfg));
    }
    Ok((all, bytes))
}

pub fn session_timelines(
    store: &Store,
    f: &Filter,
    idle_ms: i64,
) -> R<Vec<(String, String, Timeline)>> {
    let mut groups: BTreeMap<(String, String), Vec<TimedEvent>> = BTreeMap::new();
    for e in store.events(f)? {
        groups
            .entry((e.provider.as_str().to_owned(), e.session_id.clone()))
            .or_default()
            .push(TimedEvent {
                event_type: e.event_type,
                timestamp_utc: e.timestamp_utc,
                tool_call_id: e.tool_call_id,
                tool_name: e.tool_name,
                is_error: e.is_error,
            });
    }
    Ok(groups
        .into_iter()
        .map(|((p, s), evs)| (p, s, timeline::build(&evs, idle_ms, 5)))
        .collect())
}

#[derive(Debug, Clone, Serialize)]
pub struct DayUsage {
    pub day: String,
    pub usage: UsageTotals,
}

/// Usage per UTC day (rows without a timestamp go under "unknown").
pub fn daily_usage(store: &Store, f: &Filter) -> R<Vec<DayUsage>> {
    let mut days: BTreeMap<String, UsageTotals> = BTreeMap::new();
    for u in store.usage_rows(f)? {
        let day = u
            .timestamp_utc
            .as_deref()
            .map_or("unknown".to_owned(), |t| t.chars().take(10).collect());
        days.entry(day).or_default().add(&u);
    }
    Ok(days
        .into_iter()
        .map(|(day, usage)| DayUsage { day, usage })
        .collect())
}

pub fn price_table(extra: Option<&Path>) -> R<PriceTable> {
    let mut t = PriceTable::builtin();
    if let Some(p) = extra {
        if std::fs::metadata(p)?.len() > 1024 * 1024 {
            return Err("price file larger than 1 MiB".into());
        }
        t.merge(PriceTable::from_json(&std::fs::read_to_string(p)?)?);
    }
    Ok(t)
}

pub fn one_line(s: &str, max: usize) -> String {
    let flat: String = s.replace("\r\n", "\n").replace('\n', " ⏎ ");
    if flat.chars().count() > max {
        flat.chars().take(max).collect::<String>() + " …"
    } else {
        flat
    }
}

/// Human view of the log record behind one event (display only, never stored).
pub fn render_record(line: &str, event_id: &str) -> String {
    use token_autopsy_adapters::fingerprint::result_text;
    let Ok(rec) = serde_json::from_str::<Value>(line) else {
        return "(record could not be parsed)".into();
    };
    let idx: Option<usize> = event_id.rsplit(':').next().and_then(|s| s.parse().ok());
    if let Some(blocks) = rec.pointer("/message/content").and_then(Value::as_array)
        && let Some(b) = idx.and_then(|i| blocks.get(i))
    {
        return match b.get("type").and_then(Value::as_str) {
            Some("tool_use") => format!(
                "call {} {}",
                b.get("name").and_then(Value::as_str).unwrap_or("?"),
                one_line(
                    &b.get("input").map(|v| v.to_string()).unwrap_or_default(),
                    400
                )
            ),
            Some("tool_result") => {
                let (text, _) = result_text(b.get("content").unwrap_or(&Value::Null));
                let err = b.get("is_error").and_then(Value::as_bool) == Some(true);
                format!(
                    "result{} {}",
                    if err { " (error)" } else { "" },
                    one_line(&text, 400)
                )
            }
            other => format!("{} block", other.unwrap_or("?")),
        };
    }
    if let Some(p) = rec.get("payload") {
        let t = p.get("type").and_then(Value::as_str).unwrap_or("?");
        let body = match t {
            "function_call" => p
                .get("arguments")
                .map(|v| v.as_str().map_or(v.to_string(), str::to_owned)),
            "custom_tool_call" => p
                .get("input")
                .map(|v| v.as_str().map_or(v.to_string(), str::to_owned)),
            "function_call_output" | "custom_tool_call_output" => {
                p.get("output").map(|v| result_text(v).0)
            }
            _ => None,
        };
        let name = p.get("name").and_then(Value::as_str).unwrap_or("");
        return format!("{t} {name} {}", one_line(&body.unwrap_or_default(), 400));
    }
    "(no displayable content)".into()
}

pub const EXPLAIN_MAX_ROWS: usize = 60;

#[derive(Debug, Clone, Serialize)]
pub struct Explained {
    pub finding: Finding,
    pub source_file: Option<String>,
    pub events: Vec<Value>,
    pub omitted_middle_events: usize,
}

/// The original log lines behind a finding, with the events in between.
/// Content is read live from the user's files and never stored.
pub fn explain(store: &Store, f: &Filter, id: &str) -> R<Explained> {
    let (findings, _) = run_diagnosis(store, f)?;
    let x = findings
        .into_iter()
        .find(|x| x.finding_id == id)
        .ok_or_else(|| format!("no finding with id {id} in this selection"))?;
    let events = store.events(&Filter {
        session_id: Some(x.session_id.clone()),
        ..f.clone()
    })?;
    let redundant: HashSet<&str> = x.redundant_event_ids.iter().map(String::as_str).collect();
    let evidence: HashSet<&str> = x.event_ids.iter().map(String::as_str).collect();
    let positions: Vec<usize> = events
        .iter()
        .enumerate()
        .filter(|(_, e)| evidence.contains(e.event_id.as_str()))
        .map(|(i, _)| i)
        .collect();
    let window: Vec<&EventRow> = match (positions.first(), positions.last()) {
        (Some(&a), Some(&b)) => events[a..=b]
            .iter()
            .filter(|e| {
                matches!(
                    e.event_type.as_str(),
                    "TOOL_CALL" | "TOOL_RESULT" | "USER_REQUEST" | "COMPACTION"
                )
            })
            .collect(),
        _ => vec![],
    };
    let shown: Vec<&EventRow> = if window.len() > EXPLAIN_MAX_ROWS {
        window[..EXPLAIN_MAX_ROWS / 2]
            .iter()
            .chain(window[window.len() - EXPLAIN_MAX_ROWS / 2..].iter())
            .copied()
            .collect()
    } else {
        window.clone()
    };
    let omitted = window.len().saturating_sub(shown.len());
    let mut rows = Vec::new();
    let mut source = None;
    for e in &shown {
        let eid = e.event_id.as_str();
        let text = match e.event_type.as_str() {
            "USER_REQUEST" => "(user message — content not shown)".to_owned(),
            "COMPACTION" => "(context compacted)".to_owned(),
            _ => match store.read_event_record(eid)? {
                Some((path, line)) => {
                    source.get_or_insert(path);
                    render_record(&line, eid)
                }
                None => "(log record not available: file moved, changed or deleted)".into(),
            },
        };
        let role = if redundant.contains(eid) {
            "counted"
        } else if evidence.contains(eid) {
            "first"
        } else {
            "context"
        };
        rows.push(json!({ "event_id": eid, "time": e.timestamp_utc, "type": e.event_type, "role": role, "shown": text }));
    }
    Ok(Explained {
        finding: x,
        source_file: source,
        events: rows,
        omitted_middle_events: omitted,
    })
}

/// Loads a stored acceptance spec.
pub fn load_spec(
    store: &Store,
    spec_id: &str,
) -> R<token_autopsy_analysis::progress::AcceptanceSpec> {
    let body = store
        .spec_body(spec_id)?
        .ok_or_else(|| format!("no acceptance spec {spec_id} (the ID is printed by `progress add-spec`; see `progress specs`)"))?;
    Ok(token_autopsy_analysis::progress::AcceptanceSpec::parse(
        &body,
    )?)
}

/// Progress for one spec: separate curves for observed (needs a session),
/// runner and manual results, plus tokens-to-acceptance and R08 stalls for
/// the observed curve.
pub fn progress_report(store: &Store, spec_id: &str, session: Option<&str>) -> R<Value> {
    use token_autopsy_adapters::fingerprint::norm_ws;
    use token_autopsy_analysis::progress::{self as pg, CheckResult, Provenance, StallConfig};
    let spec = load_spec(store, spec_id)?;
    let stored = store.results(spec_id)?;
    let to_results = |prov: &str, p: Provenance| -> Vec<CheckResult> {
        stored
            .iter()
            .filter(|r| r.provenance == prov)
            .map(|r| CheckResult {
                check_id: r.check_id.clone(),
                passed: r.passed,
                at: Some(r.at.clone()),
                at_ms: token_autopsy_air::parse_rfc3339_ms(&r.at),
                provenance: p,
                evidence: format!("{prov}:{}", r.id),
            })
            .collect()
    };
    let runner = pg::series(&spec, &to_results("runner", Provenance::Runner));
    let manual = pg::series(&spec, &to_results("manual", Provenance::Manual));

    let mut observed = Value::Null;
    if let Some(sid) = session {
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
        let f = Filter {
            session_id: Some(sid.to_owned()),
            ..Default::default()
        };
        let rows = store.events(&f)?;
        if rows.is_empty() {
            return Err(format!("no events for session {sid}").into());
        }
        let evs: Vec<pg::ObservedEvent> = rows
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
        let edits: Vec<i64> = rows
            .iter()
            .filter(|e| {
                e.event_type == "TOOL_CALL"
                    && matches!(
                        e.payload.get("tool_class").and_then(Value::as_str),
                        Some("edit" | "write")
                    )
            })
            .filter_map(|e| {
                e.timestamp_utc
                    .as_deref()
                    .and_then(token_autopsy_air::parse_rfc3339_ms)
            })
            .collect();
        let results = pg::observed_results(&spec, &fps, &evs);
        let s = pg::series(&spec, &results);
        let usage: Vec<(i64, Option<u64>)> = store
            .usage_rows(&f)?
            .iter()
            .filter_map(|u| {
                u.timestamp_utc
                    .as_deref()
                    .and_then(token_autopsy_air::parse_rfc3339_ms)
                    .map(|t| (t, u.total()))
            })
            .collect();
        let stalls = pg::stalls(&s, &usage, &edits, &StallConfig::default());
        let unobservable: Vec<&str> = spec
            .checks
            .iter()
            .filter(|c| c.observe.is_none())
            .map(|c| c.check_id.as_str())
            .collect();
        observed = json!({
            "session": sid,
            "series": s,
            "tokens": pg::token_view(&s, &usage),
            "time": pg::time_view(
                &s,
                rows.iter()
                    .filter_map(|e| e.timestamp_utc.as_deref().and_then(token_autopsy_air::parse_rfc3339_ms))
                    .min(),
            ),
            "stalls": stalls,
            "checks_without_observe": unobservable,
        });
    }
    Ok(json!({
        "spec_id": spec.id(),
        "spec": spec,
        "definition": "progress = passed weight / total weight; lower bound treats unknown as not passed, upper bound as passed",
        "observed": observed,
        "runner": runner,
        "manual": manual,
        "note": "Streams are kept separate. Progress and tokens are correlated, not causally linked.",
    }))
}

/// Capability matrix shown by `doctor` and the Settings page.
pub fn capabilities() -> Value {
    json!({
        "codex": {"usage": "observed", "model": "observed", "cache_read": "observed",
                  "cache_write": "partial", "reasoning": "observed (subset of output)",
                  "tool_calls": "observed (name + salted fingerprints)", "parent_sessions": "partial",
                  "compaction": "observed", "file_edits": "unavailable (made through shell commands)",
                  "tests": "unavailable", "state_snapshots": "unavailable"},
        "claude_code": {"usage": "observed", "model": "observed", "cache_read": "observed",
                  "cache_write": "observed (5-minute / 1-hour split)", "reasoning": "partial (thinking_tokens when present)",
                  "tool_calls": "observed (name + salted fingerprints)", "subagents": "observed (sidechain/agentId)",
                  "file_edits": "observed (Edit/Write tools)", "compaction": "observed",
                  "tests": "unavailable", "state_snapshots": "unavailable"},
        "air": {"usage": "as written by the producer (validated, flagged)", "model": "as written",
                  "cache_read": "as written", "cache_write": "as written", "reasoning": "as written (subset of output)",
                  "tool_calls": "metadata only (content keys dropped on import)", "parent_sessions": "observed (parent_session_id)",
                  "file_edits": "as written", "compaction": "as written", "tests": "as written", "state_snapshots": "as written"}
    })
}

/// Wrapped summary for one period. `anchor` = None means today (UTC), or
/// for demo data the newest day in the data, so the demo is never empty.
pub fn wrapped(
    store: &Store,
    f: &Filter,
    kind: token_autopsy_report::wrapped::PeriodKind,
    anchor: Option<&str>,
    demo: bool,
    prices: &PriceTable,
    generator: String,
) -> R<token_autopsy_report::wrapped::Wrapped> {
    use token_autopsy_report::wrapped::{self as w, FindingLite};
    let all = Filter {
        since: None,
        until: None,
        ..f.clone()
    };
    let usages = store.usage_rows(&all)?;
    let anchor_day = match anchor {
        Some(a) => {
            w::parse_day(a).ok_or_else(|| format!("expected a date like 2026-11-27, got {a:?}"))?
        }
        None if demo => usages
            .iter()
            .filter_map(|u| {
                u.timestamp_utc
                    .as_deref()
                    .and_then(|t| t.get(..10))
                    .and_then(w::parse_day)
            })
            .max()
            .unwrap_or_else(w::today),
        None => w::today(),
    };
    let (found, _) = run_diagnosis(store, &all)?;
    let findings = found
        .into_iter()
        .map(|x| FindingLite {
            rule_id: x.rule_id.to_owned(),
            high_confidence: x.confidence_level == diagnose::Level::High,
            day: x.time_window.0,
        })
        .collect();
    Ok(w::build(w::Inputs {
        generator,
        demo,
        kind,
        anchor_day,
        usages: &usages,
        findings,
        prices,
    }))
}

/// Builds the offline report (HTML/JSON/CSV share it). Refuses an empty
/// filter and a non-conserved attribution.
pub fn build_report(
    store: &Store,
    f: &Filter,
    demo: bool,
    redact: bool,
    prices: &PriceTable,
    generator: String,
) -> R<token_autopsy_report::Report> {
    let filter_desc = format!(
        "agent={} session={} since={} until={}",
        f.provider.map_or("all", |p| p.as_str()),
        if f.session_id.is_some() {
            "selected"
        } else {
            "all"
        },
        f.since.as_deref().unwrap_or("-"),
        f.until.as_deref().unwrap_or("-")
    );
    let usages = store.usage_rows(f)?;
    if usages.is_empty() {
        return Err("no usage matches this filter; nothing to report".into());
    }
    let cost = token_autopsy_analysis::pricing::summarize(prices, &usages);
    let timelines = session_timelines(
        store,
        &Filter {
            since: None,
            until: None,
            ..f.clone()
        },
        5 * 60_000,
    )?
    .into_iter()
    .map(|(p, s, t)| ((p, s), t))
    .collect();
    let d = store.import_diagnostics()?;
    let r = token_autopsy_report::build(token_autopsy_report::Inputs {
        generator,
        demo,
        redact,
        filter: filter_desc,
        usages: &usages,
        timelines,
        cost: Some(cost),
        import_health: json!({
            "records_read_all_sources": d.records,
            "corrupt_lines": d.corrupt_lines,
            "oversized_lines": d.oversized_lines,
            "repeated_emissions_skipped": d.duplicate_records,
            "unknown_record_kinds": d.unknown_types.values().sum::<u64>(),
        }),
    });
    if !r.reconciliation.conserved {
        return Err("internal error: attribution not conserved; report not written".into());
    }
    Ok(r)
}

/// Re-reads every folder the user authorized from the CLI (incremental),
/// then applies the retention setting. Returns (files, failures, report, retention-deleted rows).
pub fn rescan_authorized(
    store: &mut Store,
) -> R<(u64, u64, token_autopsy_store::ImportReport, u64)> {
    let mut total = token_autopsy_store::ImportReport::default();
    let (mut files, mut failures) = (0, 0);
    for (prov, root, adapter_name) in store.authorized_roots_with_adapters()? {
        let provider = Provider::parse(&prov);
        let Ok(list) = token_autopsy_store::discover(Path::new(&root)) else {
            failures += 1;
            continue;
        };
        for f in list {
            files += 1;
            let res = match adapter_name.as_deref() {
                Some(name) if !name.is_empty() && name != "air" && name != "other" => {
                    store.ingest_file_agent(name, &f)
                }
                _ => store.ingest_file(provider, &f),
            };
            match res {
                Ok(r) => total.merge(&r),
                Err(_) => failures += 1,
            }
        }
    }
    let retained = store
        .apply_retention(token_autopsy_store::purge::today_day())?
        .map_or(0, |c| c.events + c.usage);
    Ok((files, failures, total, retained))
}

/// Primary category attribution for the filter (exploration, implementation,
/// verification, recovery, suspected redundant, overhead, unknown).
pub fn categories(store: &Store, f: &Filter) -> R<token_autopsy_analysis::category::Attribution> {
    let usages = store.usage_rows(f)?;
    let ev_filter = Filter {
        since: None,
        until: None,
        ..f.clone()
    };
    let events: BTreeMap<String, Vec<DiagEvent>> = session_events(store, &ev_filter)?
        .into_iter()
        .map(|((_, sid), evs)| (sid, evs))
        .collect();
    let (findings, _) = run_diagnosis(store, &ev_filter)?;
    let redundant: HashSet<&str> = findings
        .iter()
        .flat_map(|x| x.redundant_event_ids.iter().map(String::as_str))
        .collect();
    Ok(token_autopsy_analysis::category::attribute(
        &usages, &events, &redundant,
    ))
}
