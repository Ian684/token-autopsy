# STATUS

_Last updated: 2026-12-14_

## Retry window follow-up (P4-WINDOW, 2026-12-14)

The new boundary test failed before the fix (zero findings instead of one).
Both retry forms now report the last three attempts at 1795, 1805 and
1815 seconds. A separate test checks that two completed groups share no
event IDs. All 18 labelled_false_positives tests passed.

Windows x64 exit 0: `cargo fmt --all -- --check`, `cargo test --workspace --offline --locked --no-fail-fast`
(221 passed, one ignored helper), `cargo clippy --workspace --all-targets --offline --locked -- -D warnings`,
`cargo build --release --locked --offline -p token-autopsy`, and
`target/debug/token-autopsy-bench.exe` (unchanged synthetic output).
CLI smoke checks and `pnpm run e2e` with TOKEN_AUTOPSY_BIN pointing to the
extracted build passed (19 browser tests). Real-world recall remains unmeasured
for this change. Next: validate against independently reviewed retry sequences.

## Waste rules 0.3 (P4-ORDER)

Windows x64, local synthetic verification only. Four parallel-call tests
failed before the R01/R02 fix. Two additional R06 tests reproduced window
and compaction errors. All 16 labelled_false_positives tests now pass,
including two new controls for absent results and a short event window.

Exit 0: `cargo fmt --all -- --check`, `cargo test --workspace --offline --locked --no-fail-fast`
(219 passed, one intentionally ignored fake-agent entry), `cargo clippy --workspace --all-targets --offline --locked -- -D warnings`,
`cargo build --release --offline --locked -p token-autopsy`, and
`target/debug/token-autopsy-bench.exe`. E2/E5/E4 output matched the pre-change
run byte for byte. E2 high confidence had TP/FP/FN 19/0/0 across 42 scenarios,
7/0/0 on the 21 held out. These scenarios do not establish real-world precision.

In apps/web: pnpm run typecheck, lint, test (8), build and e2e (19) exited 0.
All 19 E2E cases also passed against the extracted optimized Windows binary.
CLI scan and diagnose on synthetic parallel, mixed and serial traces returned
0, 1 and 1 R01 findings respectively. No remote CI result assumed.
Next: independently label authorized traces with overlapping calls.

## Model cost breakdown (P3-COST, 2026-12-13)

Verified locally on Windows. The README demo command priced 24/28 requests
at fictional rates for a subtotal of USD 0.019455. Edge rendered all four
groups at desktop width and the document fit a 390 px viewport with a
scrollable table. No private data or live pricing calls. Remote CI unverified.

Exit 0: `cargo fmt --all -- --check`, `cargo test --workspace --locked --offline --no-fail-fast`
(211 passed, one ignored helper), `cargo clippy --workspace --all-targets --locked --offline -- -D warnings`.
In apps/web, pnpm run typecheck, lint, test (8), build and e2e (19) each exited 0.
Next: evaluate dated price histories before comparing periods with rate changes.

## Codex accounting follow-up (P2-COUNTERS)

Base 1c5c40d, Windows, synthetic logs only. Before the fix the new chunk test
failed on an empty cumulative object (one false duplicate). After the fix,
two successive CLI scans of a synthetic folder returned 2 requests and 34
tokens (30 input + 4 output) each. A copied file also passes the SQLite test.

Local verification (exit 0 each):
- `cargo fmt --all -- --check`, `cargo test --workspace --locked --offline` (209 passed, one intentionally ignored fake-agent entry point), `cargo clippy --workspace --all-targets --locked --offline -- -D warnings`.
- In apps/web: `pnpm install --frozen-lockfile --ignore-scripts`, `pnpm run typecheck`, `pnpm run lint`, `pnpm run test` (8), `pnpm run build`, `pnpm run e2e` (19).

No historical database migration. Previously skipped records are not backfilled
by incremental scans. Next check: compare a fresh import with a prior database
on an authorized sample. Remote CI and real logs were not exercised here.

## Current phase
Spec AGENTS.md v1.1. All coding tasks that need nothing from the user are done:
- Phase 9 G-01…G-15;
- P2-08, P2-10, P3-05, P4-07c, P4-09 (E3), P4-10, P4-11 (neutral ablation), E1-02;
- every §3 page.

Open, needing the user (step by step in docs/guides/USER_TODO.zh-TW.md):
- real labels (`diagnose --sample 30`) and recall reviews (`--recall-sample 10`);
- manual live A/B runs on the task suite (`benchmarks/tasks`), for E6/P7-08/P8-05;
- optional: `cargo login` and the crates.io upload (dry run passes); a formal trademark search.

## Update 2026-11-29 (twenty-fourth round): crates.io published, first real labels, waste rules 0.2

- crates.io: all nine crates are published at 0.1.0. crates.io's new-crate rate limit made the last four wait about 10 min each.
- First real-data labels: 30 blind-sampled findings, 5 accept and 25 reject (precision 0.17). The labels are AI-assisted: the agent judged them and the maintainer approved; they are not independent human labels. Every high-confidence R01/R04 finding was correct and every medium one was wrong.
- Waste rules 0.2 fix the six causes found (image fingerprints, shell writes, R03 window and line numbers, rg exit 1, R06 parallel and wrapper errors). New tests: `crates/bench/tests/labelled_false_positives.rs`, plus fingerprint unit tests.
- Re-run on the same data with `data rebuild` (labels kept): 51 medium/high findings became 4, all of them labelled accept; 1 accept was lost (a parallel batch). Not held-out; recall is unknown. Details: `docs/research/LABELS-2026-11-29.md`.
- Checks: `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test --workspace` (exit 0). Web checks were not run locally (pnpm missing); CI runs them.
- Recall pass: the sampler now skips sessions with fewer than 5 tool calls, which can never show repeat waste; the first draw contained only those. It also counts only shown findings as flagged. 10 sessions reviewed (AI-assisted, approved). One was first marked as a missed R06, but the "repeated" git commands had run in three different folders (Codex `workdir`). That review was corrected to none: miss rate 0/10 [0.00, 0.28].
- Fingerprint fix: the command fingerprint now includes the per-call `workdir`. The R06 non-consecutive form was added (synthetic tests); it finds nothing on the real data yet.
- R09 oversized tool output added (ADR-0028). A first version that flagged every truncation was wrong: it caught agents limiting their own output. As shipped, 35 findings remain; 20 sampled gave precision 0.65 overall and 0.71 at medium (AI-assisted).
- Recall pass completed: every eligible session reviewed (16), 0 with missed waste [0.00, 0.19].
- crates.io 0.1.0: `cargo install` works and the Web Studio opens, but it embeds a pre-rename web build (help text says `agentdoctor …`). The publish script now refuses a stale web build. A 0.1.1 needs the maintainer's approval.
- Second batch (held-out, 2026-11-30): the one new working session (409 tool calls) produced no shown finding, so there was nothing to label for precision (n=0). Its recall review found no missed waste. A pilot live A/B (T03, Claude Code, 1 run per arm) is registered and its workspaces are prepared; the maintainer runs it.
- A/B pilot run (2026-11-30, T03, Claude desktop app, 1 run per arm). Both runs fixed the bug: frozen tests pass and the tests are untouched (checked with `progress run`). Per run, about 380k known tokens: about 30k cache writes, about 1.2k output, the rest cache reads of a roughly 75k-token base context. That is about $0.33 API-equivalent per run. B used 2,102 tokens fewer than A, which is noise at n=1.
- Bug found and fixed: `benchmark compare` called this pilot a `verified_improvement`. It now needs at least 5 runs per arm and at least one success.
- Fixed: runs can now be checked with `benchmark verify`. The pilot then shows 1/1 succeeded per arm, with an `observed_trend` verdict (exploratory, fewer than 5 runs per arm).
- **First live A/B (T03, Claude Code CLI, 10 runs per arm; `docs/research/AB-T03-2026-11-30.md`).** Both arms succeeded 10/10. B (working rules) had a 19.5% lower median token count (139.9k against 173.8k), but the 95% CI (−141.8k to +0.2k) includes zero: `no_difference_detected`, not a verified improvement. The gap comes from 3 long A runs, which were partly caused by denied tool calls under the restricted permissions.
- **Second live A/B (T11, normal permissions; `docs/research/AB-T11-2026-11-30.md`).** Both arms 10/10, −1.3% (CI −20.4k to +17.3k): no difference. T03's gap was mostly the permission artifact. On small, well-specified tasks the agent shows little of the waste the rules target.
- Online demo: `apps/web` has a `static-demo` build mode and `scripts/static-demo/snapshot.py` snapshots `dashboard --demo`; `.github/workflows/pages.yml` publishes it.
- Next: test the rules on longer, messier tasks where the waste patterns occur; keep collecting sessions for held-out labels.

## Update 2026-11-29 (twenty-third round): reference E8, task suite, live runner, crates.io dry run
- E8 on GitHub's 4-vCPU/15 GiB runner (reference class): 100k events in 3.3 s, worst warm p95 64 ms, 61 MiB RSS at 1M; all §9 targets met.
- CI actions on Node 24 versions; Intel macOS added to the release matrix (dry run: four builds and smoke tests green).
- README.zh-TW.md; RELATED_WORK: CodeBurn 0.9.28 and agentburn 0.14.0 run on synthetic data, ToolBurn read, AgentPProf full text read; README comparison wording updated.
- Name: crates.io, npm and PyPI free; web trademark search found no "token autopsy" mark; Autopsy® (forensics software) noted (NAMING.md).
- P6-08: 12-task suite with frozen specs, reference solutions and `verify_suite.py` (12/12, in CI); `prepare.py` and `new_experiment.py` for manual runs.
- P7-09: `benchmark live`, off by default, tested with a fake agent only.
- crates.io: crates carry their embedded files (copies checked by a test); `scripts/publish-crates.ps1` dry run packages and verifies all nine crates.

## Update 2026-11-29 (twenty-second round): v0.1.0 released
- Release workflow added (ADR-0027): three-OS build, smoke test, SHA-256 checksums; a version tag publishes when all builds pass.
- Demo GIF recorded from the real binary on demo data (`scripts/demo-gif`).
- The dry run passed. **v0.1.0 is published** at github.com/Ian684/token-autopsy/releases/tag/v0.1.0: Linux x86_64, macOS arm64, Windows x86_64, plus SHA256SUMS. The Windows archive was re-downloaded, its checksum matched, and `demo` ran from it.

## Update 2026-11-28 (twenty-first round): rename, push, three-OS CI green
- Renamed to token-autopsy (ADR-0026) and pushed to github.com/Ian684/token-autopsy, with the user's approval each time.
- First CI run: audit and Windows passed; Linux and macOS failed. Reproduced in WSL Ubuntu with Rust 1.100.1 (installed in the WSL user home with approval): a manifest-path test treated `C:\...` as a relative name on Unix. Manifests now reject backslashes and drive letters on every OS (093bee9).
- Second CI run (46152629763): ubuntu, macos, windows and audit all success.

## Update 2026-11-28 (twentieth round): P2-08, E1-02, P3-05, P4-07c, page gaps
- P2-08: Codex subagent threads link to their parent (`parent_thread_id`, checked on real log structure, aggregates only); the Session Explorer shows parent and subagent sessions.
- E1-02: `usage --daily` and `scripts/e1_crosscheck.py`, which prints only per-day differences against ccusage.
- P3-05: user-linked tasks (migration 10); flame graph `group=task`, conserved.
- P4-07c: recall pass (migration 11): seeded sample of sessions without findings, `--review`, miss rate with a Wilson interval.
- Overview shows sessions and findings per period; Progress points jump to their event. Every §3 page is now DONE in GAP_ANALYSIS.md.

## Update 2026-11-28 (nineteenth round): G-07, G-15, P2-10, E3, P4-11
- G-07: projects as salted working-directory fingerprints (migration 9, filter, `/projects`, `data purge --project`); OpenAPI 3.1 document kept in sync with the router by a test.
- G-15: Overview day/week/month; flame graph cost and inferred active time (conserved); project and model filters in the top bar.
- P2-10: `claude_mixed` fixture (offsets, model switch, interleaved stream updates). It exposed that offset timestamps were stored as written (wrong UTC day); they are now normalized to UTC.
- P4-09 E3 (synthetic): every level conserves. Codex tool calls cannot be linked to requests (the source has no request ID).
- P4-11: graph-backed confidence for R03/R04. Neutral ablation (synthetic set at ceiling), positive path tested. Fixed the state fingerprint so a fully undone file equals its original state.

## Update 2026-11-28 (eighteenth round): G-06, G-05, G-10 E7, G-11 E8
- G-06: time to first pass, time to acceptance, and recovery times in the progress report.
- G-05: primary category attribution with conservation; coarse `cmd_kind` for shell calls.
- G-10 E7: 6 fixtures × 9 perturbations through the real pipeline. Totals hold for duplicates, injected corrupt/blank/unknown lines, reordering, stripped timestamps and oversized lines; truncation never adds.
- G-11 E8: 1k/100k/1M events. 100k imports in 2.5 s; the worst warm p95 at 100k is 56 ms; peak RSS is 52 MiB at 1M. The benchmark exposed an N+1 session list (45 s at 1M), now 0.59 s with SQL aggregates proven equal to the row-by-row sums.

## Update 2026-11-28 (seventeenth round): G-01 SDK, G-03 AIR JSONL import, G-02, G-08 policy, G-09 licenses
- `scan --agent air` with an untrusted-input AIR adapter. The store takes the provider from each record. A hand-computed `air_normal` fixture runs through every golden test (ADR-0024).
- `crates/sdk`: schemas, constructors, `AirWriter`, the `LogConverter` trait, `check()` and an example converter with an end-to-end test.
- CHANGELOG.md and CONTRIBUTING.md; SECURITY.md versions and reporting policy (the channel waits for the published repo).
- License list and allowlist test; CI `cargo audit` and `pnpm audit` (run after a push).
- Behavior Graph page (G-15, part): lanes by node kind over time, filters, cycles, details, jump to replay; E2E.

## Update 2026-11-28 (sixteenth round): G-14 data purge, retention, rebuild
- `data purge` (before/agent/session/all/everything; preview, then `--yes`), `data rebuild`, `data retention`; `GET/PUT /api/v1/settings`, `POST /api/v1/data/purge` (preview token), `POST /api/v1/data/rebuild` (ADR-0023).
- Retention runs after scan, rescan and watch polls. The Settings & Data Health page has a data management section.

## Update 2026-11-28 (fifteenth round): G-13 Wrapped, CSV, PNG card
- `token-autopsy wrapped --period week|month|all` (text/json/svg/png), `report --format csv` (formula-safe), `GET /api/v1/wrapped` and `GET /api/v1/reports` (always redacted).
- PNG card from a shared layout with a built-in pixel font and deflate encoder (~50 KB, no image dependency; ADR-0022).
- Reports & Wrapped page: period picker, localized summary, card preview, PNG/SVG/JSON and HTML/JSON/CSV downloads, CSV preview.
- Cross-checks: wrapped totals = `/usage` and `demo`; findings = `diagnose`; CSV rows sum to the usage total; the browser decodes the PNG at 1200×630.

## Update 2026-11-28 (fourteenth round): G-04 watch + Live Monitor
- `token-autopsy watch` polls the folders already allowed with `scan`; only changed files go to the incremental import (ADR-0021). `dashboard --watch` starts it inside the server.
- `GET /api/v1/stream` (SSE, bearer token, event ids, `Last-Event-ID` resume, `reset` on gaps) and `GET/POST /api/v1/watch` (off by default, refused on demo data).
- Live Monitor page: start/pause, connection state, sessions with new activity (active/idle), per-poll log with truncation/corrupt/failed/vanished counts, waste hints linked to the Waste Inspector. en + zh-TW.
- Tests: store watcher (append, no re-read, removal, truncation), CLI watch, API stream end-to-end, demo refusal, E2E page + 375px.

## Update 2026-11-28 (thirteenth round): spec v1.1 migration, manual live import, Optimizer
- **AGENTS.md v1.1** installed (single Agent, no extra AI API). GAP_ANALYSIS.md lists every requirement as done / partial / todo / adjusted; ADR-0020 records the compatible adjustments. Nothing was rebuilt.
- **G-12:** a test gate shows the product has no HTTP client or LLM crate, and `doctor` reports `network: none` and `ai_api: none`.
- **P7-06 manual live import** (`benchmark register` / `benchmark import`, `token-autopsy-runs/1`, DB migration 8). It measures the user's own scanned sessions with the replay pipeline.
  - Planned runs that were not imported stay in the denominator.
  - The gate counts as pre-registered only if the manifest was registered before the first run.
  - A blocked (non-interleaved) run order is reported.
- **P7-07:** the Arena page now has a plan preview, a free replay of registered manifests (inputs re-digested) and session-ID import. No file paths cross the API.
- **Phase 8 Optimizer:**
  - Rule-based StrategyPatches (R01–R06, R08 templates; R07 duplicate removal), with protected lines and a ban on weakening text.
  - Grid search with a Pareto front of estimates; measured Pareto over Arena arms.
  - `optimize plan/apply/rollback/experiment`, `benchmark pareto`, and the Optimization Lab page.
- Context: Codex was building another project (E:\Codex\ConfigWitness) on the same E: disk, which slowed builds a lot. It never touched this repo (checked).
## Update 2026-11-28 (twelfth round): Phase 7 Agent Arena (replay)
- New crate `token-autopsy-experiment` and DB migration 7. Manifests are validated, every input is digested into the manifest ID, and paths are confined to the manifest folder. The schedule is seeded and interleaved.
- Replay runner: a fresh store per run; limits apply at request boundaries (censored runs); a batch budget and cancellation are supported; every run is kept.
- Comparison: success rate over all runs with a Wilson CI; median/IQR; bootstrap CI; savings only when quality is maintained. A replay never yields more than an "observed trend".
- `token-autopsy benchmark plan/run/runs/show/compare/demo`. Read-only API `/experiments…` and a Web **Agent Arena** page.
- E6 replay on 24 synthetic traces: benchmarks/results/E6-replay-synthetic.md. It checks the machinery only.
- Full `scripts/check.ps1` passes, including 13 E2E tests. Fixed a layout bug found by the 375 px test: the content grid column now has `minmax(0, 1fr)`.
- Not done: the live runner (P7-06, needs design plus per-batch quota approval), starting runs from the Web page (P7-07), and real E6 (P7-08, BLOCKED).

## Update 2026-11-28 (eleventh round): Phase 6 web pages
- Progress Inspector and Prompt Doctor pages in the Web Studio. The demo now includes an acceptance spec. The audit API accepts pasted text only and never opens file paths.
- 12 Playwright E2E tests; full `scripts/check.ps1` → exit 0.
- Phase 6 is done except P6-08 (≥12 real reproducible tasks).

## Update 2026-11-28 (tenth round): Phase 6 progress + R07/R08
- `token-autopsy progress add-spec/specs/run/mark/show`: frozen acceptance specs and lower/upper bounds; observed, runner and manual streams kept separate; regressions; tokens-to-acceptance; R08 stalls.
- `token-autopsy prompt audit FILE`: read-only R07 audit. AGENTS.md itself is clean.
- E4 (synthetic): acceptance evidence has 0 false "done", while an edit-count proxy has 5 and misses every regression.
- Rust tests pass; commits on feat/v0.1-foundation.

## Update 2026-11-27 (ninth round): lint + E2E
- ESLint (0 warnings) and 10 Playwright E2E tests against the real binary are now in `scripts/check` and CI.
- Full check → exit 0.
- Standing authorizations recorded (ADR-0017).

## Update 2026-11-27 (eighth round): Phase 5 Web Studio
- `token-autopsy dashboard [--demo]`: loopback API (axum) plus an embedded React Web Studio with Overview, Sessions/replay, Token Profiler, Waste Inspector and Data Health; en / zh-TW, light/dark, responsive.
- Security implemented and tested: token in the URL fragment, Host/Origin checks, no CORS, CSP, no-store.
- CLI and API share one service module, so their numbers are identical (tested).
- Verified by hand in the browser: every page, labelling, explain, replay, 375 px width, no console errors.
- `scripts/check.ps1` → exit 0: web typecheck/test/build plus Rust fmt, clippy and 75 tests.
- Not done: eslint, automated E2E, release packaging (needs authorization).

## Update 2026-11-27 (seventh round): behaviour graph
- `token-autopsy graph`: tool calls, requests, file versions, error clusters, user messages, compactions. Observed and inferred edges each carry evidence event IDs. State cycles come from iterative SCC.
- Bug found by the large-session test: a recursive SCC overflowed the stack, fixed by switching to Kosaraju.
- Real run: 259 sessions / 16,562 calls in 0.3 s; 30 cycles in 18 sessions (unlabelled).
- `scripts/check.ps1` → exit 0; 69 tests.

## Update 2026-11-27 (sixth round): labelling rubric and tools
- Rubric: docs/research/labeling-rubric.md (+ zh-TW).
- `diagnose --explain ID` shows the original log lines behind a finding, including events in between. They are read live and never stored.
- `--sample N --seed S --blind` draws a reproducible stratified sample of unlabelled findings and hides confidence.
- `--labels-report` reports precision per rule × confidence with a Wilson 95% interval; `--compare-db` adds a second annotator's Cohen's kappa.
- `scripts/check.ps1` → exit 0; 64 tests.
- BLOCKED: real labels (user), second annotator (another person).

## Update 2026-11-27 (fifth round): Phase 4 diagnostics
- Salted fingerprints in both adapters (DB migration 5: salt + local labels table).
- Rules R01–R06 with evidence, counter-evidence and confidence basis; `token-autopsy diagnose` (labels via `--mark`). The demo now includes 3 labelled waste scenarios.
- 42-scenario synthetic benchmark through the full pipeline. State-aware high-confidence P/R 1.00/1.00 vs naive 0.26/1.00; E5 ablation measured. **Same-author caveat:** no real-data accuracy yet.
- Real smoke run: 13 high, 34 medium, 135 low findings. This led to the `shell_command` mapping fix and to hiding low confidence by default; thresholds unchanged.
- `scripts/check.ps1` → exit 0; 62 tests.

## Update 2026-11-27 (fourth round): Phase 3 timeline, cost, report
- `timeline`: RFC 3339 parser (offsets, leap days; cross-checked with Python), tool spans paired by call ID, wall time as an interval union, idle gaps.
- `usage --cost`: verified Claude price table, exact femto-USD sums, N/A rules, user price files. Closed-day Claude cost equals ccusage per model. 5-minute/1-hour cache-write split, speed and region added to AIR Usage (DB migration 4).
- `report`: offline HTML/JSON, redacted by default, CSP and no script; same totals as `usage`.
- `--since/--until` day filters.
- `scripts/check.ps1` → exit 0; 51 tests.
- Phase 3 remaining: task level above session (P3-05). Next phase: 4 (behavior graph, R01–R06).

## Update 2026-11-27 (third round): E1 cross-check vs ccusage
- With the user's approval, ccusage 20.1.2 was installed in an isolated scratch folder and run offline with telemetry disabled.
- The comparison found three real gaps in token-autopsy, all fixed and tested: compressed `.jsonl.zst` logs (281 of 316 Codex files), the `archived_sessions` folder, and record-only Codex requests (`token_usage_record`, ADR-0010).
- Final result: Codex 47/47 days and Claude 14/14 closed days are equal on every comparable field. Report: benchmarks/results/E1-ccusage-2026-11-27.md (no absolute user totals stored).
- DB schema v3 (`import_cursors.complete`).

## Update 2026-11-27 (second round)
- P2-05: the 4 real lines over 8 MiB contain no usage (Codex `compacted` ×2, Claude `user` ×2). Line limit raised to 32 MiB.
- P1-06: AIR JSON Schemas in `schemas/`, validated against all fixture output.
- P3: `token-autopsy flamegraph`, with conservation enforced before printing. DB migration 2 (`usage.turn_id`), with a v1→v2 upgrade test.
- `scripts/check.ps1` → exit 0; 34 tests (air 5, adapters 3+2, analysis 5, store 11, cli 2+6).

## Last runnable version
Workspace `0.0.1`, uncommitted (git initialized, no commits by policy).
- `cargo build --release -p token-autopsy` → `target/release/token-autopsy.exe`
- `token-autopsy demo` → synthetic analysis in ~130 ms (Windows, release build).

## Verification (2026-11-27, Windows 11, rustc 1.100.0)
| Command | Result |
|---|---|
| `scripts/check.ps1` (fmt --check, clippy -D warnings, test --workspace) | exit 0; 22 tests passed (air 5, adapters 3, store 8, cli 2+4) |
| `token-autopsy demo` | totals equal the hand-computed fixtures/expected (19,845 known + 2 unknown) |
| Robustness scan of the user's real logs into a throwaway DB (aggregates only, DB deleted) | Codex: 34 files / 328 MB / 1.3 s, 4241 requests, 0 failures, 0 corrupt, 0 unknown kinds, 40 repeated emissions removed, 2 oversized lines. Claude Code: 9 files / 177 MB / 0.8 s, 1998 requests, 3049 duplicate lines removed, 1 stream update, 0 failures, 2 oversized lines. Codex rescan 0.11 s, nothing added. |

This is not a benchmark. The machine spec was not recorded, and the E8 gates need the reference machine.

## Toolchain (installed 2026-11-27 with the user's approval)
rustup + Rust stable 1.100.0 (MSVC), Node 26.13.1, npm 11.20.0, pnpm 12.23.0 (winget). MSVC linker from VS 18 Community.

## Blockers / open
- B-002 (resolved, partial): the user allowed schema-only reading of local logs. The semantics were derived from counts only (docs/adapters/observed-formats-2026-11.md). Real logs must still never enter fixtures.
- B-003: name collision check and trademark not done. LICENSE = Apache-2.0 (user approved). The text was copied from serde's LICENSE-APACHE in the local cargo registry. It has the full terms but omits the appendix.
- CI on macOS/Linux has not run (nothing pushed, by policy).

## Next step
1. P4-07b: the user labels a sample of real findings following docs/research/labeling-rubric.md, then `diagnose --labels-report`.
2. P5-07 eslint + Playwright E2E; P5-08 release packaging (needs authorization to push/release).
3. P4-09 E3 attribution study; P4-11 graph-backed evidence; then Phase 6 (progress / acceptance).
3. Earlier note — Phase 4: behavior graph and rules R01–R06 with synthetic positive / negative / unknown cases.
