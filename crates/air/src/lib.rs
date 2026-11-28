//! AIR v1 — Agent Intermediate Representation.
//!
//! AIR is an *observation* protocol: it records what a log actually shows,
//! with provenance and quality flags. It never claims to reconstruct hidden
//! agent state. Every usage component is `Option<u64>`: `None` means
//! **unknown**, never zero (AGENTS.md §5.3, ADR-0005).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const SCHEMA_VERSION: &str = "air/1";

/// Parses an RFC 3339 timestamp (`2026-11-01T10:00:00.123Z`, `…+08:00`) into
/// Unix milliseconds (UTC). Returns `None` for anything it cannot parse
/// exactly. Callers then treat the time as unknown and never guess.
pub fn parse_rfc3339_ms(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 20
        || b[4] != b'-'
        || b[7] != b'-'
        || !(b[10] == b'T' || b[10] == b't' || b[10] == b' ')
        || b[13] != b':'
        || b[16] != b':'
    {
        return None;
    }
    let num = |r: std::ops::Range<usize>| -> Option<i64> {
        let part = s.get(r)?;
        if part.bytes().all(|c| c.is_ascii_digit()) {
            part.parse().ok()
        } else {
            None
        }
    };
    let (y, mo, d, h, mi, se) = (
        num(0..4)?,
        num(5..7)?,
        num(8..10)?,
        num(11..13)?,
        num(14..16)?,
        num(17..19)?,
    );
    if !(1..=12).contains(&mo) || d < 1 || d > days_in_month(y, mo) || h > 23 || mi > 59 || se > 60
    {
        return None;
    }
    let mut i = 19;
    let mut ms = 0i64;
    if b.get(i) == Some(&b'.') {
        i += 1;
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        let frac = &s[start..i];
        if frac.is_empty() {
            return None;
        }
        let digits: String = frac.chars().chain("000".chars()).take(3).collect();
        ms = digits.parse().ok()?;
    }
    let offset_min = match s.get(i..)? {
        "Z" | "z" => 0,
        tz if tz.len() == 6 && (tz.starts_with('+') || tz.starts_with('-')) && &tz[3..4] == ":" => {
            let oh: i64 = tz.get(1..3)?.parse().ok()?;
            let om: i64 = tz.get(4..6)?.parse().ok()?;
            if oh > 23 || om > 59 {
                return None;
            }
            let v = oh * 60 + om;
            if tz.starts_with('-') { -v } else { v }
        }
        _ => return None,
    };
    let days = days_from_civil(y, mo, d);
    let secs = days * 86_400 + h * 3600 + mi * 60 + se.min(59) - offset_min * 60;
    Some(secs * 1000 + ms)
}

fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        _ => 28,
    }
}

/// Days since 1970-01-01 (Howard Hinnant's algorithm).
/// Normalizes an RFC 3339 timestamp to UTC (`…Z`), so stored timestamps
/// sort and group by UTC day correctly. Values already in UTC are kept as
/// written; offsets are converted (`2026-11-05T09:00:00+08:00` →
/// `2026-11-05T01:00:00.000Z`). Unparseable values give `None` (unknown).
pub fn to_utc(s: &str) -> Option<String> {
    let ms = parse_rfc3339_ms(s)?;
    if s.ends_with('Z') || s.ends_with('z') {
        let mut t = s.to_owned();
        t.pop();
        t.push('Z');
        return Some(t.replacen(['t', ' '], "T", 1));
    }
    let (days, rem) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    Some(format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z",
        rem / 3_600_000,
        (rem / 60_000) % 60,
        (rem / 1000) % 60,
        rem % 1000
    ))
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    Codex,
    ClaudeCode,
    #[serde(other)]
    Other,
}

impl Provider {
    pub fn as_str(self) -> &'static str {
        match self {
            Provider::Codex => "codex",
            Provider::ClaudeCode => "claude_code",
            Provider::Other => "other",
        }
    }
    pub fn parse(s: &str) -> Provider {
        match s {
            "codex" => Provider::Codex,
            "claude_code" | "claude" => Provider::ClaudeCode,
            _ => Provider::Other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EventType {
    SessionStart,
    SessionEnd,
    TaskStart,
    TaskEnd,
    UserRequest,
    ModelRequest,
    ModelResponse,
    ModelUsage,
    ToolCall,
    ToolResult,
    FileRead,
    FileWrite,
    Search,
    Patch,
    Build,
    Test,
    Compaction,
    SubagentStart,
    SubagentEnd,
    StateSnapshot,
    AcceptanceResult,
    Error,
    /// Any type this reader does not know (forward compatibility).
    #[serde(other)]
    Unknown,
}

impl EventType {
    pub fn as_str(self) -> &'static str {
        match self {
            EventType::SessionStart => "SESSION_START",
            EventType::SessionEnd => "SESSION_END",
            EventType::TaskStart => "TASK_START",
            EventType::TaskEnd => "TASK_END",
            EventType::UserRequest => "USER_REQUEST",
            EventType::ModelRequest => "MODEL_REQUEST",
            EventType::ModelResponse => "MODEL_RESPONSE",
            EventType::ModelUsage => "MODEL_USAGE",
            EventType::ToolCall => "TOOL_CALL",
            EventType::ToolResult => "TOOL_RESULT",
            EventType::FileRead => "FILE_READ",
            EventType::FileWrite => "FILE_WRITE",
            EventType::Search => "SEARCH",
            EventType::Patch => "PATCH",
            EventType::Build => "BUILD",
            EventType::Test => "TEST",
            EventType::Compaction => "COMPACTION",
            EventType::SubagentStart => "SUBAGENT_START",
            EventType::SubagentEnd => "SUBAGENT_END",
            EventType::StateSnapshot => "STATE_SNAPSHOT",
            EventType::AcceptanceResult => "ACCEPTANCE_RESULT",
            EventType::Error => "ERROR",
            EventType::Unknown => "UNKNOWN",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provenance {
    Observed,
    Inferred,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceRef {
    pub source_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record_offset: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub schema_version: String,
    pub event_id: String,
    pub provider: Provider,
    pub adapter_version: String,
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(rename = "type")]
    pub event_type: EventType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timestamp_utc: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sequence: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    pub source_ref: SourceRef,
    pub provenance: Provenance,
    /// Metadata only. Adapters must not put prompts, tool arguments or tool output here.
    #[serde(default)]
    pub payload: Value,
    #[serde(default)]
    pub quality_flags: Vec<String>,
    /// Fields from a newer AIR minor version are kept, not dropped.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceMode {
    Delta,
    Cumulative,
    Snapshot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Coverage {
    /// All mutually exclusive components are known.
    Complete,
    /// Some components are unknown.
    Partial,
}

/// Token usage of one model request, split into mutually exclusive parts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    pub request_key: String,
    pub provider: Provider,
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    /// Turn (user prompt → agent response cycle) this request belongs to, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timestamp_utc: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub input_uncached: Option<u64>,
    pub input_cache_read: Option<u64>,
    pub input_cache_write: Option<u64>,
    pub output_total: Option<u64>,
    /// Subset of `output_total`. Never added to totals.
    pub reasoning_subset: Option<u64>,
    /// Total as reported by the provider, kept for comparison only.
    pub raw_total: Option<u64>,
    /// Part of `input_cache_write` written with a 1-hour TTL (the rest is
    /// 5-minute). `None` = split unknown. Needed because the two are priced differently.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_1h: Option<u64>,
    /// Provider-reported speed tier (e.g. "standard", "fast"), if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<String>,
    /// Provider-reported inference region (e.g. "global", "us"), if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inference_geo: Option<String>,
    pub source_mode: SourceMode,
    pub source_ref: SourceRef,
    #[serde(default)]
    pub quality_flags: Vec<String>,
}

impl Usage {
    /// `uncached + cache_read + cache_write`, only when all three are known.
    pub fn input_total(&self) -> Option<u64> {
        Some(self.input_uncached? + self.input_cache_read? + self.input_cache_write?)
    }
    /// `input_total + output_total`, only when every part is known.
    pub fn total(&self) -> Option<u64> {
        Some(self.input_total()? + self.output_total?)
    }
    pub fn coverage(&self) -> Coverage {
        if self.total().is_some() {
            Coverage::Complete
        } else {
            Coverage::Partial
        }
    }
}

/// Sum of known values plus the number of requests where the value was unknown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tally {
    pub known: u64,
    pub unknown_count: u64,
}

impl Tally {
    pub fn add(&mut self, v: Option<u64>) {
        match v {
            Some(x) => self.known += x,
            None => self.unknown_count += 1,
        }
    }
    pub fn merge(&mut self, o: Tally) {
        self.known += o.known;
        self.unknown_count += o.unknown_count;
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageTotals {
    pub requests: u64,
    pub input_uncached: Tally,
    pub input_cache_read: Tally,
    pub input_cache_write: Tally,
    pub output_total: Tally,
    pub reasoning_subset: Tally,
    pub input_total: Tally,
    pub total: Tally,
}

impl UsageTotals {
    pub fn add(&mut self, u: &Usage) {
        self.requests += 1;
        self.input_uncached.add(u.input_uncached);
        self.input_cache_read.add(u.input_cache_read);
        self.input_cache_write.add(u.input_cache_write);
        self.output_total.add(u.output_total);
        self.reasoning_subset.add(u.reasoning_subset);
        self.input_total.add(u.input_total());
        self.total.add(u.total());
    }
    pub fn merge(&mut self, o: &UsageTotals) {
        self.requests += o.requests;
        self.input_uncached.merge(o.input_uncached);
        self.input_cache_read.merge(o.input_cache_read);
        self.input_cache_write.merge(o.input_cache_write);
        self.output_total.merge(o.output_total);
        self.reasoning_subset.merge(o.reasoning_subset);
        self.input_total.merge(o.input_total);
        self.total.merge(o.total);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn to_utc_converts_offsets_and_keeps_utc() {
        assert_eq!(
            to_utc("2026-11-05T09:00:00+08:00").as_deref(),
            Some("2026-11-05T01:00:00.000Z")
        );
        assert_eq!(
            to_utc("2026-11-04T20:00:10-05:00").as_deref(),
            Some("2026-11-05T01:00:10.000Z")
        );
        assert_eq!(
            to_utc("2026-11-05T01:00:00.123Z").as_deref(),
            Some("2026-11-05T01:00:00.123Z")
        );
        assert_eq!(
            to_utc("2026-01-01T00:30:00+01:00").as_deref(),
            Some("2025-12-31T23:30:00.000Z")
        );
        assert_eq!(to_utc("yesterday"), None);
    }

    use super::*;
    use serde_json::json;

    fn usage(parts: [Option<u64>; 4]) -> Usage {
        Usage {
            request_key: "k".into(),
            provider: Provider::Codex,
            session_id: "s".into(),
            agent_id: None,
            turn_id: None,
            timestamp_utc: None,
            model: None,
            input_uncached: parts[0],
            input_cache_read: parts[1],
            input_cache_write: parts[2],
            output_total: parts[3],
            reasoning_subset: Some(5),
            raw_total: None,
            cache_write_1h: None,
            speed: None,
            inference_geo: None,
            source_mode: SourceMode::Delta,
            source_ref: SourceRef {
                source_id: "src".into(),
                record_offset: Some(0),
                record_id: None,
                digest: None,
            },
            quality_flags: vec![],
        }
    }

    #[test]
    fn rfc3339_parsing() {
        assert_eq!(parse_rfc3339_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_rfc3339_ms("1970-01-01T00:00:01.5Z"), Some(1500));
        // Same instant in three spellings.
        let utc = parse_rfc3339_ms("2026-11-01T10:00:00.000Z").unwrap();
        assert_eq!(parse_rfc3339_ms("2026-11-01T18:00:00+08:00"), Some(utc));
        assert_eq!(parse_rfc3339_ms("2026-11-01T05:30:00.000-04:30"), Some(utc));
        // Cross-checked with Python's datetime (2026-11-27).
        assert_eq!(utc, 1_793_527_200_000);
        assert_eq!(
            parse_rfc3339_ms("2024-02-29T00:00:00Z"),
            Some(1_709_164_800_000)
        );
        assert_eq!(
            parse_rfc3339_ms("2026-11-01T10:00:00.123456789Z"),
            Some(utc + 123)
        );
        for bad in [
            "",
            "2026-11-01",
            "2026-11-01T10:00:00",
            "2026-13-01T00:00:00Z",
            "2026-02-29T00:00:00Z",
            "2026-11-01T24:00:00Z",
            "2026-11-01T10:00:00.Z",
            "2026-11-01T10:00:00+8:00",
            "x026-11-01T10:00:00Z",
        ] {
            assert_eq!(parse_rfc3339_ms(bad), None, "{bad}");
        }
    }

    #[test]
    fn totals_require_all_parts() {
        let full = usage([Some(10), Some(20), Some(30), Some(40)]);
        assert_eq!(full.input_total(), Some(60));
        assert_eq!(full.total(), Some(100));
        assert_eq!(full.coverage(), Coverage::Complete);
        let missing = usage([Some(10), None, Some(30), Some(40)]);
        assert_eq!(missing.input_total(), None);
        assert_eq!(missing.total(), None);
        assert_eq!(missing.coverage(), Coverage::Partial);
    }

    #[test]
    fn reasoning_is_not_added() {
        let mut t = UsageTotals::default();
        t.add(&usage([Some(1), Some(1), Some(1), Some(10)]));
        assert_eq!(t.total.known, 13);
        assert_eq!(t.reasoning_subset.known, 5);
    }

    #[test]
    fn unknown_is_counted_not_zeroed() {
        let mut t = UsageTotals::default();
        t.add(&usage([Some(1), Some(2), Some(3), Some(4)]));
        t.add(&usage([Some(1), None, Some(3), Some(4)]));
        assert_eq!(t.requests, 2);
        assert_eq!(
            t.input_cache_read,
            Tally {
                known: 2,
                unknown_count: 1
            }
        );
        assert_eq!(
            t.total,
            Tally {
                known: 10,
                unknown_count: 1
            }
        );
    }

    #[test]
    fn event_round_trip_and_forward_compat() {
        let raw = json!({
            "schema_version": "air/1",
            "event_id": "e1",
            "provider": "codex",
            "adapter_version": "codex/1",
            "session_id": "s1",
            "type": "TOOL_CALL",
            "source_ref": {"source_id": "src", "record_offset": 7},
            "provenance": "observed",
            "payload": {"tool_name": "exec"},
            "quality_flags": [],
            "future_field": {"x": 1}
        });
        let ev: Event = serde_json::from_value(raw.clone()).unwrap();
        assert_eq!(ev.event_type, EventType::ToolCall);
        assert_eq!(ev.extra.get("future_field"), Some(&json!({"x": 1})));
        let back = serde_json::to_value(&ev).unwrap();
        assert_eq!(back, raw);
    }

    #[test]
    fn unknown_enum_values_degrade() {
        let ev: Event = serde_json::from_value(json!({
            "schema_version": "air/2",
            "event_id": "e1",
            "provider": "some_new_agent",
            "adapter_version": "x",
            "session_id": "s1",
            "type": "BRAND_NEW_TYPE",
            "source_ref": {"source_id": "src"},
            "provenance": "guessed"
        }))
        .unwrap();
        assert_eq!(ev.provider, Provider::Other);
        assert_eq!(ev.event_type, EventType::Unknown);
        assert_eq!(ev.provenance, Provenance::Unknown);
    }
}
