# TASKS

Status: TODO / IN_PROGRESS / BLOCKED / VERIFIED / DEFERRED. VERIFIED requires reproducible evidence (command + result).
I/D/T/S = contribution to Innovation / Depth / Token efficiency / Stars (H/M/L).

## P4-WINDOW · Phase 4 follow-up · VERIFIED · 2026-12-14

Owner: Codex. Depends on P4-ORDER. I/D/T/S M/H/M/M. Keep recent attempts
when an unfinished failure group expires. The two retry paths share the
same boundary test. Completed findings must have disjoint evidence.
See STATUS and the R06 labelled_false_positives regression tests.

## P4-ORDER · Phase 4 follow-up · VERIFIED · 2026-12-14

Owner: Codex. Depends on tool result pairing and markers. I/D/T/S M/H/H/M.
Exclude initial in-flight calls from repeat impact and bound both R06 forms.
Evidence: `cargo test -p token-autopsy-bench --test labelled_false_positives`
and STATUS. Evaluation covers synthetic logs only.

## P3-COST · Phase 3 follow-up · VERIFIED · 2026-12-13

Owner: Codex. Depends on P3-07. I/D/T/S M/H/M/M. Show full coverage and
four components across CLI, JSON and offline HTML. Evidence: pricing tests,
`usage_cost_with_user_price_table_and_date_filter`, redacted report test,
and README demo. STATUS lists verification and remaining limits.

## P2-COUNTERS · Phase 2 follow-up · VERIFIED · 2026-12-13

Owner: Codex. Depends on Codex ingestion and SQLite. I/D/T/S L/H/M/M.
Distinct 12- and 22-token deltas survive incomplete counters, while repeated
valid snapshots and copied files do not inflate totals. Evidence: adapter
schema tests and store golden test `incomplete_codex_snapshots_survive_import_and_replay`.
See STATUS for commands, results and the historical import limitation.

## Phase 0 — Discovery

| ID | Task | I/D/T/S | Acceptance | Status | Evidence / gap |
|---|---|---|---|---|---|
| P0-01 | Environment check | L/L/M/L | Versions in STATUS | VERIFIED | STATUS.md |
| P0-02 | Install toolchain | L/H/M/M | `cargo`, `pnpm` work | VERIFIED | rustc 1.100.0, pnpm 12.23.0 (user approved) |
| P0-03 | Tracking docs | L/L/H/L | STATUS/TASKS/DECISIONS/ROADMAP exist | VERIFIED | repo root |
| P0-04 | Name collision check | L/L/L/H | docs/release/NAMING.md | VERIFIED (2026-11-28) | Web search; renamed to token-autopsy (ADR-0026). No trademark search |
| P0-05 | Related work + feature matrix (try ccusage etc.) | H/M/L/H | docs/research/RELATED_WORK.md | IN_PROGRESS | ccusage 20.1.2 tried on real data; agentprof, agent-usage-analyzer and AgentPProf not yet checked |
| P0-06 | Adapter capability notes | M/H/M/M | observed/partial/unavailable per capability | VERIFIED | docs/adapters/observed-formats-2026-11.md; `token-autopsy doctor --json` → capabilities |
| P0-07 | Threat model | L/H/L/M | SECURITY.md | VERIFIED (2026-11-29) | Threat table + private vulnerability reporting enabled (API: enabled=true) |
| P0-08 | Synthetic fixtures + hand-computed expected | M/H/H/M | fixtures/expected, README arithmetic | VERIFIED | `cargo test -p token-autopsy-store golden_totals_match_hand_computed` |

## Phase 1 — Foundation

| ID | Task | Acceptance | Status | Evidence / gap |
|---|---|---|---|---|
| P1-01 | Cargo workspace (air, adapters, store, cli) | `cargo build --workspace` | VERIFIED | Remaining crates (analysis, progress, …) are added when they get real code, not as empty shells |
| P1-02 | AIR v1 types | round-trip, forward-compat, unknown enums | VERIFIED | `cargo test -p token-autopsy-air` (5 tests). **Gap:** JSON Schema file in `schemas/` not written yet |
| P1-03 | SQLite store (WAL, migrations, cursor) | migrations idempotent, re-import adds nothing | VERIFIED | `file_database_persists_and_migrations_are_idempotent`, `reimport_adds_nothing` |
| P1-04 | CLI demo/scan/sessions/usage/doctor, exit codes | CLI integration tests | VERIFIED | `cargo test -p token-autopsy --test cli` (4 tests) |
| P1-05 | scripts/check + CI on 3 OSes | local pass; CI file present | VERIFIED (2026-11-28) | GitHub Actions run 46152629763 on 093bee9: check on ubuntu, macos and windows all success (the first run found a Unix-only manifest-path test failure, fixed in 093bee9) |
| P1-06 | AIR JSON Schema + schema validation test | schemas validate all fixture events/usage; bad records rejected | VERIFIED | `schemas/air-v1.{event,usage}.schema.json`; `cargo test -p token-autopsy-adapters --test schema` (28 events, 11 usages, round trip) |
| P1-07 | DB migration v1→v2 keeps rows | old v1 DB opens, upgrades, row preserved | VERIFIED | `v1_database_upgrades_without_losing_rows` |

## Phase 2 — Ingestion

| ID | Task | Acceptance | Status | Evidence / gap |
|---|---|---|---|---|
| P2-01 | Codex adapter (token_count, cumulative check, dedupe) | golden fixtures | VERIFIED | codex_normal / codex_edge golden |
| P2-02 | Claude Code adapter (msg+request dedupe, stream update, sidechain) | golden fixtures | VERIFIED | claude_normal / claude_edge golden |
| P2-03 | Incremental import (partial lines, rotation, copies) | split-write = full import; copies not double-counted | VERIFIED | `incremental_append_with_split_line_equals_full_import`, `copied_file_is_not_double_counted`, `truncated_or_replaced_file_resets_cursor_without_double_count` |
| P2-04 | Privacy: no content in DB | DB byte scan finds no fixture content | VERIFIED | `private_content_is_not_stored` (with positive control) |
| P2-05 | Oversized lines: make sure no usage is lost | real-data count of usage inside oversized lines = 0, or usage extracted | VERIFIED | Probe of the 4 real lines >8 MiB: Codex `compacted` ×2, Claude `user` ×2, none with usage. Limit raised to 32 MiB (ADR-0009); `oversized_line_is_skipped_and_following_lines_still_count` |
| P2-06 | `watch` command (polling, pausable; ADR-0021) | test: appended lines appear | VERIFIED | `watcher_imports_appended_lines_once`, `watcher_reports_truncation_as_reset`, `watch_needs_scan_then_imports_new_lines` |
| P2-07 | E1 cross-check vs ccusage on the same data | written explanation of differences | VERIFIED | benchmarks/results/E1-ccusage-2026-11-27.md: Codex 47/47 days and Claude 14/14 closed days equal on every comparable field. Only remaining difference is Claude thinking (ccusage does not report it). User approved the download. |
| P2-12 | Read `.jsonl.zst` compressed logs | golden totals equal for compressed, multi-frame, replaced and corrupt archives | VERIFIED | `compressed_archives_match_plain_and_are_not_reread`, `replaced_archive_is_reimported_without_double_count`, `corrupt_archive_fails_cleanly`; real data: 316 files, 0 failures, rescan 0.2 s |
| P2-13 | Codex `archived_sessions` in default roots | default scan covers both folders | VERIFIED | E1 round 2 (manual run; no automated test because it depends on the home folder) |
| P2-14 | Codex `token_usage_record` as primary source with pairing (ADR-0010) | fixture codex/records.jsonl hand-computed | VERIFIED | golden `codex_records`; E1 round 4 |
| E1-02 | Scripted E1 cross-check (takes a log folder, prints differences only) | reproducible without private data in the repo | VERIFIED (2026-11-28, tooling) | `scripts/e1_crosscheck.py` + `usage --daily`; fixture check: 0 diffs on a matching file, a planted off-by-one reported with exit 1. A real-data re-run needs the user's ccusage install (optional) |
| P2-08 | Codex subagent / parent thread linkage | parent_session_id observed or inferred | VERIFIED (2026-11-28) | Real-log schema check (aggregates only): `session_meta.payload.parent_thread_id` on 33/37 threads, all `thread_source: guardian_review`, parent = root `session_id` in 33/33. The adapter maps it to `parent_session_id` (observed); test `codex_subagent_thread_links_to_its_parent`; the Session Explorer shows parent and subagent sessions |
| P2-09 | Cost estimation (price table, decimal, effective date) | N/A when price is unknown | VERIFIED | Done as P3-07 (effective-date history still a gap) |
| P2-11 | Request start time = earliest observed line (stream updates do not move it) | demo order A, B, subagent | VERIFIED | `flamegraph --demo --format text` order |
| P2-10 | Remaining fixture scenarios: parallel requests, model switch mid-session, timezone offsets, Claude resume copies | golden | VERIFIED (2026-11-28) | `claude_mixed` (offsets, model switch, interleaved stream updates, duplicates) through every golden test; `offsets_are_stored_in_utc_and_filter_by_utc_day`; resume copies = `copied_file_is_not_double_counted`. Found and fixed: offset timestamps were stored as written (wrong UTC day) |

## Phase 8 — Optimizer

| ID | Task | Acceptance | Status | Evidence / gap |
|---|---|---|---|---|
| P8-01 | StrategyPatch from local rules (R01–R06, R08 templates; R07 exact-duplicate removal), with hash, ops, diff, rationale, findings, must-not-change rules, rollback, hypothesis | protected lines never removed; weakening text refused; stale file refused | VERIFIED | `optimize::tests` (5); docs/algorithms/optimizer.md |
| P8-02 | Constrained grid search (k ≤ 3) + Pareto front on estimates; measured Pareto over Arena arms | unit tests | VERIFIED | `search_marks_the_pareto_front`, `arm_pareto_never_lets_unknown_dominate`, `benchmark_pareto_marks_the_better_arm` |
| P8-03 | `optimize plan/apply/rollback/experiment`; `benchmark pareto` | CLI E2E: preview, apply to copy, in-place + rollback refuses after foreign edits | VERIFIED | `optimize_plan_apply_rollback_and_experiment` |
| P8-04 | Optimization Lab page (candidates, diff, Pareto, verification status) | API + E2E | VERIFIED | `optimizer_plans_and_previews_pasted_text_only`; E2E `optimization lab…` |
| P8-05 | E6 on a real task with a generated patch | live runs imported by the user | BLOCKED | P6-08 is done; needs voluntary manual runs (benchmarks/tasks/tools/new_experiment.py) |
## Phase 9 — V1.0 gaps found by GAP_ANALYSIS.md (v1.1)

| ID | Task | Status |
|---|---|---|
| G-01 | `crates/sdk`: versioned schemas, Rust adapter trait, example adapter, docs | VERIFIED (2026-11-28): sdk unit tests, `toy_log_imports_with_hand_computed_totals`; docs/adapters/air-jsonl.md |
| G-02 | CHANGELOG.md, CONTRIBUTING.md (adapter/fixture/rule examples, privacy) | VERIFIED (2026-11-28): files present; steps reference real paths and tests |
| G-03 | Canonical AIR JSONL import (`scan --agent air`) | VERIFIED (2026-11-28): `air_normal` in every golden test (hand-computed), privacy scan, `scan_air_jsonl_from_any_producer` |
| G-04 | `watch` (= P2-06) + SSE `/stream` + Live Monitor page | VERIFIED (2026-11-28): `watch_is_off_by_default_streams_ticks_and_stops`, `demo_cannot_be_watched`, E2E `live monitor` + 375px |
| G-05 | Primary category attribution (exploration / implementation / verification / recovery / overhead / unknown) | VERIFIED (2026-11-28): `primary_categories_are_exclusive_and_conserve_tokens`, `usage_by_category_conserves_the_total`, `cmd_kind` unit tests, Profiler E2E |
| G-06 | Progress: time-to-first-pass, recovery time | VERIFIED (2026-11-28): `time_to_first_pass_acceptance_and_recovery`, CLI/API `time` field, Progress page KPIs, E2E |
| G-07 | API: projects, reports, settings; OpenAPI document | VERIFIED (2026-11-28): `/projects`, `?project=` filter, `openapi_document_lists_exactly_the_router_paths`, `openapi_and_projects_are_served`, `projects_group_sessions_by_salted_cwd_and_filter_and_purge`, E2E project filter |
| G-08 | SECURITY.md: report channel and supported versions | VERIFIED (2026-11-29): policy, supported versions, and GitHub private vulnerability reporting enabled |
| G-09 | Dependency vulnerability and license audit (offline-capable `cargo` metadata check) | VERIFIED (2026-11-28): license list + allowlist + completeness test; CI audit job (`cargo audit`, `pnpm audit --prod`) passed on runs 46144611907 and 46152629763 |
| G-10 | E7 robustness report (truncation, parallel, unknown events, both agents) | VERIFIED (2026-11-28): benchmarks/results/E7-robustness.{md,json}; gate `perturbed_logs_keep_totals_or_degrade_safely` (6 fixtures × 9 perturbations) |
| G-11 | E8 performance: 1k/100k/1M events, RSS, p50/p95 | VERIFIED (2026-11-28): benchmarks/results/E8-perf.{md,json}; gate `thirty_thousand_events_import_and_query_quickly`; session list 45 s → 0.59 s at 1M after SQL aggregation (`usage_totals_sql_matches_rows`). Reference class (2026-11-29, `perf.yml` on GitHub's 4-vCPU/15 GiB runner): 100k in 3.3 s, worst p95 64 ms, 61 MiB at 1M; all §9 targets met |
| G-12 | Test gate: no LLM/HTTP client in the product; `network: none` | VERIFIED: `crates/cli/tests/offline.rs` (lockfile deny-list; doctor reports `network`/`ai_api` none; demo without key variables) |
| G-13 | Wrapped (`wrapped --period`), CSV export (formula-safe), PNG share card | VERIFIED (2026-11-28): `wrapped_card_formats_and_csv_report`, `wrapped_and_reports_are_aggregates_and_agree_with_usage`, report unit tests, E2E `reports & wrapped` (browser decodes the PNG) |
| G-14 | `data purge` (preview + confirm, own data only), Settings: retention, rebuild | VERIFIED (2026-11-28): store purge/retention/rebuild tests, `data_purge_previews_then_deletes_and_rebuild_restores`, `settings_purge_and_rebuild_need_preview_and_refuse_demo`, E2E `settings` |
| G-15 | Behavior Graph page; Overview week/month; filters for project/model/session; profiler cost/time metrics | VERIFIED (2026-11-28): Behavior Graph page, Overview day/week/month, profiler cost + inferred time, project and model filters (E2E, `bucketize`, `flamegraph_cost_and_time_measures_are_conserved`, `model_filter_restricts_usage_and_sessions`) |
## Phase 7 — Experiments (Agent Arena)

| ID | Task | Acceptance | Status | Evidence / gap |
|---|---|---|---|---|
| P7-01 | `ExperimentManifest` (`token-autopsy-experiment/1`): validation, input digests, path confinement, seeded interleaved/random schedule | bad manifests rejected; changed input → new ID; no path escape | VERIFIED | `experiment::tests` (4), `changed_inputs_change_the_manifest_id`, `manifests_cannot_reach_outside_their_folder` |
| P7-02 | Replay runner: fresh store per run, observed acceptance, per-run limits at request boundaries (censored), batch budget, cancellation, error runs | replay E2E | VERIFIED | `replay_batch_end_to_end`, `cancel_and_batch_budget_keep_every_run`, `a_bad_trace_is_an_error_run_not_a_crash`, `replay_tokens_equal_a_normal_import` |
| P7-03 | Comparison: success rate over all runs + Wilson CI, median/IQR, tokens-to-acceptance (successes, n), seeded bootstrap CI, savings only with quality maintained, verdict rules | unit tests | VERIFIED | `compare::tests` (7), `stats::tests` (3; quantiles checked against R type 7, Wilson against the closed form) |
| P7-04 | Storage (migration 7) and CLI `benchmark plan/run/runs/show/compare/demo` | CLI E2E | VERIFIED | `benchmark_plan_run_compare`; synthetic Arena fixture `fixtures/synthetic/arena` (24 traces, `token-autopsy-bench -- --export-arena`) |
| P7-05 | API `/experiments`, `/experiments/{id}`, `/experiments/compare` (read-only) and Web Agent Arena page | API + E2E | VERIFIED | `experiments_are_listed_and_compared` (same numbers as CLI); E2E `agent arena…` + 375 px check; checked by hand in the browser |
| P7-06 | Manual live result import (`token-autopsy-runs/1`: runs the user executed by hand, measured from their own session logs) | import E2E; same numbers as replay; limits/censoring; bad input rejected | VERIFIED | re-scoped by v1.1 (ADR-0020); `crates/experiment/tests/manual.rs` (4): identical numbers to replay, missing runs in the denominator, pre-registration checked against registration time, block order reported, 9 bad inputs rejected; `benchmark register/import`; DB migration 8 |
| P7-07 | Preview registered manifests, start a free replay and import manual runs from the Web page | API + E2E | VERIFIED | `registered_manifest_preview_replay_and_session_import` (no paths sent; traces refused; inputs re-digested); E2E `agent arena: preview a registered manifest and run a free replay` |
| P7-09 | Optional automated live CLI runner (off by default; isolated worktree, no secrets, limits, cancel) | tests with a fake agent only | VERIFIED (2026-11-29, fake agent only) | `benchmark live … --yes -- AGENT…`: fresh workspace copy per run, argv without shell, env allowlist, wall-clock limit, STOP-file cancel, session matching by workspace fingerprint → runs file; tests: crates/experiment/tests/live_fake_agent.rs + `secrets_are_not_passed_to_the_agent`. Never run against a real model here |
| P7-08 | E6 with live runs | ≥10 runs per arm on frozen tasks | BLOCKED | P6-08 is done; needs ≥10 runs per arm done by the user (kit: benchmarks/tasks, guide: docs/guides/USER_TODO.zh-TW.md) |
## Phase 6 — Progress

| ID | Task | Acceptance | Status | Evidence / gap |
|---|---|---|---|---|
| P6-01 | AcceptanceSpec (validated, frozen by content hash), DB migration 6 | invalid specs rejected; edits → new version | VERIFIED | `progress::tests` (7) |
| P6-02 | Progress bounds, regressions, flaky suspects, accepted-at, tokens-to-acceptance | hand-checked bounds | VERIFIED | `bounds_regression_and_acceptance`, `tokens_to_acceptance_counts_only_until_acceptance` |
| P6-03 | Three streams: observed (command fingerprint), runner (`--yes`, no shell, cleared env, timeout), manual | CLI end to end | VERIFIED | `progress_spec_runner_manual_and_observed` |
| P6-04 | R08 progress stall (candidate; abstains without observations) | unit tests | VERIFIED | `stall_needs_observations_and_spend` |
| P6-05 | R07 Prompt Doctor `prompt audit` (size, sections, exact/near duplicates, conflict candidates, safety-rule exemption, preview) | read-only; CJK works | VERIFIED | `prompt::tests` (4), `prompt_audit_is_read_only_and_finds_issues`; dogfooded on AGENTS.md (clean) |
| P6-06 | E4 proxy vs acceptance evidence | reproducible | VERIFIED (synthetic only) | benchmarks/results/E4-synthetic.md; gate test |
| P6-07 | Web pages: Progress Inspector (spec/session selection, step chart of lower/upper bounds, regressions, tokens-to-acceptance, R08 stalls) and Prompt Doctor (pasted text only, never file paths) | UI + E2E | VERIFIED | API: `/progress/specs`, `/progress/{spec}`, `POST /prompt/audit` (`progress_and_prompt_audit_endpoints`); 12 E2E tests incl. both pages; the demo includes a synthetic acceptance spec |
| P6-08 | ≥12 reproducible real coding tasks with frozen specs and baselines (§9) | task repo | VERIFIED (2026-11-29) | benchmarks/tasks: 12 Python tasks; `verify_suite.py` 12/12 (baseline fails, solution passes, frozen check holds), run in CI; prepare/new_experiment tools; live runs are the user's (P7-08) |

## Phase 5 — P0 release (Web Studio)

| ID | Task | Acceptance | Status | Evidence / gap |
|---|---|---|---|---|
| P5-01 | Local API `/api/v1` (health, capabilities, sessions + pagination, session detail, events, graph, usage + daily + cost, flamegraph, findings, explain, label, rescan) with typed errors | API tests; same numbers as CLI | VERIFIED | `cargo test -p token-autopsy-server` (6): golden totals, pagination, 404/400/405/409 |
| P5-02 | Security: loopback, per-start token in fragment, Host/Origin, no CORS, CSP, no-store, GET side-effect free | tests for each | VERIFIED | SECURITY.md table; server tests |
| P5-03 | Web Studio P0 pages: Overview, Sessions + replay + graph summary, Token Profiler (zoom, reconciliation), Waste Inspector (evidence, explain, labels), Data Health (capabilities, rescan) | every button works on demo data | VERIFIED (manual) | Browser check on 2026-11-27: navigation, zoom, label POST, explain, replay, rescan disabled in demo, no console errors, 375 px width without page scroll, en/zh-TW switch |
| P5-04 | i18n en / zh-TW, light/dark, responsive, keyboard (focus rings, Enter on rows, ←/→ in replay), tables as chart alternatives, status not by colour alone | review | VERIFIED (manual) | |
| P5-05 | UI embedded in binary; `token-autopsy dashboard [--demo] [--port]` | build without UI still works | VERIFIED | build.rs; NOT_BUILT notice |
| P5-06 | Web checks in `scripts/check` + CI (frozen lockfile, typecheck, unit, build) | check.ps1 exit 0 | VERIFIED | 5 web unit tests |
| P5-07 | Web lint (eslint) and automated E2E (Playwright) | in `scripts/check` + CI | VERIFIED | ESLint 0 warnings (incl. no-`dangerouslySetInnerHTML`, no-`eval`); 10 Playwright tests against the real binary (`pnpm e2e`): token removal, all pages without console/CSP/HTTP errors, URL filters, zoom, label + explain, search + replay, drill-down, demo rescan disabled, 375 px, no-token page. Fixed a missing favicon (404) found by E2E. TypeScript pinned to 6 (ADR-0018) |
| P5-08 | Remaining P0 gates: install/uninstall docs, release binaries + checksums, demo GIF, three-OS CI run | §10 P0 gates | VERIFIED (2026-11-29) | v0.1.0 published by the release workflow (3 archives + SHA256SUMS; Windows archive re-downloaded, checksum OK, demo runs); docs/images/demo.gif recorded from the real binary; INSTALL.md; three-OS CI green |

## Phase 4 — Diagnostics

| ID | Task | Acceptance | Status | Evidence / gap |
|---|---|---|---|---|
| P4-01 | Salted fingerprints (target, result, error signature, edit/reverse, content) in both adapters | no content in DB; normalization keeps meaning and drops noise | VERIFIED | `fingerprint::tests` (10), `private_content_is_not_stored` still passes; ADR-0013 |
| P4-02 | Rules R01–R06 with evidence, counter-evidence, confidence basis, severity, impact, limitations | schema per §6.3; abstain on missing data | VERIFIED | `diagnose.rs`; docs/algorithms/waste-rules.md |
| P4-03 | `diagnose` CLI + local labels (`--mark`) + default hides low confidence | CLI test with demo findings and labels | VERIFIED | `diagnose_demo_finds_labeled_waste_and_marks_are_local` |
| P4-04 | ≥40 synthetic scenarios with hard negatives, candidates, unknowns, holdout | labels fixed before first run | VERIFIED | 42 scenarios, `crates/bench/src/scenarios.rs` |
| P4-05 | E2 detection vs naive baseline | precision ≥0.90 / recall ≥0.75 (high conf, holdout) | VERIFIED (synthetic only) | 1.00 / 1.00 vs naive 0.26 / 1.00; `cargo test -p token-autopsy-bench`; same-author caveat |
| P4-06 | E5 ablation | each state check measured | VERIFIED (synthetic only) | benchmarks/results/E2-E5-synthetic.md |
| P4-07a | Labelling rubric + tooling (`--explain` live log lines, blind stratified `--sample`, `--labels-report` with Wilson 95%, `--compare-db` Cohen's kappa) | workflow test end to end; shown content never stored | VERIFIED | docs/research/labeling-rubric.md (+ zh-TW); `labelling_workflow_explain_sample_report_and_agreement`, `wilson_and_kappa` |
| P4-07b | Real-data precision (labelled sample, ≥10 judged per reported stratum) | `--labels-report` output committed without content | BLOCKED (optional in v1.1) | Waiting for the user to label (rubric §3); V1.0 reports synthetic oracle results, labelled as such (ADR-0020) |
| P4-07c | Recall pass (sample sessions with no findings) | tooling + rubric section | VERIFIED (2026-11-28, tooling) | `diagnose --recall-sample N --seed S`, `--review ID=none|R01,…` (migration 11), miss rate + Wilson CI in `--labels-report`; test `recall_pass_samples_sessions_without_findings_and_reports_a_miss_rate`. Real reviews are the user's (optional) |
| P4-07d | Second annotator | kappa reported | DEFERRED (optional, ADR-0020) | v1.1 §9: no invented second annotator or agreement numbers; tool --compare-db kept for a real person |
| P4-08 | Behaviour graph (petgraph nodes/edges with evidence IDs, state-cycle SCC candidates) | §6.2 graph + `graph` CLI (text/json/dot); invariants on all scenarios; linear-time build | VERIFIED | `cargo test -p token-autopsy-bench --test graph` (4), `graph_command_formats_and_cycles`; docs/algorithms/behavior-graph.md. Fixed a stack overflow by switching Tarjan → Kosaraju. Real run: 259 sessions in 0.3 s, 30 unlabelled cycles |
| P4-11 | Use graph cycles as evidence inside findings (e.g. raise R04 confidence when a state cycle confirms it) | ablation shows a gain | DONE, neutral result (2026-11-28) | Medium R03/R04 without counter-evidence → high when a graph state cycle covers the same calls. The ablation shows **no gain** on the synthetic set (ceiling); the positive path is proven on a targeted case; no finding outside R03/R04 changes (`graph_evidence_only_raises_corroborated_r03_r04`). Also fixed: an all-undone file now fingerprints like an untouched one, so the graph sees the return to the original state. |
| P4-09 | E3 attribution study (session-only vs request/task/graph) | report | VERIFIED (2026-11-28, synthetic) | benchmarks/results/E3-attribution.{md,json}; gate `attribution_levels_conserve_and_report_coverage`; no agreement figure (single Agent, no second annotator) |
| P4-10 | Codex edits made via exec scripts invisible to R01/R04 | documented capability gap | VERIFIED | capabilities report `file_edits: unavailable (made through shell commands)` for codex |

## Phase 3 — Profiler

| ID | Task | Acceptance | Status | Evidence / gap |
|---|---|---|---|---|
| P3-01 | Attribution tree session→turn→subagent→request | conservation at every node; root = direct sum; unknown kept apart | VERIFIED | `cargo test -p token-autopsy-analysis` (property test, 200 seeds × 6 metrics); docs/algorithms/attribution.md |
| P3-02 | Turn attribution from observed boundaries | fixtures: Claude prompt u1, Codex t1, edges unattributed | VERIFIED | `turns_are_attributed_from_observed_boundaries` |
| P3-03 | Flame graph SVG (no script, escaped, accessible) + text + json | hostile names escaped; DEMO banner; reconciliation passes | VERIFIED | `svg_escapes_hostile_names_and_has_no_script`, `flamegraph_demo_is_conserved_in_every_format`; visual check in the browser (docs/images/demo-flamegraph.svg) |
| P3-04 | CLI drill-down: flamegraph per session = usage per session | equal for total / cache-read / output | VERIFIED | `flamegraph_session_drilldown_matches_usage` |
| P3-05 | Task level above session (task→session) | needs task definition (Codex task_started vs user-defined task) | VERIFIED (2026-11-28) | User-defined: `token-autopsy task link TASK --session ID` (migration 10); flame graph `group=task` → task → session → turn → request, `(no task)` explicit; conserved (`grouping_by_task_keeps_conservation`, `flamegraph_groups_by_linked_task_and_stays_conserved`, `tasks_link_sessions_and_group_the_flame_graph`); Profiler toggle |
| P3-06 | Timeline + wall time (interval union for parallel tools) | union ≤ sum and ≤ span, tested; RFC 3339 incl. offsets | VERIFIED | `timeline::tests` (500-case property test), `rfc3339_parsing` (cross-checked with Python), `token-autopsy timeline --demo` |
| P3-07 | Cost estimate (versioned price table, exact decimal, N/A when unknown) | hand-computed prices; unknowns never priced; never shown as $0 | VERIFIED | `pricing::tests`, `usage_cost_with_user_price_table_and_date_filter`. Real data: closed-day Claude cost equal to ccusage 20.1.2 to the micro-dollar, per model (amount not recorded). Codex: N/A (no verified OpenAI prices; user can supply `--prices`). Gap: price history (effective dates) not modeled. |
| P3-08 | `report --format html|json` (offline, redacted by default) | no real IDs/paths in export; no script; CSP; same totals as `usage` | VERIFIED | `report::tests`, `report_is_redacted_offline_and_consistent_with_usage`; visual check in browser (docs/images/demo-report.html) |
| P3-09 | `--since/--until` UTC day filters | filter applied to usage, cost, report | VERIFIED | CLI tests; exit 2 on invalid date |
| P3-10 | 5-minute/1-hour cache-write split, speed, region in AIR Usage (migration 4) | split validated against total; mismatch → unknown | VERIFIED | Real data: 5,321 of 5,374 Claude requests have 1-hour writes, so the split matters for cost |
