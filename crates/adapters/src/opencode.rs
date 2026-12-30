//! OpenCode JSONL message adapter (metadata only).
//!
//! Parses OpenCode message/part JSONL exports containing `tokens`
//! (`input`, `output`, `reasoning`, `cache: { read, write }`).
//! Never stores prompts, arguments, tool output, or reasoning text.
//! Emits canonical AIR v1 records with `provider = "other"` and
//! `adapter_version = "opencode/0.1"`.

use serde_json::{Value, json};
use token_autopsy_air::{EventType, Provider, SourceMode, Usage};

use crate::{
    Adapter, AdapterState, EventSpec, Output, RecordCtx, SessionInfo, fingerprint, get_str,
    get_u64, push_event, source_ref,
};

pub struct OpenCodeAdapter;

pub const VERSION: &str = "opencode/0.1";

impl Adapter for OpenCodeAdapter {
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
        if let Some(sid) = get_str(rec, "sessionID").or_else(|| get_str(rec, "session_id"))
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
            .unwrap_or_else(|| format!("opencode:{}", ctx.source_id));

        if let Some(cwd) = get_str(rec, "path").or_else(|| get_str(rec, "cwd")) {
            state.cwd_fp = Some(fingerprint::fp(
                &state.salt,
                "cwd",
                &[&fingerprint::norm_path(cwd)],
            ));
        }

        if let Some(m) = get_str(rec, "modelID").or_else(|| get_str(rec, "model")) {
            state.model = Some(m.to_owned());
        }

        let role = get_str(rec, "role")
            .or_else(|| get_str(rec, "type"))
            .unwrap_or("");
        match role {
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
            "assistant" => {
                if let Some(tokens) = rec.get("tokens").filter(|v| v.is_object()) {
                    let input_uncached = get_u64(tokens, "input");
                    let output_total = get_u64(tokens, "output");
                    let reasoning = get_u64(tokens, "reasoning");
                    let cache = tokens.get("cache").unwrap_or(&Value::Null);
                    let cache_read = get_u64(cache, "read");
                    let cache_write = get_u64(cache, "write");
                    let req_id = get_str(rec, "id")
                        .map(str::to_owned)
                        .unwrap_or_else(|| format!("oc:{}:{}", ctx.source_id, ctx.offset));
                    out.usages.push(Usage {
                        request_key: format!("opencode:{sid}:{req_id}"),
                        provider: Provider::Other,
                        session_id: sid.clone(),
                        agent_id: None,
                        turn_id: state.turn_id.clone(),
                        timestamp_utc: ctx.timestamp.clone(),
                        model: state.model.clone(),
                        input_uncached,
                        input_cache_read: cache_read,
                        input_cache_write: cache_write,
                        output_total,
                        reasoning_subset: reasoning.and_then(|r| output_total.map(|o| r.min(o))),
                        raw_total: None,
                        cache_write_1h: None,
                        speed: None,
                        inference_geo: None,
                        source_mode: SourceMode::Snapshot,
                        source_ref: source_ref(ctx),
                        quality_flags: vec!["source_agent:opencode".to_owned()],
                    });
                }
                let mut spec = EventSpec::new(EventType::ModelResponse);
                spec.payload = json!({ "source_agent": "opencode" });
                push_event(self, &sid, ctx, state, out, spec);
            }
            "tool" => {
                let state_obj = rec.get("state").unwrap_or(rec);
                let tool = get_str(rec, "tool")
                    .or_else(|| get_str(state_obj, "tool"))
                    .unwrap_or("unknown");
                let call_id = get_str(rec, "callID")
                    .or_else(|| get_str(rec, "call_id"))
                    .or_else(|| get_str(rec, "id"))
                    .map(str::to_owned);
                let args = state_obj
                    .get("input")
                    .or_else(|| rec.get("args"))
                    .or_else(|| rec.get("arguments"))
                    .unwrap_or(&Value::Null);
                let mut payload =
                    fingerprint::call_payload(&state.salt, tool, args, state.cwd_fp.as_deref());
                payload.insert("source_agent".into(), Value::String("opencode".into()));
                let mut spec = EventSpec::new(EventType::ToolCall);
                spec.tool_call_id = call_id.clone();
                spec.payload = Value::Object(payload);
                push_event(self, &sid, ctx, state, out, spec);

                let status = get_str(state_obj, "status");
                let output_val = state_obj
                    .get("output")
                    .or_else(|| rec.get("output"))
                    .or_else(|| rec.get("content"));
                if output_val.is_some() || matches!(status, Some("completed" | "error")) {
                    let content = output_val.unwrap_or(&Value::Null);
                    let (text, images) = fingerprint::result_text(content);
                    let img_digest = fingerprint::image_digest(content);
                    let is_err = rec
                        .get("is_error")
                        .and_then(Value::as_bool)
                        .or_else(|| status.map(|s| s == "error"));
                    let mut rpayload = fingerprint::result_payload(
                        &state.salt,
                        &text,
                        is_err,
                        images,
                        &img_digest,
                    );
                    rpayload.insert("source_agent".into(), Value::String("opencode".into()));
                    let mut rspec = EventSpec::new(EventType::ToolResult);
                    rspec.tool_call_id = call_id;
                    rspec.payload = Value::Object(rpayload);
                    push_event(self, &sid, ctx, state, out, rspec);
                }
            }
            "tool_result" => {
                let call_id = get_str(rec, "callID")
                    .or_else(|| get_str(rec, "call_id"))
                    .or_else(|| get_str(rec, "id"))
                    .map(str::to_owned);
                let content = rec
                    .get("output")
                    .or_else(|| rec.get("result"))
                    .or_else(|| rec.get("content"))
                    .unwrap_or(&Value::Null);
                let (text, images) = fingerprint::result_text(content);
                let img_digest = fingerprint::image_digest(content);
                let is_err = rec.get("is_error").and_then(Value::as_bool);
                let mut payload =
                    fingerprint::result_payload(&state.salt, &text, is_err, images, &img_digest);
                payload.insert("source_agent".into(), Value::String("opencode".into()));
                let mut spec = EventSpec::new(EventType::ToolResult);
                spec.tool_call_id = call_id;
                spec.payload = Value::Object(payload);
                push_event(self, &sid, ctx, state, out, spec);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_chunk;

    #[test]
    fn parses_opencode_tokens_and_drops_content() {
        let log = r#"{"sessionID":"oc-1","id":"m1","role":"assistant","modelID":"claude-sonnet-4","timestamp":"2026-12-30T11:00:00Z","text":"never store","tokens":{"input":300,"output":120,"reasoning":40,"cache":{"read":900,"write":100}}}"#;
        let line = format!("{log}\n");
        let mut st = AdapterState {
            salt: "s".into(),
            ..Default::default()
        };
        let mut out = Output::default();
        parse_chunk(
            &OpenCodeAdapter,
            line.as_bytes(),
            0,
            "osrc",
            true,
            &mut st,
            &mut out,
        );
        assert_eq!(out.usages.len(), 1);
        let u = &out.usages[0];
        assert_eq!(u.input_uncached, Some(300));
        assert_eq!(u.input_cache_read, Some(900));
        assert_eq!(u.input_cache_write, Some(100));
        assert_eq!(u.output_total, Some(120));
        assert_eq!(u.reasoning_subset, Some(40));
        assert!(
            !serde_json::to_string(&out.events)
                .unwrap()
                .contains("never store")
        );
    }

    #[test]
    fn fingerprints_opencode_tool_calls_and_results() {
        let log = concat!(
            r#"{"sessionID":"oc-fp","type":"tool","callID":"c1","tool":"read_file","state":{"status":"completed","input":{"file_path":"secret.rs"},"output":"secret contents"}}"#,
            "\n",
            r#"{"sessionID":"oc-fp","type":"tool","callID":"c2","tool":"read_file","state":{"status":"completed","input":{"file_path":"secret.rs"},"output":"secret contents"}}"#,
            "\n"
        );
        let mut st = AdapterState {
            salt: "s".into(),
            ..Default::default()
        };
        let mut out = Output::default();
        parse_chunk(
            &OpenCodeAdapter,
            log.as_bytes(),
            0,
            "osrc",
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
        assert!(!raw.contains("secret.rs"));
        assert!(!raw.contains("secret contents"));
    }
}
