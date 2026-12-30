//! Aider JSONL analytics/session adapter (metadata only).
//!
//! Reads Aider analytics JSONL events (`prompt_tokens`/`input_tokens`,
//! `completion_tokens`/`output_tokens`, `cache_read_tokens`, `cache_write_tokens`).
//! Never stores prompts, file diffs, or code content.
//! Emits canonical AIR v1 records with `provider = "other"` and
//! `adapter_version = "aider/0.1"`.

use serde_json::{Value, json};
use token_autopsy_air::{EventType, Provider, SourceMode, Usage};

use crate::{
    Adapter, AdapterState, EventSpec, Output, RecordCtx, SessionInfo, fingerprint, get_str,
    get_u64, push_event, source_ref,
};

pub struct AiderAdapter;

pub const VERSION: &str = "aider/0.1";

impl Adapter for AiderAdapter {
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
        if let Some(sid) = get_str(rec, "session_id").or_else(|| get_str(rec, "user_id"))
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
            .unwrap_or_else(|| format!("aider:{}", ctx.source_id));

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

        let props = rec.get("properties").unwrap_or(rec);
        let input_uncached =
            get_u64(props, "prompt_tokens").or_else(|| get_u64(props, "input_tokens"));
        let output_total =
            get_u64(props, "completion_tokens").or_else(|| get_u64(props, "output_tokens"));
        let cache_read = get_u64(props, "cache_read_tokens");
        let cache_write = get_u64(props, "cache_write_tokens");

        if input_uncached.is_some()
            || output_total.is_some()
            || cache_read.is_some()
            || cache_write.is_some()
        {
            let req_id = get_str(rec, "id")
                .map(str::to_owned)
                .unwrap_or_else(|| format!("ai:{}:{}", ctx.source_id, ctx.offset));
            out.usages.push(Usage {
                request_key: format!("aider:{sid}:{req_id}"),
                provider: Provider::Other,
                session_id: sid.clone(),
                agent_id: None,
                turn_id: state.turn_id.clone(),
                timestamp_utc: ctx.timestamp.clone(),
                model: state
                    .model
                    .clone()
                    .or_else(|| get_str(props, "model").map(str::to_owned)),
                input_uncached,
                input_cache_read: cache_read,
                input_cache_write: cache_write,
                output_total,
                reasoning_subset: None,
                raw_total: None,
                cache_write_1h: None,
                speed: None,
                inference_geo: None,
                source_mode: SourceMode::Snapshot,
                source_ref: source_ref(ctx),
                quality_flags: vec!["source_agent:aider".to_owned()],
            });
            let mut spec = EventSpec::new(EventType::ModelResponse);
            spec.payload = json!({ "source_agent": "aider" });
            push_event(self, &sid, ctx, state, out, spec);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_chunk;

    #[test]
    fn parses_aider_properties_usage() {
        let log = r#"{"session_id":"ai-1","event":"message_send","timestamp":"2026-12-30T12:00:00Z","properties":{"model":"gpt-4.1","prompt_tokens":500,"completion_tokens":150,"cache_read_tokens":200,"cache_write_tokens":50}}"#;
        let line = format!("{log}\n");
        let mut st = AdapterState {
            salt: "s".into(),
            ..Default::default()
        };
        let mut out = Output::default();
        parse_chunk(
            &AiderAdapter,
            line.as_bytes(),
            0,
            "asrc",
            true,
            &mut st,
            &mut out,
        );
        assert_eq!(out.usages.len(), 1);
        let u = &out.usages[0];
        assert_eq!(u.input_uncached, Some(500));
        assert_eq!(u.output_total, Some(150));
        assert_eq!(u.input_cache_read, Some(200));
        assert_eq!(u.input_cache_write, Some(50));
        assert_eq!(u.model.as_deref(), Some("gpt-4.1"));
    }
}
