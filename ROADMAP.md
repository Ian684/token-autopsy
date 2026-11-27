# ROADMAP

Follows AGENTS.md §11. The gates are in §10.

| Phase | Deliverable | Unlock condition | State |
|---|---|---|---|
| 0 Discovery | Environment, name/competitor check, capabilities, threat model, ADRs/TASKS | Fixtures for both sources, limitations, contracts | IN_PROGRESS |
| 1 Foundation | Workspace/CI/AIR/SQLite/CLI | Round-trip, migration, smoke on 3 OSes | TODO |
| 2 Ingestion | Codex + Claude adapters, accounting, watch | E1/E7, idempotence, missing values | TODO |
| 3 Profiler | Request tree / flame graph / timeline / report | Conservation, CLI drill-down, demo | TODO |
| 4 Diagnostics | State graph, R01–R06, annotation | E2/E3/E5, counterexamples, evidence | TODO |
| 5 P0 Release | Web, P0 pages, install, README | P0 gates (no release without authorization) | TODO |
| 6 Progress | AcceptanceSpec, R07–R08, Prompt Doctor | E4 | TODO |
| 7 Experiments | Arena, manifest, replay/live runner, isolation | Replay E2E, permissions/budget/cancel | TODO |
| 8 Optimizer | StrategyPatch, search, Pareto, A/B | E6, quality gate, rollback | TODO |
| 9 V1.0 | Remaining UI, Wrapped, SDK, performance, security, docs | V1.0 gates | TODO |
| 10 P2 | More adapters, IDE, desktop | Separate contracts | TODO |
