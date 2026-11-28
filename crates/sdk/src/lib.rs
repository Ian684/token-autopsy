//! Token Autopsy SDK (AGENTS.md §4: versioned JSON schemas, a Rust trait and
//! an adapter example).
//!
//! Integrations work by **writing canonical AIR v1 JSONL**, which
//! `token-autopsy scan --agent air --path DIR --allow` imports. Token Autopsy
//! never loads third-party code: a converter runs on its own, and its output
//! is plain data that the importer validates and scrubs (see
//! `token_autopsy_adapters::air`).
//!
//! ```no_run
//! use token_autopsy_sdk::{AirWriter, Provider, usage};
//! let mut w = AirWriter::new(std::io::stdout());
//! let mut u = usage(Provider::Other, "session-1", "request-1");
//! u.input_uncached = Some(120);
//! u.input_cache_read = Some(0);
//! u.input_cache_write = Some(0);
//! u.output_total = Some(40);
//! w.write_usage(&u).unwrap();
//! ```
//!
//! Rules a converter must follow (the importer enforces what it can):
//! * `None` means **unknown**, never zero. Only write `Some(0)` when the
//!   source says zero.
//! * Usage is per request (`source_mode: delta`). Convert cumulative counters
//!   to per-request deltas first; otherwise rows are flagged.
//! * `reasoning_subset` is part of `output_total`, not extra.
//! * Payloads hold metadata only (tool name, sizes, exit codes, hashes).
//!   Prompts, arguments and outputs are dropped on import anyway.

use std::io::Write;

use serde_json::{Map, Value, json};
pub use token_autopsy_air::{
    Event, EventType, Provenance, Provider, SCHEMA_VERSION, SourceMode, SourceRef, Usage,
};

/// JSON Schema of an AIR v1 event (draft 2020-12).
pub const EVENT_SCHEMA: &str = include_str!("../assets/schemas/air-v1.event.schema.json");
/// JSON Schema of an AIR v1 usage record (draft 2020-12).
pub const USAGE_SCHEMA: &str = include_str!("../assets/schemas/air-v1.usage.schema.json");

fn placeholder_ref() -> SourceRef {
    // Replaced by the importer with the real file and line.
    SourceRef {
        source_id: "producer".into(),
        record_offset: None,
        record_id: None,
        digest: None,
    }
}

/// An event with required fields set and everything else empty.
pub fn event(provider: Provider, session_id: &str, event_id: &str, event_type: EventType) -> Event {
    Event {
        schema_version: SCHEMA_VERSION.into(),
        event_id: event_id.into(),
        provider,
        adapter_version: "sdk".into(),
        session_id: session_id.into(),
        parent_session_id: None,
        turn_id: None,
        request_id: None,
        tool_call_id: None,
        task_id: None,
        project_id: None,
        event_type,
        timestamp_utc: None,
        sequence: None,
        duration_ms: None,
        source_ref: placeholder_ref(),
        provenance: Provenance::Observed,
        payload: json!({}),
        quality_flags: Vec::new(),
        extra: Map::new(),
    }
}

/// A usage record with every count unknown (`None`).
pub fn usage(provider: Provider, session_id: &str, request_key: &str) -> Usage {
    Usage {
        request_key: request_key.into(),
        provider,
        session_id: session_id.into(),
        agent_id: None,
        turn_id: None,
        timestamp_utc: None,
        model: None,
        input_uncached: None,
        input_cache_read: None,
        input_cache_write: None,
        output_total: None,
        reasoning_subset: None,
        raw_total: None,
        cache_write_1h: None,
        speed: None,
        inference_geo: None,
        source_mode: SourceMode::Delta,
        source_ref: placeholder_ref(),
        quality_flags: Vec::new(),
    }
}

/// One output record of a converter.
#[derive(Debug, Clone)]
pub enum AirRecord {
    Event(Box<Event>),
    Usage(Box<Usage>),
}

/// Writes AIR JSONL, one record per line, tagged with `"kind"`.
pub struct AirWriter<W: Write> {
    w: W,
    pub written: u64,
}

impl<W: Write> AirWriter<W> {
    pub fn new(w: W) -> Self {
        AirWriter { w, written: 0 }
    }
    fn line(&mut self, kind: &str, v: Value) -> std::io::Result<()> {
        let mut v = v;
        if let Some(m) = v.as_object_mut() {
            m.insert("kind".into(), json!(kind));
        }
        serde_json::to_writer(&mut self.w, &v)?;
        self.w.write_all(b"\n")?;
        self.written += 1;
        Ok(())
    }
    pub fn write_event(&mut self, e: &Event) -> std::io::Result<()> {
        self.line("event", serde_json::to_value(e)?)
    }
    pub fn write_usage(&mut self, u: &Usage) -> std::io::Result<()> {
        self.line("usage", serde_json::to_value(u)?)
    }
    pub fn write(&mut self, r: &AirRecord) -> std::io::Result<()> {
        match r {
            AirRecord::Event(e) => self.write_event(e),
            AirRecord::Usage(u) => self.write_usage(u),
        }
    }
    pub fn into_inner(self) -> W {
        self.w
    }
}

/// The trait a converter implements: one source line in, AIR records out.
/// It keeps whatever state it needs (e.g. the current session) between lines.
pub trait LogConverter {
    /// Short name, written as `adapter_version` on events that lack one.
    fn name(&self) -> &str;
    /// Converts one line. Lines it does not understand should be skipped
    /// (return `Ok(())` with nothing pushed), not guessed.
    fn convert_line(&mut self, line: &str, out: &mut Vec<AirRecord>) -> Result<(), String>;
}

/// Runs a converter over every line of `input` and writes AIR JSONL.
/// Returns (lines read, records written, lines that failed).
pub fn convert<C: LogConverter, W: Write>(
    conv: &mut C,
    input: &str,
    w: &mut AirWriter<W>,
) -> std::io::Result<(u64, u64, u64)> {
    let (mut lines, mut failed) = (0, 0);
    let before = w.written;
    let mut buf = Vec::new();
    for line in input.lines() {
        if line.trim().is_empty() {
            continue;
        }
        lines += 1;
        buf.clear();
        match conv.convert_line(line, &mut buf) {
            Ok(()) => {
                for r in &buf {
                    let mut r = r.clone();
                    if let AirRecord::Event(e) = &mut r
                        && (e.adapter_version.is_empty() || e.adapter_version == "sdk")
                    {
                        e.adapter_version = conv.name().to_owned();
                    }
                    w.write(&r)?;
                }
            }
            Err(_) => failed += 1,
        }
    }
    Ok((lines, w.written - before, failed))
}

/// What the Token Autopsy importer would make of an AIR JSONL text. It runs
/// the real importer in memory, without a database.
#[derive(Debug, Clone, serde::Serialize)]
pub struct CheckReport {
    pub events: usize,
    pub usage: usize,
    pub sessions_with_parent: usize,
    pub diagnostics: token_autopsy_adapters::Diagnostics,
    pub flagged: std::collections::BTreeMap<String, u64>,
}

pub fn check(text: &str) -> CheckReport {
    let adapter = token_autopsy_adapters::air::AirAdapter;
    let mut state = token_autopsy_adapters::AdapterState::default();
    let mut out = token_autopsy_adapters::Output::default();
    token_autopsy_adapters::parse_chunk(
        &adapter,
        text.as_bytes(),
        0,
        "check",
        true,
        &mut state,
        &mut out,
    );
    let mut flagged = std::collections::BTreeMap::new();
    for f in out
        .usages
        .iter()
        .flat_map(|u| &u.quality_flags)
        .chain(out.events.iter().flat_map(|e| &e.quality_flags))
    {
        *flagged.entry(f.clone()).or_default() += 1;
    }
    CheckReport {
        events: out.events.len(),
        usage: out.usages.len(),
        sessions_with_parent: out.sessions.len(),
        diagnostics: out.diagnostics,
        flagged,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schemas_are_valid_json_with_versioned_ids() {
        for s in [EVENT_SCHEMA, USAGE_SCHEMA] {
            let v: Value = serde_json::from_str(s).unwrap();
            assert!(v["$id"].as_str().unwrap().contains("air-v1"));
        }
    }

    #[test]
    fn written_records_import_cleanly_and_unknown_stays_unknown() {
        let mut w = AirWriter::new(Vec::new());
        let mut e = event(Provider::Other, "s1", "e1", EventType::SessionStart);
        e.timestamp_utc = Some("2026-11-01T00:00:00Z".into());
        w.write_event(&e).unwrap();
        let mut u = usage(Provider::Other, "s1", "r1");
        u.input_uncached = Some(5);
        u.output_total = Some(7);
        w.write_usage(&u).unwrap();
        let text = String::from_utf8(w.into_inner()).unwrap();
        let r = check(&text);
        assert_eq!((r.events, r.usage), (1, 1));
        assert_eq!(r.diagnostics.corrupt_lines, 0);
        assert_eq!(r.flagged.get("imported_air"), Some(&1));
        // cache_read/cache_write were never set: they must not become 0.
        assert!(text.contains("\"input_cache_read\":null"));
    }
}
