//! Gemini CLI JSONL session adapter (metadata only).
//!
//! Reads Gemini CLI session/export JSONL records containing `usageMetadata`
//! (`promptTokenCount`, `cachedContentTokenCount`, `candidatesTokenCount`,
//! `thoughtsTokenCount`) and lightweight lifecycle/tool records.
//! Never stores prompts, arguments, tool output, or reasoning text.
//! Emits canonical AIR v1 records with `provider = "other"` and
//! `adapter_version = "gemini_cli/0.1"`.

use serde_json::{Value, json};
use token_autopsy_air::{EventType, Provider, SourceMode, Usage};

use crate::{
    Adapter, AdapterState, EventSpec, Output, RecordCtx, SessionInfo, count_unknown, fingerprint,
    get_str, get_u64, push_event, source_ref,
};

pub struct GeminiCliAdapter;

pub const VERSION: &str = "gemini_cli/0.1";

impl Adapter for GeminiCliAdapter {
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
        state: &mut AdapterState,
        out: &mut Output,
    ) {
        if let Some(sid) = get_str(rec, "sessionId").or_else(|| get_str(rec, "session_id"))
            && state.session_id.as_deref() != Some(sid)
        {
            state.session_id = Some(sid.to_owned());
            out.sessions.push(SessionInfo {
                session_id: sid.to_owned(),
                provider: Provider::Other,
                parent_session_id: None,
            });
        }
        let sid = state
            .session_id
            .clone()
            .unwrap_or_else(|| format!("gemini:{}", ctx.source_id));

        if let Some(cwd) = get_str(rec, "cwd") {
            state.cwd_fp = Some(fingerprint::fp(
                &state.salt,
                "cwd",
                &[&fingerprint::norm_path(cwd)],
            ));
        }

        if let Some(m) = get_str(rec, "model") {
            state.model = Some(m.to_owned());
        }

        let kind = get_str(rec, "type")
            .or_else(|| get_str(rec, "role"))
            .unwrap_or("");

        match kind {
            "user" => {
                state.turn_id = Some(format!("t:{}", state.sequence));
                push_event(
                    self,
                    &sid,
                    ctx,
                    state,
                    out,
                    EventSpec::new(EventType::UserRequest),
                );
            }
            "gemini" | "assistant" | "model" => {
                self.parse_usage(rec, &sid, ctx, state, out);
                let mut spec = EventSpec::new(EventType::ModelResponse);
                spec.payload = json!({ "source_agent": "gemini_cli" });
                push_event(self, &sid, ctx, state, out, spec);
            }
            "tool_call" | "function_call" => {
                let tool = get_str(rec, "name")
                    .or_else(|| get_str(rec, "tool"))
                    .unwrap_or("unknown");
                let call_id = get_str(rec, "id")
                    .or_else(|| get_str(rec, "call_id"))
                    .map(str::to_owned);
                let target_fp = get_str(rec, "path")
                    .or_else(|| get_str(rec, "target"))
                    .map(|p| fingerprint::fp(&state.salt, "path", &[&fingerprint::norm_path(p)]));
                let mut spec = EventSpec::new(EventType::ToolCall);
                spec.tool_call_id = call_id;
                spec.payload = json!({
                    "source_agent": "gemini_cli",
                    "tool_name": tool.chars().take(64).collect::<String>(),
                    "tool_class": classify_tool(tool),
                    "target_fp": target_fp,
                });
                push_event(self, &sid, ctx, state, out, spec);
            }
            "tool_result" | "function_response" => {
                let call_id = get_str(rec, "id")
                    .or_else(|| get_str(rec, "call_id"))
                    .map(str::to_owned);
                let is_err = rec
                    .get("is_error")
                    .and_then(Value::as_bool)
                    .or_else(|| rec.get("error").map(|v| !v.is_null()));
                let mut spec = EventSpec::new(EventType::ToolResult);
                spec.tool_call_id = call_id;
                spec.payload = json!({
                    "source_agent": "gemini_cli",
                    "is_error": is_err,
                });
                push_event(self, &sid, ctx, state, out, spec);
            }
            "error" => {
                let mut spec = EventSpec::new(EventType::Error);
                spec.payload = json!({ "source_agent": "gemini_cli" });
                push_event(self, &sid, ctx, state, out, spec);
            }
            other if !other.is_empty() => {
                if rec.get("usageMetadata").is_some() || rec.get("tokens").is_some() {
                    self.parse_usage(rec, &sid, ctx, state, out);
                } else {
                    count_unknown(out, other);
                }
            }
            _ => {
                if rec.get("usageMetadata").is_some() || rec.get("tokens").is_some() {
                    self.parse_usage(rec, &sid, ctx, state, out);
                }
            }
        }
    }
}

impl GeminiCliAdapter {
    fn parse_usage(
        &self,
        rec: &Value,
        sid: &str,
        ctx: &RecordCtx,
        state: &mut AdapterState,
        out: &mut Output,
    ) {
        let meta = rec
            .get("usageMetadata")
            .or_else(|| rec.get("tokens"))
            .unwrap_or(&Value::Null);
        if !meta.is_object() {
            return;
        }
        let prompt = get_u64(meta, "promptTokenCount").or_else(|| get_u64(meta, "input"));
        let cached = get_u64(meta, "cachedContentTokenCount").or_else(|| get_u64(meta, "cached"));
        let candidates = get_u64(meta, "candidatesTokenCount").or_else(|| get_u64(meta, "output"));
        let thoughts = get_u64(meta, "thoughtsTokenCount").or_else(|| get_u64(meta, "thoughts"));
        if prompt.is_none() && cached.is_none() && candidates.is_none() && thoughts.is_none() {
            return;
        }

        // Gemini reports `cachedContentTokenCount` as a subset of `promptTokenCount`.
        let input_uncached = match (prompt, cached) {
            (Some(p), Some(c)) => Some(p.saturating_sub(c)),
            (Some(p), None) => Some(p),
            _ => None,
        };
        let req_id = get_str(rec, "id")
            .or_else(|| get_str(rec, "request_id"))
            .map(str::to_owned)
            .unwrap_or_else(|| format!("g:{}:{}", ctx.source_id, ctx.offset));

        out.usages.push(Usage {
            request_key: format!("gemini_cli:{sid}:{req_id}"),
            provider: Provider::Other,
            session_id: sid.to_owned(),
            agent_id: None,
            turn_id: state.turn_id.clone(),
            timestamp_utc: ctx.timestamp.clone(),
            model: state.model.clone(),
            input_uncached,
            input_cache_read: cached,
            input_cache_write: None,
            output_total: candidates,
            reasoning_subset: thoughts.and_then(|t| candidates.map(|c| t.min(c))),
            raw_total: get_u64(meta, "totalTokenCount").or_else(|| get_u64(meta, "total")),
            cache_write_1h: None,
            speed: None,
            inference_geo: None,
            source_mode: SourceMode::Snapshot,
            source_ref: source_ref(ctx),
            quality_flags: vec!["source_agent:gemini_cli".to_owned()],
        });
    }
}

fn classify_tool(name: &str) -> &'static str {
    let l = name.to_ascii_lowercase();
    if l.contains("read") || l.contains("view") || l.contains("list") {
        "read"
    } else if l.contains("write") || l.contains("edit") || l.contains("replace") {
        "write"
    } else if l.contains("search") || l.contains("grep") || l.contains("glob") {
        "search"
    } else if l.contains("shell") || l.contains("run") || l.contains("bash") {
        "shell"
    } else {
        "other"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_chunk;

    #[test]
    fn parses_gemini_usage_metadata_conservatively() {
        let log = concat!(
            r#"{"sessionId":"gs-1","type":"user","timestamp":"2026-12-30T10:00:00Z","content":"secret prompt"}"#,
            "\n",
            r#"{"sessionId":"gs-1","id":"r1","type":"gemini","model":"gemini-2.5-pro","timestamp":"2026-12-30T10:00:02Z","usageMetadata":{"promptTokenCount":1000,"cachedContentTokenCount":600,"candidatesTokenCount":200,"thoughtsTokenCount":50,"totalTokenCount":1200}}"#,
            "\n"
        );
        let mut st = AdapterState {
            salt: "test-salt".into(),
            ..Default::default()
        };
        let mut out = Output::default();
        parse_chunk(
            &GeminiCliAdapter,
            log.as_bytes(),
            0,
            "gsrc",
            true,
            &mut st,
            &mut out,
        );
        assert_eq!(out.usages.len(), 1);
        let u = &out.usages[0];
        assert_eq!(u.input_uncached, Some(400));
        assert_eq!(u.input_cache_read, Some(600));
        assert_eq!(u.output_total, Some(200));
        assert_eq!(u.reasoning_subset, Some(50));
        assert_eq!(u.model.as_deref(), Some("gemini-2.5-pro"));
        let raw_events = serde_json::to_string(&out.events).unwrap();
        assert!(!raw_events.contains("secret prompt"));
    }
}
