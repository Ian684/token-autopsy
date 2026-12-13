//! Codex CLI rollout logs (`$CODEX_HOME/sessions/**/*.jsonl`).
//!
//! Semantics checked on real samples (docs/adapters/observed-formats-2026-11.md):
//! `input_tokens` includes `cached_input_tokens`, `reasoning_output_tokens` is a
//! subset of `output_tokens`, and `token_count` events can be emitted again
//! with an unchanged cumulative total. The canonical usage source is
//! `event_msg/token_count` (ADR-0006).

use serde_json::{Value, json};
use token_autopsy_air::{EventType, Provider, SourceMode, Usage};

use crate::{
    Adapter, AdapterState, EventSpec, Output, RecordCtx, SessionInfo, count_unknown, fingerprint,
    get_str, get_u64, hex_digest, push_event, source_ref,
};

pub struct CodexAdapter;

pub const VERSION: &str = "codex/0.1";

impl Adapter for CodexAdapter {
    fn provider(&self) -> Provider {
        Provider::Codex
    }
    fn version(&self) -> &'static str {
        VERSION
    }

    fn parse_record(
        &self,
        rec: &Value,
        ctx: &RecordCtx,
        state: &mut AdapterState,
        out: &mut Output,
    ) {
        let kind = get_str(rec, "type").unwrap_or("");
        let payload = rec.get("payload").unwrap_or(&Value::Null);
        match kind {
            "session_meta" => self.session_meta(payload, ctx, state, out),
            "turn_context" => {
                if let Some(m) = get_str(payload, "model") {
                    state.model = Some(m.to_owned());
                }
                if let Some(c) = get_str(payload, "cwd") {
                    state.cwd_fp = Some(fingerprint::fp(
                        &state.salt,
                        "cwd",
                        &[&fingerprint::norm_path(c)],
                    ));
                }
            }
            "response_item" => self.response_item(payload, ctx, state, out),
            "event_msg" => self.event_msg(payload, ctx, state, out),
            "compacted" => {
                let sid = session(state, ctx);
                push_event(
                    self,
                    &sid,
                    ctx,
                    state,
                    out,
                    EventSpec::new(EventType::Compaction),
                );
            }
            "token_usage_record" => self.usage_record(payload, ctx, state, out),
            // Known record kind that carries nothing AIR needs (yet).
            "world_state" => {}
            other => {
                count_unknown(out, other);
                let sid = session(state, ctx);
                let mut spec = EventSpec::new(EventType::Unknown);
                spec.payload = json!({ "raw_type": truncate(other) });
                push_event(self, &sid, ctx, state, out, spec);
            }
        }
    }
}

fn truncate(s: &str) -> String {
    s.chars().take(64).collect()
}

fn session(state: &AdapterState, ctx: &RecordCtx) -> String {
    state
        .session_id
        .clone()
        .unwrap_or_else(|| format!("unknown-session:{}", ctx.source_id))
}

impl CodexAdapter {
    fn session_meta(&self, p: &Value, ctx: &RecordCtx, state: &mut AdapterState, out: &mut Output) {
        let Some(id) = get_str(p, "id") else {
            count_unknown(out, "session_meta_without_id");
            return;
        };
        if state.session_id.as_deref() != Some(id) {
            state.session_id = Some(id.to_owned());
            state.prev_total_tokens = None;
            state.prev_fingerprint = None;
        }
        if let Some(c) = get_str(p, "cwd") {
            state.cwd_fp = Some(fingerprint::fp(
                &state.salt,
                "cwd",
                &[&fingerprint::norm_path(c)],
            ));
        }
        let parent = get_str(p, "parent_thread_id").map(str::to_owned);
        out.sessions.push(SessionInfo {
            session_id: id.to_owned(),
            provider: Provider::Codex,
            parent_session_id: parent,
        });
        let mut spec = EventSpec::new(EventType::SessionStart);
        spec.payload = json!({
            "cli_version": get_str(p, "cli_version"),
            "originator": get_str(p, "originator"),
        });
        push_event(self, id, ctx, state, out, spec);
    }

    fn response_item(
        &self,
        p: &Value,
        ctx: &RecordCtx,
        state: &mut AdapterState,
        out: &mut Output,
    ) {
        let sid = session(state, ctx);
        let item = get_str(p, "type").unwrap_or("");
        let call_id = get_str(p, "call_id").map(str::to_owned);
        let spec = match item {
            "function_call" | "custom_tool_call" | "local_shell_call" => {
                let mut s = EventSpec::new(EventType::ToolCall);
                s.tool_call_id = call_id;
                let name = get_str(p, "name").unwrap_or(if item == "local_shell_call" {
                    "shell"
                } else {
                    "unknown"
                });
                // function_call arguments are a JSON string; custom tools take free text.
                let input = match (p.get("arguments"), p.get("input"), p.get("action")) {
                    (Some(Value::String(a)), _, _) => {
                        serde_json::from_str(a).unwrap_or_else(|_| Value::String(a.clone()))
                    }
                    (_, Some(i), _) => i.clone(),
                    (_, _, Some(a)) => a.clone(),
                    _ => Value::Null,
                };
                s.payload = Value::Object(fingerprint::call_payload(
                    &state.salt,
                    name,
                    &input,
                    state.cwd_fp.as_deref(),
                ));
                s
            }
            "function_call_output" | "custom_tool_call_output" => {
                let mut s = EventSpec::new(EventType::ToolResult);
                s.tool_call_id = call_id;
                let (text, images) =
                    fingerprint::result_text(p.get("output").unwrap_or(&Value::Null));
                s.payload = Value::Object(fingerprint::result_payload(
                    &state.salt,
                    &text,
                    None,
                    images,
                    &fingerprint::image_digest(p.get("output").unwrap_or(&Value::Null)),
                ));
                s
            }
            "message" if get_str(p, "role") == Some("user") => {
                EventSpec::new(EventType::UserRequest)
            }
            // Assistant/developer messages and reasoning carry no metadata AIR
            // needs; reasoning content is never captured.
            _ => return,
        };
        push_event(self, &sid, ctx, state, out, spec);
    }

    fn event_msg(&self, p: &Value, ctx: &RecordCtx, state: &mut AdapterState, out: &mut Output) {
        let sid = session(state, ctx);
        let turn = get_str(p, "turn_id").map(str::to_owned);
        match get_str(p, "type").unwrap_or("") {
            "token_count" => self.token_count(p, ctx, state, out),
            "task_started" => {
                state.turn_id = turn.clone();
                let mut s = EventSpec::new(EventType::TaskStart);
                s.turn_id = turn;
                push_event(self, &sid, ctx, state, out, s);
            }
            "task_complete" | "turn_aborted" => {
                let mut s = EventSpec::new(EventType::TaskEnd);
                if get_str(p, "type") == Some("turn_aborted") {
                    s.flags.push("aborted".into());
                }
                s.turn_id = turn;
                push_event(self, &sid, ctx, state, out, s);
            }
            _ => {}
        }
    }

    fn token_count(&self, p: &Value, ctx: &RecordCtx, state: &mut AdapterState, out: &mut Output) {
        let Some(info) = p.get("info").filter(|v| v.is_object()) else {
            return; // `info: null` carries no usage (rate-limit only update)
        };
        let last = info.get("last_token_usage").unwrap_or(&Value::Null);
        // An empty object or an isolated cache counter can stay unchanged
        // across unrelated requests. Require a total or both additive parts
        // before using the snapshot as a deduplication key.
        let total = info.get("total_token_usage").filter(|t| {
            get_u64(t, "total_tokens").is_some()
                || (get_u64(t, "input_tokens").is_some() && get_u64(t, "output_tokens").is_some())
        });
        let sid = session(state, ctx);
        let mut flags = Vec::new();

        // Dedupe repeated emissions: the cumulative total did not move.
        let fingerprint = total.map(|t| hex_digest(t.to_string().as_bytes()));
        if fingerprint.is_some() && fingerprint == state.prev_fingerprint {
            out.diagnostics.duplicate_records += 1;
            return;
        }

        let parts = split_usage(last, &mut flags);
        let raw_total = parts.raw_total;
        if info
            .get("last_usage_includes_reasoning")
            .and_then(Value::as_bool)
            == Some(false)
        {
            flags.push("reasoning_semantics_unverified".into());
        }
        // Cumulative consistency: total(n) - total(n-1) == last(n).
        let cum_total = total.and_then(|t| get_u64(t, "total_tokens"));
        match (state.prev_total_tokens, cum_total, raw_total) {
            (Some(prev), Some(cur), _) if cur < prev => flags.push("counter_reset".into()),
            (Some(prev), Some(cur), Some(t)) if cur - prev != t => {
                flags.push("cumulative_mismatch".into())
            }
            (None, Some(cur), Some(t)) if cur != t => flags.push("missing_earlier_records".into()),
            _ => {}
        }

        let request_key = match &fingerprint {
            Some(fp) => format!("codex:{sid}:{fp}"),
            None => {
                flags.push("no_cumulative_fingerprint".into());
                format!("codex:{sid}:line:{}", ctx.digest)
            }
        };
        state.prev_fingerprint = fingerprint;
        if cum_total.is_some() {
            state.prev_total_tokens = cum_total;
        }
        // Newer Codex writes `token_usage_record` (with response_id) right
        // before the `token_count` of the same request. That request is
        // already counted under its response_id.
        if state.pending_record.take().as_deref() == Some(&usage_fingerprint(last)) {
            return;
        }
        self.emit(request_key, parts, flags, ctx, state, out);
    }

    /// `token_usage_record`: one model request with an exact `response_id`.
    /// Some requests (e.g. automated reviews) have this record but no
    /// `token_count`, so it is the primary source when present (ADR-0010).
    fn usage_record(&self, p: &Value, ctx: &RecordCtx, state: &mut AdapterState, out: &mut Output) {
        let Some(u) = p.get("usage").filter(|v| v.is_object()) else {
            return;
        };
        let mut flags = Vec::new();
        let request_key = match get_str(p, "response_id") {
            Some(rid) => format!("codex:resp:{rid}"),
            None => {
                flags.push("missing_response_id".into());
                format!("codex:{}:line:{}", session(state, ctx), ctx.digest)
            }
        };
        state.pending_record = Some(usage_fingerprint(u));
        let parts = split_usage(u, &mut flags);
        self.emit(request_key, parts, flags, ctx, state, out);
    }

    fn emit(
        &self,
        request_key: String,
        parts: Parts,
        flags: Vec<String>,
        ctx: &RecordCtx,
        state: &mut AdapterState,
        out: &mut Output,
    ) {
        let sid = session(state, ctx);
        let mut flags = flags;
        if state.session_id.is_none() && !flags.iter().any(|f| f == "session_id_missing") {
            flags.push("session_id_missing".to_owned());
        }
        out.usages.push(Usage {
            request_key,
            provider: Provider::Codex,
            session_id: sid.clone(),
            agent_id: None,
            turn_id: state.turn_id.clone(),
            timestamp_utc: ctx.timestamp.clone(),
            model: state.model.clone(),
            input_uncached: parts.uncached,
            input_cache_read: parts.cached,
            input_cache_write: parts.cache_write,
            output_total: parts.output,
            reasoning_subset: parts.reasoning,
            raw_total: parts.raw_total,
            // Codex has no cache-TTL tiers; a zero write needs no split.
            cache_write_1h: parts.cache_write.filter(|&w| w == 0),
            speed: None,
            inference_geo: None,
            source_mode: SourceMode::Delta,
            source_ref: source_ref(ctx),
            quality_flags: flags,
        });
        let mut spec = EventSpec::new(EventType::ModelUsage);
        spec.payload = json!({ "model": state.model });
        push_event(self, &sid, ctx, state, out, spec);
    }
}

struct Parts {
    uncached: Option<u64>,
    cached: Option<u64>,
    cache_write: Option<u64>,
    output: Option<u64>,
    reasoning: Option<u64>,
    raw_total: Option<u64>,
}

/// Splits a Codex usage object (input includes cached) into exclusive parts.
fn split_usage(u: &Value, flags: &mut Vec<String>) -> Parts {
    let input = get_u64(u, "input_tokens");
    let cached = get_u64(u, "cached_input_tokens");
    let output = get_u64(u, "output_tokens");
    let raw_total = get_u64(u, "total_tokens");
    let uncached = match (input, cached) {
        (Some(i), Some(c)) if c <= i => Some(i - c),
        (Some(_), Some(_)) => {
            flags.push("cached_exceeds_input".into());
            None
        }
        _ => None,
    };
    let cache_write = get_u64(u, "cache_write_input_tokens");
    if cache_write.is_none() {
        flags.push("cache_write_missing".into());
    }
    if let (Some(i), Some(o), Some(t)) = (input, output, raw_total)
        && i.checked_add(o) != Some(t)
    {
        flags.push("raw_total_mismatch".into());
    }
    Parts {
        uncached,
        cached,
        cache_write,
        output,
        reasoning: get_u64(u, "reasoning_output_tokens"),
        raw_total,
    }
}

/// Identity of a usage object's values, used to pair a record with its count.
fn usage_fingerprint(u: &Value) -> String {
    let f = |k| get_u64(u, k).map_or_else(|| "-".to_owned(), |v| v.to_string());
    format!(
        "{}/{}/{}/{}/{}/{}",
        f("input_tokens"),
        f("cached_input_tokens"),
        f("cache_write_input_tokens"),
        f("output_tokens"),
        f("reasoning_output_tokens"),
        f("total_tokens")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn impossible_usage_sum_is_flagged_without_wrapping() {
        let mut flags = Vec::new();
        let record = json!({"input_tokens":u64::MAX, "output_tokens":1, "total_tokens":0});
        split_usage(&record, &mut flags);
        assert!(flags.iter().any(|f| f == "raw_total_mismatch"));
    }
}
