# GAP ANALYSIS: AGENTS.md v1.0 → v1.1

_Date: 2026-11-28. Baseline: commit 3ef6a9d (Phases 0–7 replay done). Spec: AGENTS.md v1.1 (single Agent, no extra AI API)._

The spec update does **not** restart the project. Everything that already passed is kept, nothing is rewritten for its own sake, and differences are handled by compatible adjustments (ADR-0020).

Status key:
- **DONE** — meets v1.1 with evidence.
- **PARTIAL** — works, but part of the requirement is missing.
- **TODO** — not started.
- **ADJUST** — the requirement changed in v1.1.
- **BLOCKED** — needs the user, a person, or publishing authorization.

## 1. What changed in v1.1

| Change | Effect on this repo |
|---|---|
| §0 / §11: one development Agent; no other Agents, subagents or external AI reviewers. Work sequentially and self-review against independent oracles. | **Already compliant.** Every phase was built by one Agent in one session, with no subagents. Self-review relies on hand-computed fixtures, ccusage (E1), Python cross-checks and E2E tests, not on completion claims. |
| §0 / §8: no paid or free cloud LLM API as a product dependency; V1.0 offers no external LLM API; suggestions come from local rules. | **Compliant.** There is no network client in the product. R07 uses lexical rules only (`prompt.rs`), recommendations are rule IDs, and `capabilities` reports `network: none`. Added as an explicit test gate (G-12). |
| §6.5 / §10 / §11: the live runner becomes an optional product feature, off by default. **Importing manually executed live results** is the V1.0 requirement. The dev Agent must never start other models or Agents. | **ADJUST:** P7-06 is re-scoped to **manual live import** (now core). The automated live CLI runner becomes P7-09 (optional, off by default, never run by the dev Agent). |
| §9: a single Agent must not invent a second annotator or agreement numbers; human spot checks are optional; validate first with a fixed fixture oracle. | **ADJUST:** P4-07d (second annotator) → DEFERRED (optional, not a V1.0 blocker). The `--compare-db` kappa tool stays, but no agreement numbers are reported unless a real second person labels. P4-07b (real labels by the user) becomes optional; the synthetic oracle is the V1.0 evidence and is labelled as such. |
| §13: after every restart, continue from STATUS/TASKS; all core features and the demo are accepted without an AI API key; A/B replay evidence is kept apart from real-model savings evidence. | **Compliant.** `demo`, `benchmark demo` and `dashboard --demo` need no key. Replay verdicts are capped at "observed trend" (ADR-0019). |

## 2. Requirement-by-requirement status

### §3 UI pages

| Page | Status | Evidence / gap |
|---|---|---|
| Overview | DONE (2026-11-28) | KPIs, day/week/month trend with exact sums, cost coverage, unknown counts, drill-down, sessions and findings per period. |
| Live Monitor | DONE (2026-11-28) | Watch toggle (off by default, pause at once), SSE with resume, active/idle sessions, per-poll log, truncation/failure counts, waste hints (G-04, ADR-0021). |
| Session Explorer & Replay | DONE (2026-11-28) | Search, sorting, detail, timeline, step replay with jump-to-event, graph summary, parent and subagent sessions. |
| Token Profiler | DONE (2026-11-28) | Zoomable flame graph with 6 token metrics plus cost and inferred active time, optional task level (user-linked), all conserved; primary categories. |
| Behavior Graph | DONE (2026-11-28) | Lane layout by time, node/edge-kind filters, observed vs inferred, cycles-only, one node per file, details with evidence, jump to the event in the session replay, table alternative. |
| Waste Inspector | DONE | Filters, evidence/counter-evidence, explain, local labels, de-duplicated impact. |
| Progress Inspector | DONE (2026-11-28) | Bounds chart, streams, regressions, stalls, time view, and a jump from each observed point to its event in the session replay. |
| Prompt Doctor | DONE | Read-only audit and preview without duplicates. "Possibly lost rule" is shown as the list of removable lines. |
| Agent Arena | DONE (2026-11-28) | Results, comparisons, plan preview, free replay and manual-run import (P7-06/P7-07). |
| Optimization Lab | DONE (2026-11-28) | Candidates, diffs, estimated Pareto front, preview, verification status, measured Pareto (P8-01…04). |
| Reports & Wrapped | DONE (2026-11-28) | Week/month/all summary, PNG/SVG share card (aggregates only), redacted HTML/JSON/CSV downloads with CSV preview (G-13, ADR-0022). |
| Settings & Data Health | DONE (2026-11-28) | Capabilities, authorized roots, diagnostics, rescan, retention, purge with preview token, rebuild with missing-file warning (G-14, ADR-0023). Export = report/wrapped downloads. |
| Global filters | DONE (2026-11-28) | Agent, project, model and date filters live in the URL (top bar); session is chosen per page. |

### §4 Architecture and repository

| Item | Status | Note |
|---|---|---|
| Rust workspace, SQLite WAL, axum, React/Vite, UI embedded in the binary | DONE | |
| `crates/progress` | ADJUST | Progress lives in `crates/analysis/src/progress.rs`. It is kept there because the module boundary is the same and moving it would be churn (ADR-0020). |
| `crates/experiment` | DONE | |
| `crates/sdk` (versioned schemas, Rust trait, adapter example) | DONE | G-01, ADR-0024 |
| CHANGELOG.md, CONTRIBUTING.md | DONE | G-02 |
| `tests/{integration,security,perf}` | ADJUST | Integration and security tests live in each crate's `tests/`; the perf gate is `crates/bench/tests/perf_gate.rs`. |
| `benchmarks/{tasks,baselines,scenarios}` | PARTIAL | Scenarios are generated by `crates/bench`. Real tasks: P6-08. |

### §5 Data and accounting

| Item | Status |
|---|---|
| Codex + Claude adapters, dedup, cumulative handling, zst, archived sessions, golden fixtures, E1 vs ccusage | DONE |
| Incremental import, cursor + identity, copies, truncation | DONE |
| `watch` (P2-06) | DONE (polling, ADR-0021) |
| Canonical AIR JSONL import (§5.1) | DONE (G-03, ADR-0024) |
| Remaining fixtures: parallel requests, model switch, time-zone offsets, resume copies (P2-10) | DONE (claude_mixed; timestamps normalized to UTC) |
| Codex subagent linkage (P2-08) | DONE (observed `parent_thread_id`) |

### §6 Algorithms

| Item | Status |
|---|---|
| 6.1 Attribution tree, conservation, wall-time union | DONE, incl. primary categories (G-05) and the task level (P3-05) |
| 6.2 Behaviour graph, SCC cycles | DONE (graph-backed evidence P4-11 TODO) |
| 6.3 R01–R08 | DONE |
| 6.4 Progress | DONE (incl. time-to-first-pass, time-to-acceptance and recovery times, G-06) |
| 6.5 Arena: manifest, replay, comparisons | DONE |
| 6.5 Manual live import | DONE (P7-06) |
| 6.5 StrategyPatch | DONE (P8-01) |
| 6.6 Self-optimization (grid, Pareto, preview/apply/rollback) | DONE (P8-02/03); beam search not needed at the current candidate count |

### §7 CLI / API / storage

| Item | Status |
|---|---|
| CLI: demo, scan, dashboard, sessions, diagnose, flamegraph, prompt audit, report, benchmark plan/run/compare, doctor | DONE |
| CLI: optimize plan | DONE |
| CLI: watch | DONE |
| CLI: wrapped, `report --format csv` | DONE |
| CLI: data purge / rebuild / retention | DONE |
| API: health, capabilities, sessions, events, usage, flamegraph, graph, findings, progress, experiments | DONE |
| API: stream (SSE), watch | DONE (G-04) |
| API: wrapped, reports (html/json/csv) | DONE (G-13) |
| API: settings, data/purge, data/rebuild | DONE (G-14) |
| API: projects, OpenAPI document | DONE (G-07, ADR-0025) |
| SQLite: derived tables (findings, requests) | ADJUST: recomputed from events instead of stored, which §7 explicitly allows ("衍生資料可重建") |

### §8 Security

| Item | Status |
|---|---|
| Loopback, token, Host/Origin, CSP, no CORS, path confinement, no shell, cleared environment | DONE |
| Report channel and supported versions in SECURITY.md | Policy DONE; channel needs the published repository (G-08, BLOCKED) |
| License list (allowlist, completeness test) | DONE (G-09) |
| Dependency vulnerability scan | CI job added (`cargo audit`, `pnpm audit`); runs only after a push (BLOCKED) |
| Release checksums | BLOCKED (needs a release) |

### §9 Experiments

| ID | Status |
|---|---|
| E1 | DONE (real, aggregates only) |
| E2 / E4 / E5 | DONE (synthetic only) |
| E6 | Replay synthetic DONE; live BLOCKED (needs real tasks plus voluntary manual runs by the user) |
| E3 | DONE (synthetic; no annotator agreement by design, P4-09) |
| E7 robustness report | DONE (synthetic perturbations, G-10) |
| E8 performance | DONE on this machine (G-11); reference-hardware run open |
| 12 real coding tasks (P6-08) | TODO |
| Related work: remaining competitors | PARTIAL (P0-05) |

### §10 Gates

| Gate | Status |
|---|---|
| P0 | Code part DONE. Three-OS CI, release binaries, checksums and GIF are **BLOCKED** on push/release authorization and a recording. |
| V1.0 | Code complete for every gate that does not need the user (2026-11-28). Blocked on the user: push/release (three-OS CI, audits, binaries, checksums, report channel, GIF); web research for P0-04/P0-05; optional real-data evidence (labels, live E6, 12 real tasks). |

## 3. Re-prioritized remaining work (sequential, single Agent)

1. **P7-06** Manual live import: an `token-autopsy-runs/1` file that lists runs the user did by hand, each pointing at the agent's own session log. The logs are ingested and measured by the same pipeline. `benchmark import` stores them with runner `live-manual`.
2. **P7-07** Arena page: plan preview of stored manifests, plus starting a replay or import from the UI, limited to manifests registered from the CLI. The API never takes paths.
3. **Phase 8**: StrategyPatch (rule-based, from findings), constrained candidate search over replay, Pareto front, preview/apply/rollback on a copy, and the Optimization Lab page.
4. **Phase 9**:
   - `watch` + SSE + Live Monitor;
   - `wrapped`, CSV and PNG card;
   - `data purge` and Settings;
   - SDK crate;
   - Behavior Graph page;
   - task level;
   - E3/E7/E8;
   - CHANGELOG/CONTRIBUTING/SECURITY channel;
   - dependency and license audit.
5. Remaining Phase 2–4 items: P2-08, P2-10, P4-11, E1-02.

Still waiting on the user (not blockers for coding):
- push/release authorization;
- the name check (P0-04);
- optional real labels;
- optional manual live runs for real E6.

## Progress log

- 2026-11-28: P7-06, P7-07, P8-01…P8-04 and G-12 done (see TASKS.md).
- 2026-11-28: G-04 / P2-06 done: `watch`, SSE `/stream`, Live Monitor. 
- 2026-11-28: G-13 done: `wrapped`, CSV, PNG/SVG card, Reports & Wrapped page. 
- 2026-11-28: G-14 done: `data purge/rebuild/retention`, settings API, data management on the Settings page.
