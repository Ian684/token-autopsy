# Observed log formats (2026-11-27)

Method: schema-only probes over the user's most recent local logs, with the user's permission. Codex: 10 files, ~12k lines. Claude Code: 12 files, ~20k lines. Only key paths, value types and **counts** of numeric relations were printed. No values, prompts or paths were copied into this repo. The probe scripts are not committed.

Privacy lesson: the first probe printed dict keys as part of key paths, and some keys are user-authored text (`toolUseResult.answers.<question>`). Adapters and probes must treat object keys under tool results as **content**, not schema.

These formats are **not a stable API**. Each adapter records `adapter_version` and flags fields it did not find.

## Codex CLI (`$CODEX_HOME/sessions`, default `~/.codex/sessions`, `**/*.jsonl`)

Top-level `type`: `session_meta`, `turn_context`, `response_item`, `event_msg`, `token_usage_record`, `compacted`, `world_state`.

Usage carriers:
- `event_msg` + `payload.type == "token_count"`: `payload.info` can be `null`. When present it has `last_token_usage` (per request) and `total_token_usage` (cumulative per session). Both have `input_tokens, cached_input_tokens, cache_write_input_tokens, output_tokens, reasoning_output_tokens, total_tokens`. `info.last_usage_includes_reasoning` is sometimes present.
- `token_usage_record`: `response_id, turn_id, root_turn_id, session_id, thread_id, usage, turn_token_usage, thread_token_usage`. Newer versions only.

Relations checked (counts across 2201 `token_count` events):

| Relation | Holds | Fails | Consequence |
|---|---|---|---|
| `cached_input_tokens <= input_tokens` | 2201 | 0 | input **includes** cached → `uncached = input - cached` |
| `total == input + output` | 2195 | 6 | reasoning is **not** added to the total; mismatches are flagged `raw_total_mismatch` |
| `reasoning <= output` | 2201 | 0 | reasoning is a **subset** of output |
| `total(n) - total(n-1) == last(n)` | 2184 | 0 | cumulative and delta agree |
| cumulative total unchanged between events | 10 | – | **duplicate emission**: summing `last` naively double-counts |
| `cache_write_input_tokens > 0` | 0 | 2201 | field exists but was always 0 in this sample |

Adapter rule (ADR-0006): the canonical usage source is `token_count`. The request key is `session_id` + a fingerprint of the cumulative `total_token_usage`, so repeated emissions and copied files deduplicate. A missing field stays `None` (unknown).

### Update after the E1 cross-check (ADR-0010)
- File layout: 316 Codex logs in total. 281 are **`.jsonl.zst`** (zstd-compressed, mostly older sessions), and some live under **`archived_sessions/`**, not `sessions/`.
- `token_usage_record` normally comes **immediately before** the `token_count` of the same request, with identical values (4,241 pairs). 17 records had no following count: record-only requests with zero reasoning, which Codex's cumulative total does not include.
- In 442 records, `thread_id`/`session_id` differ from the file's `session_meta.id` (subagent threads report their root session). Pairing is by values and position, not by session ID.

## Claude Code (`~/.claude/projects/<project>/*.jsonl`)

Top-level `type` includes `user`, `assistant`, `system`, `attachment`, `file-history-*` and several UI/bookkeeping kinds. Unknown kinds are counted, not failed.

Usage: `assistant` lines → `message.usage { input_tokens, cache_read_input_tokens, cache_creation_input_tokens, cache_creation{ephemeral_5m,ephemeral_1h}, output_tokens, output_tokens_details.thinking_tokens, iterations[] }`, keyed by `message.id` + top-level `requestId`.

| Relation | Holds | Fails | Consequence |
|---|---|---|---|
| same `(message.id, requestId)` on several lines with identical usage | 2997 | – | one line per content block → **must dedupe** |
| same key with *different* usage | – | 1 | stream update → keep the larger `output_tokens` and flag `dedup_updated` |
| `ephemeral_5m + ephemeral_1h == cache_creation_input_tokens` | 4990 | 1 | write split is informational only |
| `thinking_tokens <= output_tokens` | 4973 | 0 | thinking is a **subset** of output |
| `requestId` present | 4987 | 4 | missing → key on `message.id` only, flagged |
| `isSidechain == true` | 39 | – | subagent turns are in the same session file; `agentId` identifies them |

`input_tokens` is treated as **uncached** input, with cache read and write as separate components. This follows Anthropic's prompt-caching documentation and is consistent with `iterations[]` sums (4972/4973). It is still ASSUMED until it is cross-checked against ccusage (task P2-E1).

## Codex subagent threads (checked 2026-11-28, aggregates only)

- 37 `session_meta` records were found; 33 carry `payload.parent_thread_id`, a 36-character UUID.
- On those 33 threads, `payload.id` differs from `payload.session_id`, and `parent_thread_id` equals `session_id` in 33 of 33 cases.
- `thread_source` is `guardian_review` on all 33, `user` on 3 and `chatgpt_handoff` on 1.
- Other keys next to the parent field: `multi_agent_version`, `history_mode`, and `subagent_history_start_ordinal` (on 30 of the 33).

The adapter keys sessions by `id` and records `parent_thread_id` as an observed `parent_session_id`. Only key paths, counts and value lengths were read; no values were stored.
