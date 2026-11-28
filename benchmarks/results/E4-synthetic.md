# E4 progress: activity proxy vs acceptance evidence — synthetic only (2026-11-28)

**Read this first.** The 8 scenarios (`crates/bench/src/scenarios.rs`, `e4()`) and the method share an author. This shows the method behaves as designed and that an activity proxy has predictable failure modes. It is not a measurement on real tasks. Reproduce: `cargo run -p token-autopsy-bench --release -- --write` (raw data in `E4-synthetic.json`; gate: `cargo test -p token-autopsy-bench`).

Spec: two required checks with equal weight, `cargo build` and `cargo test`, matched against the agent's own runs (`observe`).

**Activity proxy:** the share of the session's edits completed so far, as used by LOC- or commit-count-based "progress". It ends at 100% whenever there was any edit, it never goes down, and it always produces a number.

| Scenario | Truth (final, accepted, regressions) | Acceptance evidence | Proxy |
|---|---|---|---|
| steady_success | 1.0, yes, 0 | 1.0, yes, 0 | 1.0 |
| busy_no_progress (12 edits, tests never pass) | 0.5, no, 0 | 0.5, no, 0 | **1.0 ("done")** |
| regression (accepted, then broken) | 0.5, yes, 1 | 0.5, yes, 1 | **1.0, 0 regressions** |
| recover_after_regression | 1.0, yes, 1 | 1.0, yes, 1 | 1.0, 0 regressions |
| no_checks_run (edits only) | unknown | **N/A** | **1.0 (invented)** |
| build_only (tests never run) | lower 0.5 | 0.5–1.0 | **1.0** |
| late_success | 1.0, yes, 0 | 1.0, yes, 0 | 1.0 |
| big_refactor_breaks | 0.5, yes, 1 | 0.5, yes, 1 | **1.0, 0 regressions** |

| Measure | Acceptance evidence | Activity proxy |
|---|---|---|
| Mean absolute error of the final value | 0.00 | 0.29 |
| False "done" (≥0.99 while not fully passing or unknown) | 0 | 5 |
| Regressions found | 3 / 3 | 0 / 3 |
| Values invented where nothing was verified | 0 | 1 |
| Agrees on "accepted" | 8 / 8 | 5 / 8 |

Limitations: the scenarios are synthetic Claude-format traces only; real tasks with frozen specs and baselines are still to come (§9 asks for ≥12). Observed pass/fail depends on the agent tool's error flag or exit code.
