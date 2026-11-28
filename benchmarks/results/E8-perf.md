# E8 performance (synthetic, 2026-11-28)

The raw numbers are in `E8-perf.json`. Reproduce them with:

```powershell
cargo run --release -p token-autopsy-bench -- --perf --write
```

The input is a synthetic Claude Code log, streamed from a generator. It cycles through sessions of 400 tool steps: reads, searches, edits, failing and passing `cargo test`, `git status`, and a compaction every 200 steps. The import goes into a SQLite file (WAL) in the temp folder, as for a user. Each query is run 20 times after the import (warm), and p50/p95 are taken over those runs.

**Machine:** Windows 11, x86_64, 16 logical CPUs, release build at commit 1165bef plus the changes below.

The log was on C:, the database in the temp folder on C:. Another project was building on the same machine at the time, so the numbers are conservative.

## Results

| Events | Log lines | First import | Events/s | Re-import | DB size | Peak RSS |
|---|---|---|---|---|---|---|
| 998 | 666 | 0.04 s | 24,460 | 0.00 s | 0.6 MiB | 16 MiB |
| 99,874 | 66,666 | 2.54 s | 39,312 | 0.00 s | 50 MiB | 49 MiB |
| 998,755 | 666,667 | 39.4 s | 25,344 | 0.00 s | 507 MiB | 52 MiB |

Warm query latency, p50 / p95 in ms:

| Query | 1k | 100k | 1M |
|---|---|---|---|
| usage totals (all) | 0.17 / 0.21 | 15.3 / 15.8 | 156 / 161 |
| session list (all) | 0.43 / 0.51 | 55.7 / 56.1 | 585 / 592 |
| flame graph (one session) | 0.50 / 0.71 | 4.2 / 4.6 | 47 / 49 |
| waste rules (one session) | 2.8 / 3.2 | 11.1 / 11.9 | 116 / 119 |

- **Re-import** of an unchanged file reads nothing: the cursor is at the end of the file. The benchmark asserts that it adds no rows.
- **Peak RSS** is the process peak (Windows `PeakWorkingSet64`). It is cumulative across the three sizes, which run in one process.

## Against the §9 engineering targets

| Target (reference machine: 4-core, 16 GB, SSD) | Measured here | Status |
|---|---|---|
| 100k metadata events, first import ≤ 30 s | 2.5 s | Met on this machine |
| Warm query p95 ≤ 500 ms at 100k | worst 56 ms (session list) | Met on this machine |
| Core RSS ≤ 512 MiB | 52 MiB at 1M | Met on this machine |
| 1M events without OOM | 1M imported, 52 MiB peak | Met |

This is not the 4-core reference machine, so the reference targets are not claimed as achieved; a run on reference hardware is still needed. At 1M events, the session list (585 ms) is above 500 ms. The target is stated for 100k, so this is reported, not hidden.

## What changed because of this benchmark

The first run showed the session list at **45 s** p50 for 1M events. It ran one usage query per session (N+1).

- `Store::sessions` now uses three grouped SQL queries: per-session event span and count, usage totals, and models in first-seen order.
- `Store::usage_totals` aggregates in SQL.

Both reproduce `UsageTotals::add` exactly: a value is unknown when NULL or negative, and `input_total` and `total` are known only when all their parts are. `usage_totals_sql_matches_rows` checks this against the row-by-row reference on every fixture, per provider, per session and with date filters.

Before → after at 1M events:

| Metric | Before | After |
|---|---|---|
| Session list | 45.0 s | 0.59 s |
| Usage totals | 615 ms | 156 ms |
| Peak RSS | 290 MiB | 52 MiB |

## Regression gate

`crates/bench/tests/perf_gate.rs` imports about 30k events in a debug build. It fails on order-of-magnitude regressions:

- import ≥ 60 s;
- re-import ≥ 10 s;
- any query with p95 ≥ 3 s.

The limits are wide on purpose, so CI machines of any speed pass.
