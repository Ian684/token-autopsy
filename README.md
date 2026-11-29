# token-autopsy

English | [繁體中文](README.zh-TW.md)

**Find out where your AI coding agent's tokens went, and whether they bought any progress.**

A local-first profiler for **Claude Code** and **Codex CLI** sessions:
- token flame graphs that always add up;
- waste findings that come with evidence;
- progress measured against your own acceptance tests;
- A/B experiments that refuse to overclaim.

No API key, no account, no telemetry. Your logs are read; nothing leaves your machine.

[![ci](https://github.com/Ian684/token-autopsy/actions/workflows/ci.yml/badge.svg)](https://github.com/Ian684/token-autopsy/actions/workflows/ci.yml)
**Status: v0.1.0, pre-1.0.** Binaries for Linux x86_64, macOS arm64 and Windows x86_64 are on the [Releases](https://github.com/Ian684/token-autopsy/releases) page, with SHA256SUMS; they are not code-signed. With a Rust toolchain, `cargo install token-autopsy` builds it from crates.io. It also builds from source, and CI is green on all three OSes.

![Demo: profiler, waste findings, behavior graph, arena and share card (synthetic data)](docs/images/demo.gif)

The GIF is recorded from the real binary on demo data with `scripts/demo-gif/`.

## Try it in a minute (synthetic data, reads none of your files)

```sh
git clone https://github.com/Ian684/token-autopsy.git && cd token-autopsy
cargo run --release -p token-autopsy -- demo
cargo run --release -p token-autopsy -- dashboard --demo
```

For the Web Studio, build it once first: `cd apps/web && pnpm install && pnpm build`. Without it, `dashboard` serves only the API. Installing and uninstalling are covered in [docs/release/INSTALL.md](docs/release/INSTALL.md).

To analyse your own sessions:

```sh
token-autopsy scan --agent claude --allow
token-autopsy dashboard
```

Use `--agent codex` for Codex. The first scan of a folder needs `--allow`; the folder is read-only to the tool.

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
- `token-autopsy scan --agent codex|claude`: imports local logs read-only. The first scan of a folder requires `--allow`. Imports are incremental: re-running never double-counts, and copied, truncated or partially written files are handled.
- `token-autopsy watch [--agent codex|claude] [--interval 2]`: keeps importing new lines from folders you already allowed with `scan`, and prints what changed. Ctrl-C stops it. `token-autopsy dashboard --watch` does the same inside the **Live Monitor** page, which shows active and idle sessions and non-blocking waste hints, and has a Pause button.
- `token-autopsy scan --agent air --path DIR`: imports canonical **AIR JSONL** from any producer. The `token-autopsy-sdk` crate has the schemas, a converter trait, a writer and a checker that runs the real importer; see [docs/adapters/air-jsonl.md](docs/adapters/air-jsonl.md).
- `token-autopsy sessions` / `usage` / `projects` / `doctor`, all with `--json`. Projects group sessions by a salted fingerprint of the working directory, so paths are never stored. The local API is described in [crates/server/openapi.json](crates/server/openapi.json).
- `token-autopsy data purge|rebuild|retention`: delete Token Autopsy's own data (by date, agent, session, or all), always previewed first and deleted only with `--yes`; re-import from scratch; keep only the last N days. Your log files are never touched.
- `token-autopsy flamegraph [--session ID] [--metric total|input|input-uncached|cache-read|cache-write|output] [--format svg|text|json]`: a token flame graph, session → turn → subagent → request. Its totals are checked for conservation before printing, and requests that can't be attributed are shown explicitly. Try `token-autopsy flamegraph --demo --format text`.

- `token-autopsy timeline [--session ID]`: session span, tool wall time with parallel tools merged (and the plain sum shown separately), calls without results, and idle gaps.
- `token-autopsy usage --cost [--since DAY] [--until DAY] [--prices FILE]`: an API-equivalent list-price estimate. It is exact decimal arithmetic. Unknown models, speeds, regions or cache-TTL splits are **N/A** and never guessed. Only verified Claude prices are built in (see [pricing/](pricing/README.md)).
- `token-autopsy report [--format html|json] [--out FILE]`: one offline file with no script and no external resources. Session, turn and subagent IDs are replaced by pseudonyms by default (`--no-redact` turns this off).

- `token-autopsy wrapped [--period week|month|all] [--format text|json|svg|png --out FILE]`: a period summary and a share card with aggregates only (no prompts, paths or session IDs). Try `token-autopsy wrapped --demo --format png --out card.png`. `report --format csv` gives a per-session CSV with formula-safe cells.

- `token-autopsy diagnose [--session ID] [--min-confidence low|medium|high]`: waste findings R01–R06 (repeated reads and commands, failure loops, edit oscillation, context growth, failure storms). Each finding comes with evidence, counter-evidence and a stated confidence basis. Rules only count a repeat when nothing changed in between (no compaction, no relevant write, identical salted result fingerprint) and abstain when data is missing. On a 42-scenario **synthetic** set they reach precision 1.00 vs 0.26 for a count-only baseline. These scenarios share an author with the rules, so real-world accuracy is not yet measured ([details](benchmarks/results/E2-E5-synthetic.md)).

- `token-autopsy graph [--session ID] [--format text|json|dot]`: a behaviour graph of tool calls, requests, file versions and error clusters. Every edge is marked observed or inferred and carries its evidence. It also reports **state cycles**, where the session went back to a state it had already been in, such as a change made, undone and redone ([how](docs/algorithms/behavior-graph.md)).

- `token-autopsy progress …`: progress against an acceptance spec you write (frozen, versioned). It shows lower/upper bounds and keeps the agent's own observed test runs, your trusted runner (`--yes`, no shell) and manual marks apart. It detects regressions, reports tokens-to-acceptance and finds R08 stalls. No spec, no percentage ([how](docs/algorithms/progress.md)).
- `token-autopsy prompt audit AGENTS.md`: a read-only check of instruction files for size, duplicates and candidate conflicts (R07).
- `token-autopsy optimize plan|apply|rollback|experiment --file AGENTS.md`: rule-based instruction patches derived from your findings (no model or API key). Safety and test rules are protected. Patches are applied to a copy, or in place with a safe rollback. Each comes with an Arena experiment to check whether it really helps ([how](docs/algorithms/optimizer.md)).
- `token-autopsy benchmark plan|run|compare MANIFEST`: Agent Arena. It compares strategies on one frozen task, using a seeded interleaved schedule, all runs in the success-rate denominator, median/IQR and a bootstrap CI. The free **replay** runner measures recorded traces and never claims more than an observed trend. `token-autopsy benchmark demo` replays a bundled synthetic experiment in seconds. For real comparisons, `benchmark register` freezes the manifest; you run your own agent by hand, and `benchmark import runs.json` measures those sessions from your scanned logs. Token Autopsy never starts a model or needs an API key ([how](docs/algorithms/experiments.md)).

![Demo flame graph (synthetic data)](docs/images/demo-flamegraph.svg)

![Wrapped share card (synthetic demo data)](docs/images/demo-wrapped.png)

## Cross-checked

On the author's own logs, per-day totals for Codex (47 days, including compressed and archived sessions) and Claude Code (14 days) equal [ccusage](https://github.com/ccusage/ccusage) 20.1.2 on every comparable field. The method and the three bugs the comparison exposed are in [benchmarks/results/E1-ccusage-2026-11-27.md](benchmarks/results/E1-ccusage-2026-11-27.md).

## Accounting rules

- Tokens are split into mutually exclusive parts: uncached input, cache read, cache write and output. Reasoning is shown as a **subset** of output and never added on top.
- A missing field is **Unknown**, not 0. Totals are shown as `known + N unknown`.
- Repeated log emissions, per-content-block duplicates and stream updates are deduplicated by request key.
- Provider log formats are not a stable API. See [docs/adapters/observed-formats-2026-11.md](docs/adapters/observed-formats-2026-11.md).

## Privacy

Local only. No network requests, no telemetry, no account. The database stores token counts and event metadata such as tool names and timestamps. It does **not** store prompts, tool arguments, tool output or reasoning text, and a test enforces this.

## Build

```sh
cargo build --release -p token-autopsy
./target/release/token-autopsy demo
```

Install from source and uninstall: [docs/release/INSTALL.md](docs/release/INSTALL.md). The Web Studio is built first and embedded into the binary: `cd apps/web && pnpm install && pnpm build`. Without that build, `dashboard` still serves the API.

Checks: `scripts/check.sh` or `scripts/check.ps1` (web: frozen-lockfile install, typecheck, tests, build; Rust: fmt, clippy `-D warnings`, tests).

## License

Apache-2.0
