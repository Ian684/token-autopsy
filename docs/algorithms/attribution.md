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

## Primary categories (G-05)

Code: `crates/analysis/src/category.rs`. CLI: `token-autopsy usage --by-category`. API: `GET /api/v1/attribution`. Web: the Token Profiler page.

Every request gets exactly one primary category, so the category totals add up to the filter's total, both known tokens and unknown requests (tested). A request can also carry secondary labels, which overlap and are only for search.

- **Linking calls to requests:** a request's tool calls are the TOOL_CALL events between its timestamp and the session's next request. This is inferred from order.
- **Precedence:** suspected_redundant (all calls are redundant per a waste finding) > recovery (the previous tool result failed) > verification (a test/build/lint command) > implementation (an edit or write) > exploration (reads, searches, other commands) > overhead (no call, or only plan/poll tools). A request with no timestamp, or in a session with no events, is unknown.
- **Command kinds:** `cmd_kind` is a coarse kind (test/build/lint/install/vcs/other) computed at import from well-known tool names; the command text itself is still not stored. Data imported before `cmd_kind` existed counts shell commands as exploration until it is re-imported (`data rebuild`).
- **Limits:** shares describe where known tokens went. They are not savings, and a category is a heuristic label, not ground truth.

## Cost and time measures (G-15)

The flame graph can use two non-token measures. Both are per request and additive, so the tree is still checked for conservation.

- **Cost:** the list-price estimate of each request in micro-USD, rounded per request. Requests that cannot be priced are unknown and have no width.
- **Active time (inferred):** the time from a request to the next request of the same session, capped at 5 minutes; longer gaps count as idle. The last request of a session and untimed requests are unknown. This is an inference from timestamps, not a measured duration.

## Task level (P3-05)

Logs carry no stable task identity: a Codex `task_started` is a turn, not a task. So tasks are defined by the user, who links sessions to a task ID with `token-autopsy task link TASK --session ID`, typically an acceptance spec's `task_id`.

With `group=task`, the tree becomes root → task → session → turn → [subagent] → request. Sessions without a link go under an explicit `(no task)` frame. Frames are only regrouped, so the conservation checks still hold.
