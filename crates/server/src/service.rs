//! Query logic shared by the CLI and the HTTP API, so both always return
//! the same numbers (AGENTS.md §10: "同一資料 CLI/UI 數字一致").

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use agentdoctor_air::{Provider, UsageTotals};
use agentdoctor_analysis::diagnose::{self, Config as DiagConfig, DiagEvent, Finding};
use agentdoctor_analysis::pricing::PriceTable;
use agentdoctor_analysis::timeline::{self, TimedEvent, Timeline};
use agentdoctor_store::{EventRow, Filter, Store};
use serde::Serialize;
use serde_json::{Value, json};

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
    use agentdoctor_adapters::fingerprint::result_text;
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
                  "tests": "unavailable", "state_snapshots": "unavailable"}
    })
}
