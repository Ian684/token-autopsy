//! Claude Code session logs (`~/.claude/projects/<project>/*.jsonl`).
//!
//! Each content block of one assistant message is written as its own line
//! and repeats the same `message.usage`. Usage is therefore keyed by
//! `message.id` + `requestId` and deduplicated by the store (ADR-0006).
//! `input_tokens` is uncached input; cache read/creation are separate parts;
//! `output_tokens_details.thinking_tokens` is a subset of `output_tokens`.

use serde_json::{Value, json};
use token_autopsy_air::{EventType, Provider, SourceMode, Usage};

use crate::{
    Adapter, AdapterState, EventSpec, Output, RecordCtx, SessionInfo, count_unknown, fingerprint,
    get_str, get_u64, push_event, source_ref,
};

pub struct ClaudeAdapter;

pub const VERSION: &str = "claude_code/0.1";

/// Record kinds seen in real logs that hold UI/bookkeeping state only.
const IGNORED: &[&str] = &[
    "attachment",
    "file-history-snapshot",
    "file-history-delta",
    "summary",
    "custom-title",
    "last-prompt",
    "agent-name",
    "mode",
    "queue-operation",
    "bridge-session",
    "api-request",
    "api-request-blob",
    "api-request-shape",
    "cost-state",
    "data-flow-records",
    "tools-used",
    "relocated",
    "atis-latch",
    "progress",
];

impl Adapter for ClaudeAdapter {
    fn provider(&self) -> Provider {
        Provider::ClaudeCode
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
        if let Some(c) = get_str(rec, "cwd") {
            state.cwd_fp = Some(fingerprint::fp(
                &state.salt,
                "cwd",
                &[&fingerprint::norm_path(c)],
            ));
        }
        if let Some(sid) = get_str(rec, "sessionId")
            && state.session_id.as_deref() != Some(sid)
        {
            state.session_id = Some(sid.to_owned());
            out.sessions.push(SessionInfo {
                session_id: sid.to_owned(),
                provider: Provider::ClaudeCode,
                parent_session_id: None,
            });
        }
        let sid = state
            .session_id
            .clone()
            .unwrap_or_else(|| format!("unknown-session:{}", ctx.source_id));
        match kind {
            "assistant" => self.assistant(rec, &sid, ctx, state, out),
            "user" => self.user(rec, &sid, ctx, state, out),
            "system" => {
                let et = match get_str(rec, "subtype") {
                    Some("compact_boundary") => EventType::Compaction,
                    Some("api_error") => EventType::Error,
                    _ => return,
                };
                push_event(self, &sid, ctx, state, out, EventSpec::new(et));
            }
            k if IGNORED.contains(&k) => {}
            other => {
                count_unknown(out, other);
                let mut spec = EventSpec::new(EventType::Unknown);
                spec.payload = json!({ "raw_type": other.chars().take(64).collect::<String>() });
                push_event(self, &sid, ctx, state, out, spec);
            }
        }
    }
}

impl ClaudeAdapter {
    fn assistant(
        &self,
        rec: &Value,
        sid: &str,
        ctx: &RecordCtx,
        state: &mut AdapterState,
        out: &mut Output,
    ) {
        let msg = rec.get("message").unwrap_or(&Value::Null);
        let model = get_str(msg, "model").map(str::to_owned);
        let msg_id = get_str(msg, "id");
        let req_id = get_str(rec, "requestId");
        let sidechain = rec.get("isSidechain").and_then(Value::as_bool) == Some(true);
        let agent_id = if sidechain {
            get_str(rec, "agentId").map(str::to_owned)
        } else {
            None
        };

        // Tool calls: one event per tool_use block; name, class and salted
        // fingerprints only (no arguments).
        let cwd_fp = get_str(rec, "cwd")
            .map(|c| fingerprint::fp(&state.salt, "cwd", &[&fingerprint::norm_path(c)]));
        if let Some(blocks) = msg.get("content").and_then(Value::as_array) {
            for (i, b) in blocks.iter().enumerate() {
                if get_str(b, "type") == Some("tool_use") {
                    let mut s = EventSpec::new(EventType::ToolCall);
                    s.index = i;
                    s.request_id = req_id.map(str::to_owned);
                    s.tool_call_id = get_str(b, "id").map(str::to_owned);
                    s.payload = Value::Object(fingerprint::call_payload(
                        &state.salt,
                        get_str(b, "name").unwrap_or("unknown"),
                        b.get("input").unwrap_or(&Value::Null),
                        cwd_fp.as_deref(),
                    ));
                    if sidechain {
                        s.flags.push("sidechain".into());
                    }
                    push_event(self, sid, ctx, state, out, s);
                }
            }
        }

        let Some(u) = msg.get("usage").filter(|v| v.is_object()) else {
            return;
        };
        if model.as_deref() == Some("<synthetic>") {
            return; // client-side placeholder message, not a model request
        }
        let mut flags = Vec::new();
        if sidechain {
            flags.push("sidechain".to_owned());
        }
        let request_key = match (msg_id, req_id) {
            (Some(m), Some(r)) => format!("claude:{m}:{r}"),
            (Some(m), None) => {
                flags.push("missing_request_id".into());
                format!("claude:{m}:-")
            }
            (None, _) => {
                flags.push("missing_message_id".into());
                format!("claude:line:{}", ctx.digest)
            }
        };
        let reasoning = u
            .get("output_tokens_details")
            .and_then(|d| get_u64(d, "thinking_tokens"));
        // 5-minute vs 1-hour cache writes are priced differently. Accept the
        // split only when it adds up to the reported total.
        let cache_write = get_u64(u, "cache_creation_input_tokens");
        let cache_write_1h = match (cache_write, u.get("cache_creation")) {
            (Some(0), _) => Some(0),
            (Some(total), Some(cc)) => {
                match (
                    get_u64(cc, "ephemeral_5m_input_tokens"),
                    get_u64(cc, "ephemeral_1h_input_tokens"),
                ) {
                    (Some(m5), Some(h1)) if m5 + h1 == total => Some(h1),
                    _ => {
                        flags.push("cache_write_split_mismatch".into());
                        None
                    }
                }
            }
            _ => None,
        };
        let usage = Usage {
            request_key,
            provider: Provider::ClaudeCode,
            session_id: sid.to_owned(),
            agent_id,
            turn_id: state.turn_id.clone(),
            timestamp_utc: ctx.timestamp.clone(),
            model: model.clone(),
            input_uncached: get_u64(u, "input_tokens"),
            input_cache_read: get_u64(u, "cache_read_input_tokens"),
            input_cache_write: cache_write,
            output_total: get_u64(u, "output_tokens"),
            reasoning_subset: reasoning,
            raw_total: None,
            cache_write_1h,
            speed: get_str(u, "speed").map(|s| s.chars().take(32).collect()),
            inference_geo: get_str(u, "inference_geo").map(|s| s.chars().take(32).collect()),
            source_mode: SourceMode::Snapshot,
            source_ref: source_ref(ctx),
            quality_flags: flags,
        };
        out.usages.push(usage);
        let mut s = EventSpec::new(EventType::ModelUsage);
        s.index = usize::MAX; // distinct from per-block events of the same line
        s.request_id = req_id.map(str::to_owned);
        s.payload = json!({ "model": model });
        push_event(self, sid, ctx, state, out, s);
    }

    fn user(
        &self,
        rec: &Value,
        sid: &str,
        ctx: &RecordCtx,
        state: &mut AdapterState,
        out: &mut Output,
    ) {
        let content = rec.get("message").and_then(|m| m.get("content"));
        let is_prompt = match content {
            Some(Value::String(_)) => true,
            Some(Value::Array(b)) => !b.iter().any(|x| get_str(x, "type") == Some("tool_result")),
            _ => false,
        };
        // A main-thread user prompt starts a new turn (inferred from line order).
        // Subagent (sidechain) prompts stay inside the parent turn.
        if is_prompt && rec.get("isSidechain").and_then(Value::as_bool) != Some(true) {
            state.turn_id = get_str(rec, "uuid").map(|u| format!("prompt:{u}"));
        }
        match content {
            Some(Value::Array(blocks)) => {
                let mut any = false;
                for (i, b) in blocks.iter().enumerate() {
                    if get_str(b, "type") == Some("tool_result") {
                        any = true;
                        let mut s = EventSpec::new(EventType::ToolResult);
                        s.index = i;
                        s.tool_call_id = get_str(b, "tool_use_id").map(str::to_owned);
                        let (text, images) =
                            fingerprint::result_text(b.get("content").unwrap_or(&Value::Null));
                        s.payload = Value::Object(fingerprint::result_payload(
                            &state.salt,
                            &text,
                            b.get("is_error").and_then(Value::as_bool),
                            images,
                            &fingerprint::image_digest(b.get("content").unwrap_or(&Value::Null)),
                        ));
                        push_event(self, sid, ctx, state, out, s);
                    }
                }
                if !any {
                    push_event(
                        self,
                        sid,
                        ctx,
                        state,
                        out,
                        EventSpec::new(EventType::UserRequest),
                    );
                }
            }
            Some(Value::String(_)) => push_event(
                self,
                sid,
                ctx,
                state,
                out,
                EventSpec::new(EventType::UserRequest),
            ),
            _ => {}
        }
    }
}
