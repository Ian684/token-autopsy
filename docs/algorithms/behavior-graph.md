# Behaviour graph and state cycles (AGENTS.md §6.2)

Code: `crates/analysis/src/graph.rs` (petgraph). CLI: `token-autopsy graph [--session ID] [--format text|json|dot]`.

## Graph
| Node | Created when | Label (no content) |
|---|---|---|
| tool call | every TOOL_CALL | tool name, class, ✗ if it failed |
| request | first tool call of a model request (Claude `requestId`) | short hash of the request ID |
| file version | file first seen (v0 = unknown earlier state), then once per **successful** edit/write | short salted path fingerprint + version |
| error cluster | first failure with a given salted error signature | coarse error class |
| user message / compaction | USER_REQUEST / COMPACTION events | — |

| Edge | Provenance | Meaning |
|---|---|---|
| request_tool | observed | the request issued the call |
| read | observed | the call read (or edited) that file version |
| write | observed | the successful call produced that version |
| produced_error | observed | the result's error signature belongs to that cluster |
| temporal | observed | log order of calls, prompts and compactions |
| inferred_dependency | inferred | the call read a version that an earlier call wrote |
| retry_of | inferred | same salted target fingerprint as an earlier call |

Every edge lists the event IDs it rests on. A test checks that every evidence ID exists, that there is exactly one node per tool call, and that node IDs are unique, on all 42 scenarios. Labels and IDs contain no paths, commands or output, and the test checks the DOT and JSON for leaks.

## State cycles
- **Per-file content state** is a stack of edit fingerprints. An edit equal to the reverse of the top of the stack pops it, as an exact undo. A full write replaces the stack with the content fingerprint.
- **An observation** is taken after every successful edit/write and every exec result. The state is (hash of all per-file states, last command outcome), where the outcome is ok, an error signature, or unknown.
- **The transition graph** links consecutive observations. Its strongly connected components with ≥2 states are **state cycles**: the session returned to a state it had already been in.
  - The components come from Kosaraju's algorithm, chosen because its DFS is iterative. Tarjan's recursive DFS overflowed the stack on a 20,000-state test chain.
  - All transitions come from one time-ordered sequence, so every reported cycle is a real revisit in time.

A cycle is a candidate for review, not a waste verdict. It differs from R03: a failure loop with *different* edits each time never revisits a state, so it shows up in R03, not here. A ping-pong edit (x→y→x→y) shows up in both R04 and here.

## Measured
- 42 synthetic scenarios: undo ping-pong (edits and writes) → 1 cycle each; progressive edits and failure loops → 0. Dependency, retry and error-cluster counts are checked against hand counts.
- 20,000 synthetic calls build in about 4 s in a debug build (`large_session_builds_in_linear_time`).
- Real logs: 259 sessions and 16,562 tool calls build in 0.3 s in release, with 576 inferred dependencies and 30 state cycles in 18 sessions. These are unlabelled, so their correctness is unknown.

## Limitations
- Files changed by shell commands are invisible. Only edit/write tools create versions, which affects Codex most, since it edits mostly through exec.
- An edit whose result was never logged is not applied.
- Only an exact undo pops the stack. A partial or reformatted revert counts as a new state.
- No Web UI view yet (Phase 5). DOT output can be rendered with Graphviz.
