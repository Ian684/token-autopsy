# token-autopsy

English | [繁體中文](README.zh-TW.md)

**Find out where your AI coding agent's tokens went, and whether they bought any progress.**

[![ci](https://github.com/Ian684/token-autopsy/actions/workflows/ci.yml/badge.svg)](https://github.com/Ian684/token-autopsy/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/token-autopsy.svg)](https://crates.io/crates/token-autopsy)

```sh
cargo install token-autopsy       # or a binary from Releases (Linux, macOS, Windows)
token-autopsy demo                # synthetic data: reads none of your files
token-autopsy dashboard --demo    # the Web Studio, in your browser
```

![Demo: profiler, waste findings, behavior graph, arena and share card (synthetic data)](docs/images/demo.gif)

**[Try the online demo](https://ian684.github.io/token-autopsy/)**: the Web Studio on synthetic data, read-only, nothing to install.

## In 30 seconds

- **Problem.** Claude Code and Codex spend hundreds of thousands of tokens on a single task. Their logs do not say which tokens were wasted, or what progress they bought.
- **What it does.** It reads the local session logs and shows:
  - a token flame graph that always adds up;
  - waste findings with evidence and counter-evidence;
  - progress against your own frozen tests;
  - A/B experiments for instruction changes.
- **The hard parts.**
  - **Accounting:** providers report overlapping fields (cache reads, reasoning as a subset of output, cumulative counters), and the totals still have to add up.
  - **Waste rules:** a repeat only counts when nothing changed in between, which the rules check with salted fingerprints. No prompt or tool output is stored.
  - **Experiments:** a result is never called an improvement without enough runs, a pre-registered quality gate and passing acceptance.
- **How it was checked.** On the author's real logs (below), on 42 synthetic scenarios, with golden fixtures, and in CI on three OSes.
- **Built with** Rust and React. No API key, no account, no network.

## Results on real data

| Question | Result | Details |
|---|---|---|
| Do the token totals match? | **Equal to ccusage 20.1.2 on every comparable field**: 47 days of Codex, 14 days of Claude Code. | [E1](benchmarks/results/E1-ccusage-2026-11-27.md) |
| Are the waste findings real? | **Precision 0.71** [0.47, 0.87] for oversized tool output at medium confidence (n=17). After the rules were fixed (0.2), all 4 remaining repeat and failure findings were confirmed; these were not held out. | [labels](docs/research/LABELS-2026-11-29.md) |
| Does it miss waste? | **0 of 16** eligible sessions had missed waste [0.00, 0.19]; one held-out session later had none either. | [recall](docs/research/LABELS-2026-11-29.md) |
| Do its recommendations save tokens? | **No saving shown on small tasks.** Two live A/Bs with Claude Code, 10 runs per arm, every run passed. T03: with the rules the median was 19.5% lower, but the 95% CI includes zero, and the gap came from denied tool calls under restricted permissions. T11, with normal permissions: −1.3%, CI −20k to +17k tokens. No saving is claimed. | [T03](docs/research/AB-T03-2026-11-30.md), [T11](docs/research/AB-T11-2026-11-30.md) |

**Honest notes.**
- The labels come from one AI-assisted reviewer.
- The tasks were written by the same author as the rules.
- The experiment tool once called a 1-run-per-arm pilot a "verified improvement". This was caught and fixed: a verdict now needs at least 5 runs per arm and a passing run.

## Analyse your own sessions

```sh
token-autopsy scan --agent claude --allow   # or --agent codex
token-autopsy dashboard
```

The first scan of a folder needs `--allow`. The folder is only read. Installing from source and uninstalling: [docs/release/INSTALL.md](docs/release/INSTALL.md).

## What makes it different

Compared with [ccusage](https://github.com/ccusage/ccusage) 20.1.2, the tool cross-checked on real logs. CodeBurn and agentburn were also run on synthetic data, and the AgentPProf paper was read. They overlap more (waste findings, config fixes) and are compared in [docs/research/RELATED_WORK.md](docs/research/RELATED_WORK.md):

| | token-autopsy | ccusage 20.1.2 (as observed) |
|---|---|---|
| Daily token totals (Claude Code, Codex) | yes, **equal to ccusage** on every comparable field ([E1](benchmarks/results/E1-ccusage-2026-11-27.md)) | yes |
| Attribution | conserved tree session → turn → subagent → request, checked before printing | not observed |
| Missing values | counted as **unknown**, never shown as 0 | not observed |
| Waste | rule findings (repeated reads, failure loops, edit oscillation, …) with evidence, counter-evidence, confidence, local labels and a recall pass | not observed |
| Progress | tokens against your frozen acceptance spec: bounds, regressions, time to first pass | not observed |
| Instruction changes | rule-based patch candidates and an A/B arena whose replay verdicts are capped at "observed trend" | not observed |
| Network | none, and no network client in the binary (test-enforced) | telemetry on by default (opt out with `DO_NOT_TRACK=1`), online price fetch unless `--offline` |

## Support

| Source | Status |
|---|---|
| Claude Code logs (`~/.claude/projects`) | supported, golden-tested |
| Codex CLI logs (`sessions`, `archived_sessions`, `.jsonl.zst`) | supported, golden-tested, cross-checked with ccusage |
| Gemini CLI JSONL logs (`--agent gemini`) | synthetic-tested; not yet cross-checked on real logs |
| OpenCode JSONL logs (`--agent opencode`) | synthetic-tested; not yet cross-checked on real logs |
| Aider JSONL logs (`--agent aider`) | synthetic-tested; not yet cross-checked on real logs |
| Any other agent | via canonical **AIR JSONL** and the SDK ([docs/adapters/air-jsonl.md](docs/adapters/air-jsonl.md)) |

## Web Studio

```sh
token-autopsy dashboard --demo   # synthetic data
token-autopsy dashboard          # your scanned data
```

`dashboard` prints a link like `http://127.0.0.1:PORT/#token=…`. The pages are:
- Overview;
- Live Monitor;
- Sessions (replay, parent and subagent sessions);
- Behavior Graph;
- Token Profiler (tokens, cost, inferred time, task grouping);
- Waste Inspector;
- Progress Inspector;
- Prompt Doctor;
- Agent Arena;
- Optimization Lab;
- Reports & Wrapped;
- Settings & Data Health.

It comes in English and 繁體中文, has light and dark themes, and works at phone width.

Security:
- It listens on loopback only. A fresh random token is required on every API call; it arrives in the URL fragment, which browsers never send to servers.
- Host and Origin are checked, and no CORS headers are sent. A strict CSP is set, there are no external resources, and the UI is embedded in the binary.

## Commands

- `token-autopsy demo`: analyses bundled **synthetic** logs in memory and reads none of your data.
- `token-autopsy scan --agent codex|claude|gemini|opencode|aider`: imports local logs read-only. The first scan of a folder requires `--allow`. Imports are incremental: re-running never double-counts, and copied, truncated or partially written files are handled.
- `token-autopsy watch [--agent codex|claude|gemini|opencode|aider] [--interval 2] [--guard] [--min-cache-share 0.30] [--min-requests-for-cache 4] [--max-tokens N] [--max-cost-usd USD] [--fail-on-alert]`: keeps importing new lines from folders you already allowed with `scan`, and prints what changed. Ctrl-C stops it. With `--guard`, it raises deduplicated waste, cache-read drop (after warmup), token-budget, and list-price cost-budget alerts; `--fail-on-alert` exits non-zero for scripts/CI. `token-autopsy dashboard --watch` does the same inside the **Live Monitor** page, which shows active and idle sessions and non-blocking waste hints, and has a Pause button.
- `token-autopsy scan --agent air --path DIR`: imports canonical **AIR JSONL** from any producer. The `token-autopsy-sdk` crate has the schemas, a converter trait, a writer and a checker that runs the real importer; see [docs/adapters/air-jsonl.md](docs/adapters/air-jsonl.md).
- `token-autopsy sessions` / `usage` / `projects` / `doctor`, all with `--json`. Projects group sessions by a salted fingerprint of the working directory, so paths are never stored. The local API is described in [crates/server/openapi.json](crates/server/openapi.json).
- `token-autopsy data purge|rebuild|retention`: delete Token Autopsy's own data (by date, agent, session, or all), always previewed first and deleted only with `--yes`; re-import from scratch; keep only the last N days. Your log files are never touched.
- `token-autopsy flamegraph [--session ID] [--metric total|input|input-uncached|cache-read|cache-write|output] [--format svg|text|json]`: a token flame graph, session → turn → subagent → request. Its totals are checked for conservation before printing, and requests that can't be attributed are shown explicitly. Try `token-autopsy flamegraph --demo --format text`.

- `token-autopsy timeline [--session ID]`: session span, tool wall time with parallel tools merged (and the plain sum shown separately), calls without results, and idle gaps.
- `token-autopsy usage --cost [--since DAY] [--until DAY] [--prices FILE]`: an API-equivalent list-price estimate. It is exact decimal arithmetic. Unknown models, speeds, regions or cache-TTL splits are **N/A** and never guessed. Only verified Claude prices are built in (see [pricing/](pricing/README.md)).
- `token-autopsy report [--format html|json] [--out FILE]`: one offline file with no script and no external resources. Session, turn and subagent IDs are replaced by pseudonyms by default (`--no-redact` turns this off).

- `token-autopsy wrapped [--period week|month|all] [--format text|json|svg|png --out FILE]`: a period summary and a share card with aggregates only (no prompts, paths or session IDs). Try `token-autopsy wrapped --demo --format png --out card.png`. `report --format csv` gives a per-session CSV with formula-safe cells.

- `token-autopsy diagnose [--session ID] [--min-confidence low|medium|high]`: waste findings R01–R06 (repeated reads and commands, failure loops, edit oscillation, context growth, failure storms). Each finding comes with evidence, counter-evidence and a stated confidence basis. Rules only count a repeat when nothing changed in between (no compaction, no relevant write, identical salted result fingerprint) and abstain when data is missing. On a 42-scenario **synthetic** set they reach precision 1.00 vs 0.26 for a count-only baseline. These scenarios share an author with the rules ([details](benchmarks/results/E2-E5-synthetic.md)); real-data labels are under [Results on real data](#results-on-real-data).

- `token-autopsy graph [--session ID] [--format text|json|dot]`: a behaviour graph of tool calls, requests, file versions and error clusters. Every edge is marked observed or inferred and carries its evidence. It also reports **state cycles**, where the session went back to a state it had already been in, such as a change made, undone and redone ([how](docs/algorithms/behavior-graph.md)).

- `token-autopsy progress …`: progress against an acceptance spec you write (frozen, versioned). It shows lower/upper bounds and keeps the agent's own observed test runs, your trusted runner (`--yes`, no shell) and manual marks apart. It detects regressions, reports tokens-to-acceptance and finds R08 stalls. No spec, no percentage ([how](docs/algorithms/progress.md)).
- `token-autopsy prompt audit AGENTS.md`: a read-only check of instruction files for size, duplicates and candidate conflicts (R07).
- `token-autopsy optimize plan|apply|rollback|experiment --file AGENTS.md`: rule-based instruction patches derived from your findings (no model or API key). Safety and test rules are protected. `plan --out-diff FILE` writes a standalone unified diff of the top Pareto patch combination. Patches are applied to a copy, or in place with a safe rollback. Each comes with an Arena experiment to check whether it really helps ([how](docs/algorithms/optimizer.md)).
- `token-autopsy benchmark plan|run|compare MANIFEST`: Agent Arena. It compares strategies on one frozen task, using a seeded interleaved schedule, all runs in the success-rate denominator, median/IQR and a bootstrap CI. The free **replay** runner measures recorded traces and never claims more than an observed trend. `token-autopsy benchmark demo` replays a bundled synthetic experiment in seconds. For real comparisons, `benchmark register` freezes the manifest. You then run your own agent, by hand or with the optional `benchmark live … --yes`, which starts your agent CLI once per planned run in a fresh workspace. `benchmark verify` re-runs the frozen checks in each workspace, and `benchmark import runs.json` measures the sessions from your scanned logs. No API key is needed, and nothing starts a model unless you pass `--yes` to `live` ([how](docs/algorithms/experiments.md)).

![Demo flame graph (synthetic data)](docs/images/demo-flamegraph.svg)

![Wrapped share card (synthetic demo data)](docs/images/demo-wrapped.png)

## Cross-checked

On the author's own logs, per-day totals for Codex (47 days, including compressed and archived sessions) and Claude Code (14 days) equal [ccusage](https://github.com/ccusage/ccusage) 20.1.2 on every comparable field. The method and the three bugs the comparison exposed are in [benchmarks/results/E1-ccusage-2026-11-27.md](benchmarks/results/E1-ccusage-2026-11-27.md).

## How parallel calls are counted

Three reads launched together produce no repeat warning. If two more reads
of the same unchanged content start after the first result, only those two
contribute to estimated impact. Failure retries are grouped within one
context epoch and a bounded window. See [the rules](docs/algorithms/waste-rules.md).

## Compare model costs

Run this from the repository root with the included fictional rates.

```sh
token-autopsy report --demo --prices pricing/demo.json --out cost-demo.html
```

The demo prices 24 of 28 requests. The remaining four have missing usage,
an unknown model or no rate. In the report and `usage --cost`, check the
priced fraction before comparing subtotals. Input excludes cache reads and
writes. Cache writes include both TTL tiers. Components are rounded separately.

JSON adds `cost.model_breakdown` for all models. Each row has a nullable
model, request counts, unpriced reasons and decimal USD amounts. When no
request can be priced, the row's `usd` is null. The original `by_model`
still includes only priced requests.

## Accounting rules

- Tokens are split into mutually exclusive parts: uncached input, cache read, cache write and output. Reasoning is shown as a **subset** of output and never added on top.
- A missing field is **Unknown**, not 0. Totals are shown as `known + N unknown`.
- Repeated log emissions, per-content-block duplicates and stream updates are deduplicated by request key.
- For Codex `token_count`, a cumulative snapshot needs a numeric total or both input and output counts. Otherwise the adapter uses a digest of the log line and flags `no_cumulative_fingerprint`. Identical lines still collapse, but a repeated emission with a different timestamp can count twice.
- Provider log formats are not a stable API. See [docs/adapters/observed-formats-2026-11.md](docs/adapters/observed-formats-2026-11.md).

## Privacy

Local only. No network requests, no telemetry, no account. The database stores token counts and event metadata such as tool names and timestamps. It does **not** store prompts, tool arguments, tool output or reasoning text, and a test enforces this.

## Build

```sh
cargo build --release -p token-autopsy
./target/release/token-autopsy demo
```

Install from source and uninstall: [docs/release/INSTALL.md](docs/release/INSTALL.md). From a source checkout, build the Web Studio first so it is embedded into the binary: `cd apps/web && pnpm install && pnpm build`. Without that build, `dashboard` still serves the API. The crates.io package and the release binaries already include it.

Checks: `scripts/check.sh` or `scripts/check.ps1` (web: frozen-lockfile install, typecheck, tests, build; Rust: fmt, clippy `-D warnings`, tests).

## Other work

[Confsequence](https://github.com/Ian684/Confsequence) traces configuration values across Docker Compose, dotenv, Dockerfile and Python/Pydantic, and finds and verifies counterexamples and repairs offline.

## License

Apache-2.0
