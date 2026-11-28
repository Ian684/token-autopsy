# Optimizer (AGENTS.md §6.5 StrategyPatch, §6.6)

Code: `crates/experiment/src/optimize.rs`. CLI: `token-autopsy optimize …`, `token-autopsy benchmark pareto`. Web: Optimization Lab.

## Candidates come from local rules only

No model and no API are involved. Each waste rule that fired in the analysed sessions maps to one bounded instruction change:

| Rule | Strategy | Appended instruction (short) |
|---|---|---|
| R01 | `read_once` | read a file once per task; re-read only after a change or reset |
| R02 | `no_identical_reruns` | don't rerun an identical command without a change in between |
| R03 | `rediagnose_after_repeat_error` | after the same error twice, re-diagnose before the next edit |
| R04 | `no_oscillation` | don't reapply a reverted change without new evidence |
| R05 | `limit_tool_output` | search and page instead of printing whole files and logs |
| R06 | `check_before_retry` | check prerequisites after two identical tool failures |
| R08 | `verify_in_small_steps` | run the relevant acceptance check after each step |
| R07 | `remove_exact_duplicates` | remove exact duplicate lines (from the Prompt Doctor audit) |

A template is skipped when the file already contains the same instruction. Appended lines go under one heading: `## Efficiency (proposed by Token Autopsy)`.

## StrategyPatch

Every patch records:

- the original file's SHA-256;
- explicit operations: `append` lines, or `remove_line` (line number plus the exact expected text);
- a diff;
- the rationale (how many findings, how many of them high confidence) and the IDs of the findings behind it;
- what it must not change: safety/security, secrets, permissions, privacy, tests/acceptance, the user's requirements;
- the rollback method;
- the expected effect, worded as a hypothesis.

`validate` refuses a patch when:

- the file changed since planning (hash mismatch);
- a removed line no longer matches its expected text;
- a removed line is **protected**, i.e. it mentions security, secrets, passwords, credentials, privacy, permissions, authorization, safety, tokens, tests, acceptance, verification or licences (English and Chinese keywords);
- a removed line is not an exact duplicate whose other copy stays, since removing it could lose a rule;
- appended text contains weakening phrases ("skip tests", "bypass", "--no-verify", "跳過測試", …) or is multi-line or longer than 400 bytes.

## Search and Pareto

- **Estimated search (planning).** A constrained grid covers every combination of at most `k` candidates (k ≤ 3, at most 64 candidates). Each combination has two estimates:
  - *affected context*: the union of the redundant events' result sizes (bytes / 4) per patch, summed across patches. That sum is an upper estimate.
  - *instruction size change*: estimated tokens added or removed.

  The Pareto front maximizes affected context and minimizes added size. **These are estimates, not savings.**
- **Measured Pareto (after experiments).** `benchmark pareto` takes the arms of stored Arena batches and keeps those not dominated on success rate (higher is better), median known tokens, median wall time, and cost (only when every arm has a cost). An unknown value never dominates.

## Preview / apply / rollback

- `optimize plan` is a dry run and changes nothing.
- `optimize apply --out COPY` writes a new file and leaves the original untouched.
- `optimize apply --in-place` keeps `FILE.token-autopsy-orig` plus a marker holding the hash of the applied text.
- `optimize rollback` restores the original **only if the file still has that hash**, so it never overwrites edits made after the apply.
- The Web page only previews; it never writes files.

## Verification

`optimize experiment --patch ID --spec SPEC --baseline COMMIT --out-dir DIR` writes an Arena experiment folder:

- `baseline-FILE` and `candidate-FILE`;
- the spec and `patch.json`;
- a manifest with 10 interleaved repeats and a pre-registered 5-point margin.

The user registers the manifest, runs both arms by hand with their own agent, and imports the sessions (`benchmark import`). The Optimization Lab shows each candidate's status from batches named `opt-<patch_id>`:

- not tested;
- tested, with the batch's Arena verdict.

A candidate is only an improvement when that verdict is `verified_improvement`.

## Limits

- Templates are generic English sentences. Whether they change agent behaviour is exactly what the experiment has to show.
- Affected-context estimates come from tool-result sizes, not from provider accounting.
