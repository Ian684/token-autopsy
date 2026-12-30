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
                let fallback_args;
                let args = match rec
                    .get("args")
                    .or_else(|| rec.get("arguments"))
                    .or_else(|| rec.get("input"))
                {
                    Some(v) => v,
                    None => {
                        fallback_args =
                            match get_str(rec, "path").or_else(|| get_str(rec, "target")) {
                                Some(p) => json!({ "path": p }),
                                None => Value::Null,
                            };
                        &fallback_args
                    }
                };
                let mut payload =
                    fingerprint::call_payload(&state.salt, tool, args, state.cwd_fp.as_deref());
                payload.insert("source_agent".into(), Value::String("gemini_cli".into()));
                payload.insert(
                    "tool_class".into(),
                    Value::String(classify_tool(tool).into()),
                );
                let mut spec = EventSpec::new(EventType::ToolCall);
                spec.tool_call_id = call_id;
                spec.payload = Value::Object(payload);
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
                let content = rec
                    .get("response")
                    .or_else(|| rec.get("result"))
                    .or_else(|| rec.get("content"))
                    .or_else(|| rec.get("output"))
                    .unwrap_or(&Value::Null);
                let (text, images) = fingerprint::result_text(content);
                let text = if text.is_empty() && content.is_object() {
                    content.to_string()
                } else {
                    text
                };
                let img_digest = fingerprint::image_digest(content);
                let mut payload =
                    fingerprint::result_payload(&state.salt, &text, is_err, images, &img_digest);
                payload.insert("source_agent".into(), Value::String("gemini_cli".into()));
                let mut spec = EventSpec::new(EventType::ToolResult);
                spec.tool_call_id = call_id;
                spec.payload = Value::Object(payload);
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

    #[test]
    fn fingerprints_repeated_gemini_tool_calls_without_leaking_args() {
        let log = concat!(
            r#"{"sessionId":"gs-fp","type":"tool_call","id":"c1","name":"read_file","args":{"file_path":"src/secret_name.rs"}}"#,
            "\n",
            r#"{"sessionId":"gs-fp","type":"tool_result","id":"c1","response":"secret body contents"}"#,
            "\n",
            r#"{"sessionId":"gs-fp","type":"tool_call","id":"c2","name":"read_file","args":{"file_path":"src/secret_name.rs"}}"#,
            "\n",
            r#"{"sessionId":"gs-fp","type":"tool_result","id":"c2","response":"secret body contents"}"#,
            "\n"
        );
        let mut st = AdapterState {
            salt: "fp-salt".into(),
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
        assert_eq!(out.events.len(), 4);
        assert_eq!(
            out.events[0].payload["target_fp"],
            out.events[2].payload["target_fp"]
        );
        assert_eq!(
            out.events[1].payload["result_fp"],
            out.events[3].payload["result_fp"]
        );
        let raw = serde_json::to_string(&out.events).unwrap();
        assert!(!raw.contains("secret_name"));
        assert!(!raw.contains("secret body"));
    }
}
