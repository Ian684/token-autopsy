# Canonical AIR JSONL and the SDK

Any tool can feed Token Autopsy by writing **AIR v1 JSONL**. Typical producers are another agent's exporter, a script, or a converter built with `crates/sdk`. Token Autopsy never loads third-party code; it only reads these files.

```powershell
token-autopsy scan --agent air --path DIR --allow
```

```powershell
token-autopsy usage --agent air
```

## Format

There is one JSON object per line. Each line is one of:

- **Usage record:** `"kind": "usage"`, or no `kind` and a `request_key`. It follows `schemas/air-v1.usage.schema.json`.
- **Event:** `"kind": "event"`, or no `kind` and an `event_id`. It follows `schemas/air-v1.event.schema.json`, and its `schema_version` must be `air/1` or `air/1.x`.

```json
{"kind":"usage","request_key":"r1","provider":"my_agent","session_id":"s1","timestamp_utc":"2026-11-05T10:00:00Z","model":"m","input_uncached":200,"input_cache_read":1000,"input_cache_write":0,"output_total":80,"reasoning_subset":null,"raw_total":null,"source_mode":"delta","source_ref":{"source_id":"x"}}
{"kind":"event","schema_version":"air/1","event_id":"e1","provider":"my_agent","adapter_version":"my-exporter/1","session_id":"s1","type":"SESSION_START","timestamp_utc":"2026-11-05T10:00:00Z","source_ref":{"source_id":"x"},"provenance":"observed","payload":{}}
```

Accounting rules:

- `null` means unknown, never zero.
- The input parts are mutually exclusive.
- `reasoning_subset` is part of `output_total`.
- Usage is per request (`delta`).

## What the importer does

| Input | Result |
|---|---|
| A valid record | Imported. `source_ref` is replaced with this file and line, and usage gets the `imported_air` flag |
| The same `request_key` again | Counted once (a later snapshot with more output replaces the earlier one, as for other adapters) |
| `schema_version` with another major (e.g. `air/2`) | Skipped and counted as unknown `air_schema:…` |
| An unknown `kind` | Skipped and counted as unknown `air_kind:…` |
| A record that does not match the schema | Counted as a corrupt line |
| `reasoning_subset > output_total` | Kept and flagged `reasoning_exceeds_output`, never fixed |
| `source_mode` cumulative or snapshot | Kept and flagged `air_non_delta_usage` |
| Payload keys such as `text`, `prompt`, `arguments`, `output`, `command`, strings over 200 bytes, or deep nesting | Dropped, and the event is flagged `payload_redacted` |
| Unknown top-level fields | Dropped (they could carry content) |

**Provider names:** records keep `codex` and `claude_code`. Any other provider name is stored as `other`, and the AIR files are filtered with `--agent air`.

The rules are tested on `fixtures/synthetic/air/normal.jsonl` against the hand-computed `fixtures/expected/air_normal.json`. The same golden, re-import, incremental, copy and privacy tests as the built-in adapters cover it.

## SDK (`crates/sdk`)

- `EVENT_SCHEMA` and `USAGE_SCHEMA`: the versioned JSON Schemas.
- `event(...)` and `usage(...)`: constructors with every count unknown.
- `AirWriter`: writes tagged JSONL lines.
- `LogConverter`: the trait to implement, one source line in and AIR records out. `convert` runs it over a file.
- `check(text)`: runs the **real importer** in memory and reports events, usage, corrupt lines and flags, so a producer can test its output without a database.

Example: `crates/sdk/examples/toy_adapter.rs` converts a made-up log where input *includes* cached input. It splits the two only when both are known.

```powershell
cargo run -p token-autopsy-sdk --example toy_adapter -- toy.log > out/toy.air.jsonl
```

`crates/sdk/tests/toy_roundtrip.rs` runs that converter and imports the result into the store. It checks the hand-computed totals, the unknown counts and that a re-import adds nothing.
