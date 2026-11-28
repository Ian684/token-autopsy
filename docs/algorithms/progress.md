# Progress-aware analysis (AGENTS.md §6.4)

Code: `crates/analysis/src/progress.rs`. CLI: `token-autopsy progress …`.

## Acceptance spec
A JSON file (`token-autopsy-acceptance/1`) that the user writes. Example:

```json
{
  "schema": "token-autopsy-acceptance/1",
  "task_id": "fix-login",
  "baseline": "git:4af5597",
  "checks": [
    {"check_id": "build", "description": "builds", "weight": 1, "required": true,
     "observe": {"command": "cargo build"},
     "runner": {"argv": ["cargo", "build"], "timeout_s": 600}},
    {"check_id": "tests", "description": "all tests pass", "weight": 3, "required": true,
     "observe": {"command": "cargo test"}, "expected_exit_code": 0}
  ]
}
```

- **Validation:** unknown fields are rejected, weights must be > 0, `check_id`s must be unique, a runner `cwd` must stay inside the repository, and a timeout is required.
- **Frozen:** `version` is a hash of the canonical content and the spec id is `task_id@version`, so an edited file becomes a new version. Results always belong to one version, and curves are never joined across versions.

## Three result streams, never mixed
| Stream | Source | How |
|---|---|---|
| observed | the agent's own runs in a session | Each exec call carries `command_fp = salted hash(whitespace-normalized command)`. A check's `observe.command` is hashed with the same database salt and matched. Pass = the expected exit code if one is set, otherwise "the log did not mark an error". An expected exit code with none logged → **unknown** |
| runner | `token-autopsy progress run SPEC --repo DIR --yes` | Commands are shown first and run only with `--yes`. There is no shell (argv), the environment is cleared except PATH/TEMP/HOME and similar (no API keys), stdin/out/err are null (output is not stored), and a timeout applies; a timeout counts as **unknown** |
| manual | `token-autopsy progress mark SPEC CHECK pass|fail|unknown` | the user's own judgement |

## Measures
- **Bounds:** `lower = passed weight / total`, `upper = (passed + unknown) / total`. With no spec, no percentage is shown, and a stream with no results shows "no results".
- **Regression:** a check that was passing now fails. Progress goes down, and nothing is smoothed.
- **Flaky suspect:** pass → fail → pass on the same check.
- **Accepted at:** the first time every required check passes (all checks if none are required).
- **Tokens to acceptance:** known tokens of the session's requests up to acceptance, plus the count of requests with unknown usage. It is reported only for accepted tasks, because a failed task is not zero cost.
- **R08 progress stall (candidate):** a stretch of at least 2 observations with unchanged bounds, at least 200k known tokens and at least 10 requests. Confidence is medium if edits happened in it and low if none (it may be exploration). It abstains when nothing was observed. Correlation is not causation; proving improvement is the job of experiments (§6.5).

## E4 (synthetic only)
See [benchmarks/results/E4-synthetic.md](../../benchmarks/results/E4-synthetic.md).

## Limitations
- `observe` needs the exact command the agent ran (whitespace-insensitive). A different spelling (e.g. `cargo test -q`) does not match; add it as its own check.
- Logs imported before this version have no `command_fp`; rescan into a fresh database to fill them in.
- Pass/fail from logs relies on the agent tool's error flag or exit code. A test runner that exits 0 on failure would look like a pass.

## Time view (G-06)

Computed per stream from the curve, in milliseconds from the session's first event:

- **Time to first pass:** the first result where any check passed.
- **Time to acceptance:** when every required check first passed at once.
- **Recoveries:** each regression (a check going from pass to fail) is paired with the next pass of the same check; the recovery time is the gap between them. Regressions with no later pass are counted as unrecovered. The median is taken over the known recovery times.

A missing timestamp makes the value unknown (`null`), never 0. A session that never passed has no time to first pass. Failure is not zero cost, so failed sessions are not averaged in as 0.
