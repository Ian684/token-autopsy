# Token attribution tree (AGENTS.md §6.1)

Code: `crates/analysis/src/lib.rs`. Rendering: `crates/analysis/src/flamegraph.rs`.

## Unit
The only additive quantity is the **known, mutually exclusive usage of one model request** (`Usage`), for a chosen metric: total, input, uncached input, cache read, cache write or output. Reasoning is a subset of output and cannot be selected as a separate additive width.

## Tree
`root → session → turn → [subagent] → request`. Every request has exactly one parent, so a request is never counted twice, no matter how many tools it called.

| Level | Source | Provenance |
|---|---|---|
| session | Codex `session_meta.id`; Claude `sessionId` | observed |
| turn | Codex `event_msg/task_started.turn_id`; Claude: the `uuid` of the latest main-thread user prompt line (not a tool result) | Codex observed; Claude inferred from line order |
| subagent | Claude `isSidechain` + `agentId` | observed |
| request | Codex cumulative-total fingerprint; Claude `message.id + requestId` | observed (see ADR-0006) |

A request whose turn is not known goes under an explicit `(unattributed)` frame, drawn dashed and grey. It is never spread over turns by guessing, and no weights are used yet. Weighted attribution (`w_i ≥ 0, Σw_i ≤ 1`, remainder → Unknown, marked inferred) is reserved for later evidence-backed cases.

## Invariants (tested)
1. `value = self_value + Σ children.value` at every node.
2. `root.value` = the direct sum of the metric over all requests in the filter.
3. `root.unknown_requests` = the number of requests whose metric is unknown. These have zero width and are reported, never drawn as 0-valued truth.
4. `root.requests` = the number of requests.

`reconcile()` checks all four. The CLI refuses to print a chart if any check fails. Property test: 200 random seeds × 6 metrics (`conservation_holds_for_random_inputs_and_every_metric`).

## Not included (by design)
- Tool-output size estimates (potential context contribution) are not provider accounting, so they are never added to the tree's width.
- Wall time (interval union for parallel tools) comes later, with the timeline.
- Interactive zoom belongs to the Web Studio. The CLI SVG is a static export with `<title>` tooltips and a text-table alternative (`--format text`).
