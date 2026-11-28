# Agent Arena: experiments (AGENTS.md §6.5)

Code: `crates/experiment`. CLI: `token-autopsy benchmark …`. Decision: ADR-0019.

## Manifest (`token-autopsy-experiment/1`)

```json
{
  "schema": "token-autopsy-experiment/1",
  "experiment_id": "arena-demo",
  "hypothesis": "…",
  "task": {"task_id": "arena-demo", "baseline": "<commit or tree hash>", "acceptance": "spec.json"},
  "agent": {"name": "claude-code", "model": "…", "version": "…"},
  "environment": {"tools_permissions": "…", "machine": "…", "dependency_lock": "…", "network": "…", "cache": "…"},
  "arms": [{"arm_id": "A", "role": "baseline", "strategy": "…"},
           {"arm_id": "B", "role": "candidate", "strategy": "…", "patch": "optional/file"}],
  "repeats": 12, "seed": 7, "order": "interleaved",
  "limits": {"max_tokens_per_run": 400000, "max_wall_s_per_run": null, "max_total_tokens": 20000000},
  "quality_gate": {"non_inferiority_margin": 0.05, "pre_registered": true, "min_runs_per_arm": 10},
  "replay": {"provider": "claude_code", "traces": {"A": ["traces/A-01.jsonl", "…"], "B": ["…"]}}
}
```

Validation rules:

- Unknown fields are errors.
- There are 2–8 arms, with exactly one baseline.
- `repeats` is in 1..1000.
- Limits are > 0 when set.
- In `replay`, every arm lists exactly `repeats` distinct traces.
- The acceptance spec's `task_id` must equal the manifest's.

All input paths are relative to the manifest. After symlinks are resolved they must stay inside its folder.

**Manifest ID**: `experiment_id@` + a hash of the manifest, the spec version and the SHA-256 digest of every input file.

## Schedule

A SplitMix64 generator seeded by `seed` drives the schedule.

- `interleaved` (the default): each round runs every arm once, in shuffled order. Time trends therefore hit both arms equally.
- `random`: the whole list of runs is shuffled.

## Replay runner

For each scheduled run:

1. Ingest the run's trace into a **new in-memory store**. No history from other sessions is mixed in.
2. Sort usage by time. Walk the requests until a limit is reached:
   - `max_tokens_per_run` triggers at the first request whose running known total reaches the limit. That request is still counted, and the note says the run *may exceed* the limit. This is the only boundary a real runner could observe too.
   - `max_wall_s_per_run` triggers at start + limit.
   - Results and usage after the stop point are ignored.
3. Match the acceptance checks against the agent's own command runs (`observe`, salted command fingerprint), as in Progress.
4. Set the status:

   | Status | Meaning |
   |---|---|
   | `succeeded` | Every required check passed at the end. |
   | `failed` | A required check's last result was a failure. |
   | `unverified` | Nothing failed, but some required check was never seen. |
   | `censored` | A limit stopped the run before acceptance. |
   | `cancelled` | The run never ran: the batch was cancelled or `max_total_tokens` was used up. |
   | `error` | The input could not be read. |

Each run stores only sanitized numbers:

- known tokens, requests and unknown requests;
- tokens-to-acceptance (successes only);
- wall time;
- regressions;
- final progress bounds;
- cost, only when every request was priced, otherwise N/A;
- the input digest.

Nothing from the trace's content is stored.

## Comparison (baseline vs candidate)

- **Success rate** = successes / all scheduled runs, so cancelled, censored and failed runs count as non-successes. It comes with a Wilson 95% interval.
- **Known tokens per run** (all runs that ran) and **wall time** are reported as median with IQR (R type 7 quantiles). **Tokens-to-acceptance** covers successful runs only and always shows its n.
- **Δ** = median(candidate) − median(baseline). Its 95% CI is a percentile bootstrap: 2,000 resamples, seeded by the manifest seed. The CI is only computed when both arms have ≥ `min_runs_per_arm` runs; otherwise the comparison is **exploratory**.
- **Quality maintained** = candidate success rate ≥ baseline − margin, and candidate regressions per run ≤ baseline's.
- **Savings ratio** `1 − median(candidate)/median(baseline)` is shown only when quality is maintained, the data are comparable and the baseline is > 0.
- **Comparable**: arms from the same batch always are. Arms from different batches must share the spec version, task, baseline, agent/model/version and runner. Such a comparison also carries a note that the runs were not interleaved.

Verdicts, checked in this order:

| Verdict | When |
|---|---|
| `not_comparable` | the comparability rules fail |
| `quality_not_maintained` | the quality gate fails (no savings figure) |
| `observed_trend` | exploratory sample, **or a replay runner**, or a gate that was not pre-registered |
| `candidate_uses_more` | the CI lies entirely above 0 |
| `no_difference_detected` | the CI contains 0 |
| `verified_improvement` | live runner, pre-registered gate, enough runs, CI entirely below 0 |

A replay can only report `observed_trend`, because the traces themselves decide the outcome. This tests the measuring machinery, not whether a strategy works.

## Manual live import (v1.1 core path, ADR-0020)

Token Autopsy never starts a model. To test a strategy for real:

1. **Register the manifest first:** `token-autopsy benchmark register manifest.json`. This stores the frozen manifest with a timestamp. The quality gate only counts as pre-registered when the manifest was registered before the first imported run started.
2. **Run your own agent CLI by hand**, once per planned run. Use a clean checkout of the baseline for every run, and follow the manifest's order (interleaved).
3. **Scan the logs** (`token-autopsy scan …`), then import a runs file:

```json
{"schema": "token-autopsy-runs/1", "manifest": "manifest.json",
 "runs": [{"arm_id": "A", "session_id": "…"}, {"arm_id": "B", "session_id": "…"}]}
```

`token-autopsy benchmark import runs.json` measures each session from the database with the replay pipeline: observed acceptance, limits at request boundaries, censoring. It stores a `live` batch.

A run can instead name a `trace` file inside the runs file's folder. This needs `provider` and works from the CLI only.

Rules for an import:

- Planned runs that were not imported are stored as `cancelled` and stay in the success-rate denominator.
- A run's arm must exist in the manifest, and no arm may have more runs than `repeats`.
- A session or trace may not appear twice.
- The batch metadata records:
  - `registered_before_runs`;
  - an order note when the arms were run in blocks (all A runs, then all B runs) instead of interleaved;
  - the digest of the runs file.

  The comparison shows these as caveats, and it drops pre-registration when registration came after the runs.

Only a live batch with a verified pre-registration, at least `min_runs_per_arm` runs per arm and a CI entirely below zero can reach `verified_improvement`.

**Web page.** The Agent Arena page lists registered manifests with a plan preview. It can:

- start a free replay, which re-reads and re-digests the registered files and refuses if any input changed;
- import runs as `ARM SESSION_ID` lines.

The browser never sends or receives file paths, and import is disabled on demo data.
## Synthetic demo

`fixtures/synthetic/arena` contains a manifest, a spec and 24 traces, generated by `cargo run -p token-autopsy-bench -- --export-arena` (seed 2026). Arm A re-reads files and needs more attempts. Arm B reads once. Both arms fail some runs, and one A run hits the per-run token limit. **The difference was written into the generator**, so the numbers in `benchmarks/results/E6-replay-synthetic.md` show only that the pipeline measures what was recorded.

## Optional automated live runner (P7-09)

`token-autopsy benchmark live MANIFEST --task-repo DIR --workdir DIR [--timeout-s 1800] [--max-runs N] --yes -- AGENT ARGS…`

It is off by default. Without `--yes` it only prints the plan: the argv, the prompt, the runs in schedule order, the limits, the environment policy and how to cancel. It is never run by the development Agent; its tests use a fake agent (`crates/experiment/tests/live_fake_agent.rs`).

For every planned run, in the manifest's seeded order:
1. **Workspace.** A fresh copy of `--task-repo` under `--workdir` (regular files only: symlinks and `.git` are skipped, 200 MiB cap). The arm's `patch` file is added as `AGENTS.md` and `CLAUDE.md`. An existing workspace is an error, never reused.
2. **Agent.** It starts from the given argv with the prompt as the last argument, with no shell. The cwd is the workspace and stdin/stdout/stderr are discarded, so no output is stored. The environment is cleared down to an allowlist (PATH, HOME, temp and locale variables; see `ENV_ALLOWLIST`), so API keys, tokens and cloud credentials are not passed on. The agent CLI still uses its own login under your home folder.
3. **Limits.** The wall-clock limit kills the run (`timed_out`). Creating `STOP` in the work folder kills the current run (`cancelled`), and later runs are not started. Token limits can't be enforced inside a model call. They apply at import, at request boundaries, as for manual runs.
4. **Afterwards.** It imports new lines from the folders you already allowed with `scan`. It matches each workspace to the one session whose project fingerprint is that workspace path, and writes `live-runs.json` next to the manifest. Unmatched or ambiguous runs are listed and left out, so they import as cancelled. `benchmark import live-runs.json` then measures them like manual runs.

Limits of the isolation:
- A copied folder is **not a sandbox**. The agent runs with your user's permissions and its own tool settings, and may use the network.
- Run it only on task repositories you trust, with agent permission settings you accept for unattended use.

## Not built yet
- Starting runs or importing batches from the Web page.
- StrategyPatch application (Phase 8).
