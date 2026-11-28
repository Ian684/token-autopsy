//! Canonical AIR v1 JSONL import (AGENTS.md §5.1 "canonical AIR JSONL").
//!
//! One record per line. A line is a usage record if it has `"kind": "usage"`
//! or a `request_key`; otherwise it is an event (`"kind": "event"` or an
//! `event_id`). Both follow `schemas/air-v1.*.schema.json`. Any producer
//! (another agent's exporter, a script, the SDK) can write these files;
//! nothing is executed or loaded dynamically.
//!
//! The importer stays defensive, because the file comes from outside:
//! * the schema major version must be `air/1`; other versions are counted
//!   as unknown and skipped;
//! * `source_ref` is replaced with this file and line, so provenance points
//!   at what was actually read;
//! * event payloads keep metadata only: keys that usually hold content
//!   (`text`, `prompt`, `arguments`, `output`, …) and long strings are
//!   dropped, and the event is flagged `payload_redacted`;
//! * usage that breaks AIR invariants (reasoning larger than output) is
//!   kept but flagged, never silently fixed.

use serde_json::{Map, Value};
use token_autopsy_air::{Event, Provider, Usage};

use crate::{Adapter, AdapterState, Output, RecordCtx, SessionInfo, source_ref};

pub const VERSION: &str = "air/0.1";

const CONTENT_KEYS: &[&str] = &[
    "text",
    "content",
    "prompt",
    "message",
    "messages",
    "arguments",
    "args",
    "input",
    "output",
    "stdout",
    "stderr",
    "command",
    "cmd",
    "diff",
    "patch",
    "body",
    "query",
    "reasoning",
    "thinking",
    "result",
];
const MAX_PAYLOAD_STRING: usize = 200;

pub struct AirAdapter;

/// Drops content-like keys and long strings. Returns true if anything was removed.
fn scrub(v: &mut Value, depth: usize) -> bool {
    let mut removed = false;
    match v {
        Value::Object(m) => {
            let keys: Vec<String> = m.keys().cloned().collect();
            for k in keys {
                let lk = k.to_ascii_lowercase();
                if CONTENT_KEYS.contains(&lk.as_str()) || depth > 4 {
                    m.remove(&k);
                    removed = true;
                } else if let Some(x) = m.get_mut(&k) {
                    removed |= scrub(x, depth + 1);
                }
            }
        }
        Value::Array(a) => {
            if a.len() > 64 {
                a.truncate(64);
                removed = true;
            }
            for x in a.iter_mut() {
                removed |= scrub(x, depth + 1);
            }
        }
        Value::String(s) if s.len() > MAX_PAYLOAD_STRING => {
            *v = Value::Null;
            removed = true;
        }
        _ => {}
    }
    removed
}

fn major_ok(v: &str) -> bool {
    v == "air/1" || v.starts_with("air/1.")
}

impl Adapter for AirAdapter {
    fn provider(&self) -> Provider {
        Provider::Other
    }
    fn version(&self) -> &'static str {
        VERSION
    }
    fn parse_record(
        &self,
        rec: &Value,
        ctx: &RecordCtx,
        _state: &mut AdapterState,
        out: &mut Output,
    ) {
        let kind = rec.get("kind").and_then(Value::as_str);
        let is_usage =
            kind == Some("usage") || (kind.is_none() && rec.get("request_key").is_some());
        let is_event = kind == Some("event") || (kind.is_none() && rec.get("event_id").is_some());
        let mut rec = rec.clone();
        if let Some(m) = rec.as_object_mut() {
            m.remove("kind");
        }
        if is_usage {
            match serde_json::from_value::<Usage>(rec) {
                Ok(mut u) => {
                    if u.request_key.is_empty() || u.session_id.is_empty() {
                        out.diagnostics.corrupt_lines += 1;
                        return;
                    }
                    if let (Some(r), Some(o)) = (u.reasoning_subset, u.output_total)
                        && r > o
                    {
                        u.quality_flags.push("reasoning_exceeds_output".into());
                    }
                    if u.source_mode != token_autopsy_air::SourceMode::Delta {
                        // A cumulative/snapshot record cannot be summed per request.
                        u.quality_flags.push("air_non_delta_usage".into());
                    }
                    u.timestamp_utc = u
                        .timestamp_utc
                        .as_deref()
                        .and_then(token_autopsy_air::to_utc);
                    u.source_ref = source_ref(ctx);
                    u.quality_flags.push("imported_air".into());
                    out.usages.push(u);
                }
                Err(_) => out.diagnostics.corrupt_lines += 1,
            }
        } else if is_event {
            let version = rec
                .get("schema_version")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            if !major_ok(&version) {
                *out.diagnostics
                    .unknown_types
                    .entry(format!(
                        "air_schema:{}",
                        version.chars().take(32).collect::<String>()
                    ))
                    .or_default() += 1;
                return;
            }
            match serde_json::from_value::<Event>(rec) {
                Ok(mut e) => {
                    if e.event_id.is_empty() || e.session_id.is_empty() {
                        out.diagnostics.corrupt_lines += 1;
                        return;
                    }
                    if scrub(&mut e.payload, 0) {
                        e.quality_flags.push("payload_redacted".into());
                    }
                    // Unknown top-level fields from newer minors are dropped
                    // here: they could carry content.
                    e.extra = Map::new();
                    // A project ID must be an opaque token: anything else
                    // (e.g. a path) is replaced by its digest.
                    if let Some(p) = &e.project_id
                        && !(p.len() <= 64 && p.bytes().all(|b| b.is_ascii_alphanumeric()))
                    {
                        e.project_id = Some(crate::hex_digest(p.as_bytes())[..16].to_owned());
                    }
                    e.timestamp_utc = e
                        .timestamp_utc
                        .as_deref()
                        .and_then(token_autopsy_air::to_utc);
                    e.source_ref = source_ref(ctx);
                    if e.parent_session_id.is_some() {
                        out.sessions.push(SessionInfo {
                            session_id: e.session_id.clone(),
                            provider: e.provider,
                            parent_session_id: e.parent_session_id.clone(),
                        });
                    }
                    out.events.push(e);
                }
                Err(_) => out.diagnostics.corrupt_lines += 1,
            }
        } else {
            *out.diagnostics
                .unknown_types
                .entry(format!(
                    "air_kind:{}",
                    kind.unwrap_or("?").chars().take(32).collect::<String>()
                ))
                .or_default() += 1;
        }
    }
}
