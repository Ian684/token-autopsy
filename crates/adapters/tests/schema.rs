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
