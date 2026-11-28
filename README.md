# token-autopsy (working name)

> Stop wasting tokens. Start measuring progress.

**Status: pre-alpha. Not released.** This version does correct, local token accounting for Codex CLI and Claude Code logs, with a conserved attribution flame graph. Waste diagnostics, progress tracking and Web Studio are planned (see [ROADMAP.md](ROADMAP.md)) and do not exist yet.

## Web Studio

```sh
token-autopsy dashboard --demo   # synthetic data
token-autopsy dashboard          # your scanned data
```

This prints a link like `http://127.0.0.1:PORT/#token=…`. The pages are Overview, Sessions (with event replay and the behaviour graph), Token Profiler (a zoomable flame graph with reconciliation), Waste Inspector (evidence, original log lines and local labels) and Data Health. It comes in English and 繁體中文, has light and dark themes, and works at phone width.

Security:
- It listens on loopback only. A fresh random token is required on every API call; it arrives in the URL fragment, which browsers never send to servers.
- Host and Origin are checked, and no CORS headers are sent. A strict CSP is set, there are no external resources, and the UI is embedded in the binary.

## What works today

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
