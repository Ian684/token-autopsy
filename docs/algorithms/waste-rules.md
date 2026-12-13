# Waste rules R01–R06 (rule version 0.3)

Code: `crates/analysis/src/diagnose.rs`. Fingerprints: `crates/adapters/src/fingerprint.rs`. Spec: AGENTS.md §6.2–6.3.

## What the rules can see
Adapters store **salted fingerprints only**: `sha256(per-database random salt ‖ kind ‖ normalized material)`. No arguments or outputs are stored.

| Fingerprint | Material (normalized before hashing) |
|---|---|
| `target_fp` | read: path + offset + limit · exec: whitespace-collapsed command + folder fingerprint (the call's own `workdir` when given, else the session cwd) · search/other: tool name + key-sorted input + cwd |
| `path_fp` | path: separators unified; Windows drive paths lower-cased |
| `edit_fp` / `reverse_edit_fp` | path + (old, new) pairs, and the same pairs reversed: an undo matches the original's reverse |
| `content_fp` | path + full written content (Write) |
| `result_fp` | output with volatile parts removed (wall time, durations, timestamps, timing/session fields in JSON) + exit code + image count + a digest of the image data (so a regenerated image is a different result) |
| `error_sig` | the error line (last exception line for Python tracebacks, else the first error-like line, skipping wrapper banners such as `Script error:` or `Exit code 1`): directories dropped but file names kept, numbers and hex replaced except `line N`, error codes such as `E0425` kept |
| `may_write`, `mentions` | exec only: whether the command may change files (scripts, redirection, file cmdlets, `sed -i`, package installs, …; deliberately broad) and salted fingerprints of the file names it mentions. Edits made through shell commands are otherwise invisible |
| `truncated`, `original_tokens`, `plain_read` | results: the harness truncation marker and the original size it states. exec calls: the command only prints whole files |
| `exit1_ok` | exec only: the command is a search (`rg`, `grep`, `findstr`) whose exit code 1 means "no match", so it is not counted as a failure |

`error_class` (rust, python, assertion, test_failure, syntax, not_found, permission, timeout, other) is a coarse regex label and is stored in clear text. All regexes use the `regex` crate, which is linear-time, so there is no ReDoS risk.

## Rules

| Rule | Fires when | State checks (each can be switched off for E5) | Confidence |
|---|---|---|---|
| R01 repeated read | ≥3 reads with the same `target_fp`, within 30 min and 100 events | same context epoch (no compaction between), no write to that path (an edit tool, or a may-write shell command that names the file; any may-write shell command when the result is not fingerprinted), identical `result_fp` | high when all results are fingerprinted; medium when recorded results lack fingerprints; capped at medium when a user message is in between |
| R02 repeated command/search | ≥3 successful exec/search calls with the same `target_fp` | same epoch, **no write to any file** (edit tools or may-write shell commands), identical `result_fp` | as R01. Spaced runs (≥60 s gaps) with nothing between are treated as possible polling → low |
| R03 failure loop | ≥3 failures of the same command with the same `error_sig`, each pair separated by ≥1 edit/write and at most 30 min apart, in one context epoch, no success in between | `error_sig` must exist, otherwise the rule abstains | high; medium when a user message is in between |
| R04 oscillation | an edit whose `edit_fp` equals an earlier edit's `reverse_edit_fp`, or a write returning a path to an earlier `content_fp` after another change | — | high for ≥2 undos, medium for 1, low when a user message is between change and undo |
| R05 context growth | ≥5 main-thread requests in one epoch (same model, no compaction), peak input ≥150k tokens and ≥2× the first | epoch | **always low**: candidate only, because the prompt cannot be split into parts |
| R06 failure storm | ≥3 consecutive failures in one window and context epoch of one tool with the same `error_sig`, each sent after the previous failure came back (a parallel batch is not a retry), with no edit/write between | — | high if it never recovered; medium if a later success; low if it later succeeded after increasing gaps (backoff) |
| R09 oversized tool output | the agent's harness cut a tool output short (Codex "truncated output (original token count: N)", Claude Code "Output too large (N KB)"), the shown part is ≥ about 4k tokens, and the original is ≥2× the shown part | none: per call | medium; low when the command only printed whole files (`Get-Content`, `cat`, `type`), since the agent may have chosen to read them |
| R06 (non-consecutive form) | the same command, in the same folder, fails ≥3 times with the same `error_sig` in one context epoch, within 30 min, each attempt sent after the previous failure came back, while other commands succeed in between | no edit or may-write shell command between; a compaction or a success of the same command ends the run | high; medium with a user message between; low when every gap is ≥60 s (may be waiting for a server or job) |

### Dispatch and completion order (0.3)

R01 and R02 use the first recorded result in a matching group as their baseline.
If A, B and C start before any result and B completes first, B supplies that
baseline. A and C are excluded, even if their results arrive later. Two
subsequent calls are needed to meet the default threshold of three. A group
with no recorded results is skipped. Event order cannot establish whether the
agent actually saw a result. Delayed or incomplete logs may hide repeats.

Both forms of R06 reset after compaction. The default window includes up to
30 minutes and 100 event positions. Missing timestamps leave the event bound
in force. Before a group reaches the threshold, only expired attempts drop
out. For example, failures at 0, 1795, 1805 and 1815 seconds produce one
finding for the last three attempts. Once a qualifying group expires it
closes as a unit, keeping its evidence out of the next finding.

For R01 and R02 the baseline call is excluded from impact. Impact is `result bytes / 4` of the *redundant* calls, labelled as an estimate of context added, never a saving. The summary unions redundant events across findings, so overlapping findings (e.g. R03 and R06) are not added twice.

The CLI hides low-confidence findings by default (`--min-confidence low` shows them) and says how many it hid. Findings can be labelled locally (`--mark ID=accept|reject|ignore`). Labels never leave the database.

## Evaluation
Synthetic E2/E5: [benchmarks/results/E2-E5-synthetic.md](../../benchmarks/results/E2-E5-synthetic.md). Real-data precision is measured by labelling under [docs/research/labeling-rubric.md](../research/labeling-rubric.md). The first labelled sample (30 findings, rule version 0.1, 5/30 accepted) and the 0.2 fixes it led to are in [docs/research/LABELS-2026-11-29.md](../research/LABELS-2026-11-29.md).
