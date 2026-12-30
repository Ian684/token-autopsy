//! Log adapters. Each adapter turns provider JSONL records into AIR v1
//! events and usage. Adapters never execute or interpret log content as
//! instructions. They keep **metadata only**: no prompts, tool arguments,
//! tool output or reasoning text.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use token_autopsy_air::{Event, EventType, Provenance, Provider, SCHEMA_VERSION, SourceRef, Usage};

pub mod aider;
pub mod air;
pub mod claude;
pub mod codex;
pub mod fingerprint;
pub mod gemini;
pub mod opencode;

/// Lines longer than this are skipped and counted (JSON-bomb / memory guard).
/// Real logs had compaction / tool-result lines up to ~10.6 MiB (2026-11-27),
/// none of them carrying usage; 32 MiB keeps those events with headroom.
pub const MAX_LINE_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostics {
    pub records: u64,
    pub empty_lines: u64,
    pub corrupt_lines: u64,
    pub oversized_lines: u64,
    /// Records the adapter itself recognised as repeated emissions.
    pub duplicate_records: u64,
    pub unknown_types: BTreeMap<String, u64>,
}

impl Diagnostics {
    pub fn merge(&mut self, o: &Diagnostics) {
        self.records += o.records;
        self.empty_lines += o.empty_lines;
        self.corrupt_lines += o.corrupt_lines;
        self.oversized_lines += o.oversized_lines;
        self.duplicate_records += o.duplicate_records;
        for (k, v) in &o.unknown_types {
            *self.unknown_types.entry(k.clone()).or_default() += v;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionInfo {
    pub session_id: String,
    pub provider: Provider,
    pub parent_session_id: Option<String>,
}

#[derive(Debug, Default)]
pub struct Output {
    pub events: Vec<Event>,
    pub usages: Vec<Usage>,
    pub sessions: Vec<SessionInfo>,
    pub diagnostics: Diagnostics,
}

/// Per-source parser state, persisted with the import cursor so incremental
/// imports continue exactly where they stopped.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)] // cursors saved by older versions lack newer fields
pub struct AdapterState {
    /// Current turn; requests are attributed to it until the next turn starts.
    pub turn_id: Option<String>,
    /// Codex: usage fingerprint of the last `token_usage_record`, so the
    /// `token_count` that mirrors it is not counted a second time.
    pub pending_record: Option<String>,
    /// Salted fingerprint of the working directory (never the path itself).
    pub cwd_fp: Option<String>,
    /// Per-database fingerprint salt. Set by the store before parsing and
    /// never persisted with the cursor.
    #[serde(skip)]
    pub salt: String,
    pub session_id: Option<String>,
    pub model: Option<String>,
    pub prev_total_tokens: Option<u64>,
    pub prev_fingerprint: Option<String>,
    pub sequence: u64,
}

/// Where a record came from.
pub struct RecordCtx<'a> {
    pub source_id: &'a str,
    pub offset: u64,
    pub digest: String,
    pub timestamp: Option<String>,
}

pub trait Adapter {
    fn provider(&self) -> Provider;
    fn version(&self) -> &'static str;
    fn parse_record(
        &self,
        rec: &Value,
        ctx: &RecordCtx,
        state: &mut AdapterState,
        out: &mut Output,
    );
}

pub fn adapter_for(provider: Provider) -> Option<Box<dyn Adapter>> {
    match provider {
        Provider::Codex => Some(Box::new(codex::CodexAdapter)),
        Provider::ClaudeCode => Some(Box::new(claude::ClaudeAdapter)),
        // "other" sources are canonical AIR JSONL (any producer).
        Provider::Other => Some(Box::new(air::AirAdapter)),
    }
}

/// Resolve an adapter by CLI agent name, including adapters that emit
/// canonical AIR v1 records under `Provider::Other`.
pub fn adapter_for_agent(name: &str) -> Option<Box<dyn Adapter>> {
    match name.trim().to_ascii_lowercase().as_str() {
        "codex" => Some(Box::new(codex::CodexAdapter)),
        "claude" | "claude_code" => Some(Box::new(claude::ClaudeAdapter)),
        "air" | "other" => Some(Box::new(air::AirAdapter)),
        "gemini" | "gemini_cli" | "gemini-cli" => Some(Box::new(gemini::GeminiCliAdapter)),
        "opencode" | "open_code" => Some(Box::new(opencode::OpenCodeAdapter)),
        "aider" => Some(Box::new(aider::AiderAdapter)),
        _ => None,
    }
}

pub fn hex_digest(bytes: &[u8]) -> String {
    let d = Sha256::digest(bytes);
    d.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// Parse the complete JSONL records in `bytes`. `bytes[0]` is at file offset
/// `base_offset`. Returns how many bytes were consumed. An unterminated tail is
/// consumed only if `at_eof` is set and the tail is a complete JSON value
/// (a valid JSON object cannot be a strict prefix of a longer one). Otherwise
/// it is left for the next import, so partial writes are never misread.
pub fn parse_chunk(
    adapter: &dyn Adapter,
    bytes: &[u8],
    base_offset: u64,
    source_id: &str,
    at_eof: bool,
    state: &mut AdapterState,
    out: &mut Output,
) -> usize {
    let mut pos = 0usize;
    while pos < bytes.len() {
        let (line, next, terminated) = match bytes[pos..].iter().position(|&b| b == b'\n') {
            Some(i) => (&bytes[pos..pos + i], pos + i + 1, true),
            None => (&bytes[pos..], bytes.len(), false),
        };
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if !terminated {
            let trimmed = trim_ascii(line);
            if !at_eof || trimmed.is_empty() {
                if trimmed.is_empty() && at_eof {
                    pos = next;
                }
                break;
            }
            match serde_json::from_slice::<Value>(trimmed) {
                Ok(_) => {}
                Err(_) => break, // partial write: wait for more bytes
            }
        }
        handle_line(
            adapter,
            line,
            base_offset + pos as u64,
            source_id,
            state,
            out,
        );
        pos = next;
    }
    pos
}

fn trim_ascii(b: &[u8]) -> &[u8] {
    let start = b
        .iter()
        .position(|c| !c.is_ascii_whitespace())
        .unwrap_or(b.len());
    let end = b
        .iter()
        .rposition(|c| !c.is_ascii_whitespace())
        .map_or(start, |e| e + 1);
    &b[start..end]
}

fn handle_line(
    adapter: &dyn Adapter,
    line: &[u8],
    offset: u64,
    source_id: &str,
    state: &mut AdapterState,
    out: &mut Output,
) {
    let line = trim_ascii(line);
    if line.is_empty() {
        out.diagnostics.empty_lines += 1;
        return;
    }
    if line.len() > MAX_LINE_BYTES {
        out.diagnostics.oversized_lines += 1;
        return;
    }
    let rec: Value = match serde_json::from_slice(line) {
        Ok(v @ Value::Object(_)) => v,
        _ => {
            out.diagnostics.corrupt_lines += 1;
            return;
        }
    };
    out.diagnostics.records += 1;
    let ctx = RecordCtx {
        source_id,
        offset,
        digest: hex_digest(line),
        // Stored in UTC so day grouping and ordering are correct across offsets.
        timestamp: rec
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(token_autopsy_air::to_utc),
    };
    adapter.parse_record(&rec, &ctx, state, out);
}

// ---- helpers shared by adapters ----

pub(crate) fn get_u64(v: &Value, key: &str) -> Option<u64> {
    v.get(key).and_then(Value::as_u64)
}

pub(crate) fn get_str<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

pub(crate) fn source_ref(ctx: &RecordCtx) -> SourceRef {
    SourceRef {
        source_id: ctx.source_id.to_owned(),
        record_offset: Some(ctx.offset),
        record_id: None,
        digest: Some(ctx.digest.clone()),
    }
}

pub(crate) struct EventSpec {
    pub event_type: EventType,
    pub index: usize,
    pub turn_id: Option<String>,
    pub request_id: Option<String>,
    pub tool_call_id: Option<String>,
    pub payload: Value,
    pub flags: Vec<String>,
}

impl EventSpec {
    pub fn new(event_type: EventType) -> Self {
        EventSpec {
            event_type,
            index: 0,
            turn_id: None,
            request_id: None,
            tool_call_id: None,
            payload: Value::Object(Default::default()),
            flags: vec![],
        }
    }
}

pub(crate) fn push_event(
    adapter: &dyn Adapter,
    session_id: &str,
    ctx: &RecordCtx,
    state: &mut AdapterState,
    out: &mut Output,
    spec: EventSpec,
) {
    state.sequence += 1;
    out.events.push(Event {
        schema_version: SCHEMA_VERSION.to_owned(),
        // Content-derived so a copied file maps to the same events.
        event_id: format!("{}:{}", ctx.digest, spec.index),
        provider: adapter.provider(),
        adapter_version: adapter.version().to_owned(),
        session_id: session_id.to_owned(),
        parent_session_id: None,
        turn_id: spec.turn_id,
        request_id: spec.request_id,
        tool_call_id: spec.tool_call_id,
        task_id: None,
        // Salted working-directory fingerprint: groups sessions by project
        // without storing the path.
        project_id: state.cwd_fp.clone(),
        event_type: spec.event_type,
        timestamp_utc: ctx.timestamp.clone(),
        sequence: Some(state.sequence),
        duration_ms: None,
        source_ref: source_ref(ctx),
        provenance: Provenance::Observed,
        payload: spec.payload,
        quality_flags: spec.flags,
        extra: Default::default(),
    });
}

pub(crate) fn count_unknown(out: &mut Output, kind: &str) {
    // Bound the key so hostile logs cannot grow the map with huge strings.
    let key: String = kind.chars().take(64).collect();
    *out.diagnostics.unknown_types.entry(key).or_default() += 1;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_tail_is_not_consumed() {
        let a = codex::CodexAdapter;
        let mut st = AdapterState::default();
        let mut out = Output::default();
        let data = b"{\"type\":\"world_state\"}\n{\"type\":\"event_m";
        let used = parse_chunk(&a, data, 0, "s", true, &mut st, &mut out);
        assert_eq!(used, 23);
        assert_eq!(out.diagnostics.records, 1);
        assert_eq!(out.diagnostics.corrupt_lines, 0);
    }

    #[test]
    fn complete_tail_without_newline_is_consumed_at_eof_only() {
        let a = codex::CodexAdapter;
        let data = b"{\"type\":\"world_state\"}";
        let mut st = AdapterState::default();
        let mut out = Output::default();
        assert_eq!(parse_chunk(&a, data, 0, "s", false, &mut st, &mut out), 0);
        assert_eq!(
            parse_chunk(&a, data, 0, "s", true, &mut st, &mut out),
            data.len()
        );
    }

    #[test]
    fn corrupt_empty_and_non_object_lines_are_counted() {
        let a = claude::ClaudeAdapter;
        let mut st = AdapterState::default();
        let mut out = Output::default();
        let data = b"\n   \r\n{oops\n[1,2]\n\"str\"\n";
        parse_chunk(&a, data, 0, "s", true, &mut st, &mut out);
        assert_eq!(out.diagnostics.empty_lines, 2);
        assert_eq!(out.diagnostics.corrupt_lines, 3);
        assert_eq!(out.diagnostics.records, 0);
    }
}
