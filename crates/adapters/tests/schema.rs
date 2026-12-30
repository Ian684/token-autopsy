//! Every event and usage record produced from the fixtures must validate
//! against the published AIR v1 JSON Schemas, and must survive a JSON
//! round trip unchanged.

use std::path::{Path, PathBuf};

use serde_json::Value;
use token_autopsy_adapters::{AdapterState, Output, adapter_for, parse_chunk};
use token_autopsy_air::{Event, Provider, Usage};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn schema(name: &str) -> jsonschema::Validator {
    let s: Value =
        serde_json::from_str(&std::fs::read_to_string(root().join("schemas").join(name)).unwrap())
            .unwrap();
    jsonschema::validator_for(&s).unwrap()
}

fn parse(provider: Provider, rel: &str) -> Output {
    let bytes = std::fs::read(root().join("fixtures/synthetic").join(rel)).unwrap();
    let adapter = adapter_for(provider).unwrap();
    let mut out = Output::default();
    let mut st = AdapterState::default();
    parse_chunk(adapter.as_ref(), &bytes, 0, "src", true, &mut st, &mut out);
    out
}

#[test]
fn fixtures_validate_and_round_trip() {
    let ev_schema = schema("air-v1.event.schema.json");
    let us_schema = schema("air-v1.usage.schema.json");
    let mut checked = (0, 0);
    for (p, rel) in [
        (Provider::Codex, "codex/normal.jsonl"),
        (Provider::Codex, "codex/edge.jsonl"),
        (Provider::ClaudeCode, "claude/normal.jsonl"),
        (Provider::ClaudeCode, "claude/edge.jsonl"),
    ] {
        let out = parse(p, rel);
        for e in &out.events {
            let v = serde_json::to_value(e).unwrap();
            if let Err(err) = ev_schema.validate(&v) {
                panic!("{rel}: event invalid: {err}\n{v}");
            }
            let back: Event = serde_json::from_value(v).unwrap();
            assert_eq!(&back, e);
            checked.0 += 1;
        }
        for u in &out.usages {
            let v = serde_json::to_value(u).unwrap();
            if let Err(err) = us_schema.validate(&v) {
                panic!("{rel}: usage invalid: {err}\n{v}");
            }
            let back: Usage = serde_json::from_value(v).unwrap();
            assert_eq!(&back, u);
            checked.1 += 1;
        }
    }
    assert!(checked.0 >= 28 && checked.1 >= 10, "checked {checked:?}");
}

#[test]
fn schema_rejects_bad_records() {
    let us_schema = schema("air-v1.usage.schema.json");
    let mut v =
        serde_json::to_value(&parse(Provider::Codex, "codex/normal.jsonl").usages[0]).unwrap();
    v["input_uncached"] = Value::from(-1);
    assert!(
        us_schema.validate(&v).is_err(),
        "negative counts must be rejected"
    );
    v["input_uncached"] = Value::Null;
    assert!(
        us_schema.validate(&v).is_ok(),
        "null (unknown) must be allowed"
    );
    v.as_object_mut().unwrap().remove("output_total");
    assert!(
        us_schema.validate(&v).is_err(),
        "missing (not null) fields must be rejected"
    );
}

fn count_record(total: Value, input: u64) -> String {
    let record = serde_json::json!({
        "type": "event_msg",
        "payload": {"type": "token_count", "info": {
            "total_token_usage": total,
            "last_token_usage": {
                "input_tokens": input, "cached_input_tokens": 0,
                "cache_write_input_tokens": 0, "output_tokens": 2,
                "total_tokens": input + 2
            }
        }}
    });
    format!("{record}\n")
}

#[test]
fn incomplete_counters_do_not_merge_distinct_requests_across_chunks() {
    use serde_json::json;
    let adapter = adapter_for(Provider::Codex).unwrap();
    for total in [
        json!({}),
        json!({"total_tokens": "unknown"}),
        json!({"cached_input_tokens": 0}),
    ] {
        let mut state = AdapterState::default();
        let mut out = Output::default();
        let mut offset = 0;
        for input in [10, 20] {
            let line = count_record(total.clone(), input);
            offset += parse_chunk(
                adapter.as_ref(),
                line.as_bytes(),
                offset,
                "src",
                false,
                &mut state,
                &mut out,
            ) as u64;
        }
        assert_eq!(out.diagnostics.duplicate_records, 0, "{total}");
        assert_eq!(out.usages.len(), 2);
        assert_ne!(out.usages[0].request_key, out.usages[1].request_key);
        assert_eq!(
            out.usages.iter().map(|u| u.raw_total).collect::<Vec<_>>(),
            [Some(12), Some(22)]
        );
        assert!(out.usages.iter().all(|u| {
            u.quality_flags
                .iter()
                .any(|f| f == "no_cumulative_fingerprint")
        }));
    }
}

#[test]
fn valid_repeated_counters_still_deduplicate() {
    use serde_json::json;
    for total in [
        json!({"total_tokens":12}),
        json!({"input_tokens":10,"output_tokens":2}),
    ] {
        let line = count_record(total, 10);
        let adapter = adapter_for(Provider::Codex).unwrap();
        let mut out = Output::default();
        parse_chunk(
            adapter.as_ref(),
            line.repeat(2).as_bytes(),
            0,
            "src",
            true,
            &mut AdapterState::default(),
            &mut out,
        );
        assert_eq!(out.diagnostics.duplicate_records, 1);
        assert_eq!(out.usages.len(), 1);
        assert_eq!(out.usages[0].raw_total, Some(12));
    }
}

#[test]
fn new_adapters_validate_against_air_v1_schemas() {
    use token_autopsy_adapters::adapter_for_agent;
    let ev_schema = schema("air-v1.event.schema.json");
    let us_schema = schema("air-v1.usage.schema.json");
    let samples = [
        (
            "gemini",
            concat!(
                r#"{"sessionId":"gs1","type":"user","timestamp":"2026-12-30T10:00:00Z","content":"secret"}"#,
                "\n",
                r#"{"sessionId":"gs1","id":"r1","type":"gemini","model":"gemini-2.5-pro","timestamp":"2026-12-30T10:00:02Z","usageMetadata":{"promptTokenCount":1000,"cachedContentTokenCount":600,"candidatesTokenCount":200,"thoughtsTokenCount":50,"totalTokenCount":1200}}"#,
                "\n"
            ),
        ),
        (
            "opencode",
            concat!(
                r#"{"sessionID":"oc1","id":"m1","role":"assistant","modelID":"claude-sonnet-4","timestamp":"2026-12-30T11:00:00Z","tokens":{"input":300,"output":120,"reasoning":40,"cache":{"read":900,"write":100}}}"#,
                "\n"
            ),
        ),
        (
            "aider",
            concat!(
                r#"{"session_id":"ai1","event":"message_send","timestamp":"2026-12-30T12:00:00Z","properties":{"model":"gpt-4.1","prompt_tokens":500,"completion_tokens":150,"cache_read_tokens":200,"cache_write_tokens":50}}"#,
                "\n"
            ),
        ),
    ];
    for (agent, bytes) in samples {
        let adapter = adapter_for_agent(agent).expect("adapter registered");
        let mut out = Output::default();
        let mut st = AdapterState {
            salt: "schema-test".into(),
            ..Default::default()
        };
        parse_chunk(
            adapter.as_ref(),
            bytes.as_bytes(),
            0,
            "src",
            true,
            &mut st,
            &mut out,
        );
        assert!(!out.usages.is_empty(), "{agent} should emit usage");
        for e in &out.events {
            let v = serde_json::to_value(e).unwrap();
            if let Err(err) = ev_schema.validate(&v) {
                panic!("{agent}: event invalid: {err}\n{v}");
            }
        }
        for u in &out.usages {
            let v = serde_json::to_value(u).unwrap();
            if let Err(err) = us_schema.validate(&v) {
                panic!("{agent}: usage invalid: {err}\n{v}");
            }
        }
    }
}
