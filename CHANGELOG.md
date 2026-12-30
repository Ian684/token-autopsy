# Changelog

All notable changes are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Versions will follow [Semantic Versioning](https://semver.org/) once released.

Release binaries are on the GitHub Releases page; every archive is listed in SHA256SUMS.

## [Unreleased]

## [0.2.0] - 2026-12-30

### Added
- Multi-agent adapters (synthetic-tested; not yet cross-checked on real logs): `--agent gemini` (`GeminiCliAdapter`), `--agent opencode` (`OpenCodeAdapter`), and `--agent aider` (`AiderAdapter`), emitting canonical AIR v1 metadata with salted tool-call and tool-result fingerprints (`target_fp`, `result_fp`) and no raw prompts/arguments/outputs.
- Schema migration 12 (`authorized_roots.adapter_name`) so `watch` and `rescan_authorized` route named-agent folders through their owning adapter instead of falling back to `AirAdapter`.
- `watch --guard` upgrades: cache-read warmup guard (`--min-requests-for-cache`, default 4), per-session token budget (`--max-tokens`), API-equivalent cost ceiling (`--max-cost-usd`), and `--fail-on-alert` non-zero exit code for CI/scripts.
- `optimize plan --out-diff FILE` to write a standalone unified diff of the top Pareto patch combination.
- Synthetic fixtures under `fixtures/synthetic/{gemini,opencode,aider}/` and CLI end-to-end tests covering named-agent routing, guard budget alerts, and `--out-diff`.
- Read-only online demo of the Web Studio: a `static-demo` build mode (snapshots in place of the API; writes and downloads that were not snapshotted say so), `scripts/static-demo/snapshot.py`, and a GitHub Pages workflow.
- Second live A/B (T11, normal permissions): both arms 10/10, −1.3%, no difference detected. The T03 gap was mostly denied tool calls under restricted permissions. See `docs/research/AB-T11-2026-11-30.md`.
- README first screen: one-line install, a 30-second summary, and real-data results.
- First live A/B (T03, 10 runs per arm): both arms succeeded 10/10, and the working rules gave a 19.5% lower median token count, but the CI includes zero (`no_difference_detected`). See `docs/research/AB-T03-2026-11-30.md`.
- `benchmark verify RUNS --yes` runs the task's frozen checks in each run's `workspace` and writes the results into the runs file. `benchmark import` then uses them in place of checks observed in the log. Any failed runner check fails the run, including the optional `frozen` check. In the T03 pilot both agents chained the done command with other commands, so the log alone left both runs unverified although both had passed.

### Fixed
- `watch` previously routed `gemini`, `opencode`, and `aider` roots through `AirAdapter` because all three store `provider = "other"` in `authorized_roots`.
- `benchmark compare` reported `verified_improvement` for the T03 pilot (1 run per arm, both unverified). A CI now needs at least 5 runs per arm whatever the manifest sets, and no verdict beyond `observed_trend` is given when no run passed acceptance in either arm.

## [0.1.1] - 2026-11-30

### Fixed
- The Web Studio embedded in the crates.io package is rebuilt from current sources: its help text now names `token-autopsy` commands (0.1.0 shipped a pre-rename build saying `agentdoctor ...`).

### Added
- **Task suite v1** (`benchmarks/tasks/`): 12 reproducible Python tasks (bugfix, feature, refactor, test writing, cross-file) with frozen acceptance specs, reference solutions, `verify_suite.py` (run in CI), `prepare.py` for clean workspaces and `new_experiment.py` for manual live A/B experiments.
- Traditional Chinese README (`README.zh-TW.md`) and a step-by-step guide to the remaining manual work (`docs/guides/USER_TODO.zh-TW.md`).
- `benchmark live` (optional, off by default): starts your own agent CLI once per planned run in a fresh workspace copy, with no shell, secrets removed from the environment, a wall-clock limit and cancel by a STOP file; then writes a runs file matched by workspace fingerprint. Tested with a fake agent only.
- Intel macOS (`x86_64-apple-darwin`) release build.
- E8 on a reference-class runner (4 vCPU, 15 GiB): all §9 performance targets met.
- crates.io readiness: each crate carries its embedded files (`scripts/sync-crate-assets.py`, checked by a test), and `scripts/publish-crates.ps1` packages and verifies all nine crates (dry run by default).

### Changed
- **Waste rules 0.2**, from the first real-data label sample (30 findings, 5 accepted; see `docs/research/LABELS-2026-11-29.md`): image reads are fingerprinted by their data; shell commands that may write count as writes (for R01 only when they name the file or the content is unknown); R03 attempts must be within 30 min and one context epoch, and error signatures keep `line N`; `rg`/`grep` exit 1 (no match) is not a failure; R06 retries must follow the previous failure and share its error signature, and wrapper banners are skipped. On the same data, medium/high findings went from 51 to 4, keeping 4 of the 5 accepted ones. That is not held-out evidence.
- crates.io: all nine crates published at 0.1.0 (`cargo install token-autopsy`).
- Recall pass sampler: only sessions with at least 5 tool calls, and only shown (medium/high) findings count as flagged. First recall pass: 0 of 10 sessions had missed waste, after correcting one wrong review.
- Command fingerprints include a per-call working folder (Codex `workdir`), so the same command in different folders is no longer one repeated call.
- **R09 oversized tool output** (ADR-0028): an output the agent's harness cut short, where at least about 4k tokens still entered the context and the original was at least twice that; plain whole-file reads are low confidence. First labels: precision 0.71 at medium confidence (n=17).
- Recall pass completed: all 16 eligible sessions reviewed, 0 with missed waste [0.00, 0.19].
- `scripts/publish-crates.ps1` refuses to publish a web build older than the last web source change. The 0.1.0 crate embeds a pre-rename build, so the Web Studio help text says `agentdoctor …`.
- R06 non-consecutive form: the same failure re-sent within one context epoch, with other commands succeeding in between (synthetic tests; no real-data finding yet).
- CI actions moved to Node 24 versions.
- Related work: CodeBurn and agentburn run on synthetic data, ToolBurn read, AgentPProf full text read.

## [0.1.0] - 2026-11-29

First public release, pre-1.0: interfaces and file formats may still change.


### Added
- **Release workflow:** builds Linux, macOS and Windows binaries with the Web Studio embedded, smoke-tests them, and writes SHA-256 checksums. Pushing a version tag publishes a release once every build passes, with notes taken from this file.
- **Overview and Progress:** the Overview shows sessions and findings per period. Progress points link to their event in the session replay.
- **Recall pass:** `diagnose --recall-sample` draws a seeded sample of sessions without findings, and `--review ID=…` records missed waste. `--labels-report` shows the miss rate with a Wilson interval.
- **Task level:** `token-autopsy task link|unlink|list` connects sessions to a task. The flame graph can group task → session → turn → request (`?group=task`, Profiler toggle), and stays conserved.
- **Codex subagents and E1 script:** Codex subagent threads link to their parent (`parent_thread_id`, confirmed on real log structure), and the Session Explorer shows parent and subagent sessions. `usage --daily` and `scripts/e1_crosscheck.py` script the ccusage cross-check.
- **Model filter:** `?model=` on every filtered endpoint, `GET /api/v1/models`, and a top-bar select.
- **Overview and Profiler:** the Overview groups by day, ISO week or month. The flame graph adds cost (list-price estimate) and inferred active time; both stay conserved.
- **Projects and OpenAPI:** sessions are grouped by a salted working-directory fingerprint (never the path). Available as `token-autopsy projects`, `?project=` on every filtered endpoint, `data purge --project`, and a top-bar filter. The OpenAPI 3.1 document is served at `/api/v1/openapi.json`, and a test keeps it in sync with the router (ADR-0025).
- **E3 attribution study** (synthetic): coverage and conservation per attribution level.
- **E7 robustness and E8 performance:** reproducible reports in `benchmarks/results`, plus gates in `crates/bench/tests`.

- **Primary category attribution:** every request gets exactly one category (exploration, implementation, verification, recovery, suspected redundant, overhead, unknown), and the categories add up to the total. Available as `usage --by-category`, `GET /api/v1/attribution` and on the Token Profiler page. Shell calls now store a coarse `cmd_kind`, never the command.
- **Progress time view:** time to first pass, time to acceptance, and regression → recovery times (median, unrecovered count); unknown when timestamps are missing.
- **Behavior Graph page:** an interactive graph per session with node and edge filters, observed/inferred edges, state cycles, and a jump from a node to its event in the session replay (`/sessions/ID?event=…`).
- **AIR JSONL import and SDK:** `scan --agent air` imports canonical AIR v1 from any producer. The importer validates and scrubs it, and records keep their own provider. `token-autopsy-sdk` provides the schemas, constructors, `AirWriter`, the `LogConverter` trait, `check()` and an example converter (ADR-0024).
- **License audit:** `docs/release/THIRD_PARTY_LICENSES.md`, an allowlist test, and CI `cargo audit` / `pnpm audit`.
- **Data management:** `data purge`, `data rebuild` and `data retention`, plus the settings API and a data management section on the Settings & Data Health page. A purge is always previewed; applying it needs the preview's token, so exactly the previewed rows are deleted. Log files are never touched (ADR-0023).
- **Reports & Wrapped:** `wrapped --period week|month|all` with text, JSON, SVG and PNG output. The PNG/SVG share card holds aggregates only. `report --format csv` neutralizes cells that start with `= + - @`. New API endpoints `GET /api/v1/wrapped` and `GET /api/v1/reports` (always redacted), and a new Reports & Wrapped page (ADR-0022).
- **Live Monitor:** `watch` and `dashboard --watch`. `GET /api/v1/stream` is SSE behind the bearer token, and it resumes from `Last-Event-ID`. The page shows active and idle sessions and non-blocking waste hints, and has a Pause button (ADR-0021).
- **Optimizer:** rule-based StrategyPatches with protected lines; `optimize plan|apply|rollback|experiment`; `benchmark pareto`; an Optimization Lab page.
- **Manual live import:** `benchmark register` and `benchmark import runs.json` measure sessions you ran yourself. Pre-registration is checked, and runs that were planned but not done stay in the denominator (ADR-0020).
- **Agent Arena:** experiment manifests, a seeded interleaved schedule, and a free replay runner. Comparisons use Wilson and bootstrap CIs and give verdicts that cannot overclaim (ADR-0019).
- **Progress:** frozen acceptance specs, lower/upper progress bounds, regressions, tokens-to-acceptance, R08 stalls, and the R07 prompt audit.
- **Web Studio:** Overview, Sessions with replay, Token Profiler, Waste Inspector, Progress Inspector, Prompt Doctor, and Settings & Data Health, in English and Traditional Chinese.
- **Diagnostics:** waste rules R01–R06 with evidence and counter-evidence, a behaviour graph with state cycles, and local labels.
- **Profiler:** a token flame graph with conservation checks, timelines, a cost estimate from verified list prices, and redacted offline HTML/JSON reports.
- **Ingestion:** incremental, idempotent import of Codex CLI and Claude Code logs, including `.jsonl.zst`, truncation, copies and stream duplicates. Unknown usage is counted, never shown as 0.

### Changed
- **Graph-backed evidence:** a medium-confidence R03/R04 finding becomes high when the behaviour graph independently finds a state cycle over the same calls. The ablation shows no gain on the synthetic set, and this is reported. In the state graph, a file whose edits were all undone now counts as back in its original state.
- **Timestamps:** timestamps with a UTC offset are stored in UTC, so daily totals and date filters use the right day. Logs already in UTC are unchanged.
- **Faster session list and usage totals:** both are now computed with grouped SQL aggregates, with the same unknown semantics. At 1M events the session list dropped from 45 s to 0.59 s and peak RSS from 290 to 52 MiB.

### Security
- Loopback only, with a random token per start, Host and Origin checks, a strict CSP and no CORS.
- No telemetry and no network client. No LLM or API key is needed (a test gate enforces this).
