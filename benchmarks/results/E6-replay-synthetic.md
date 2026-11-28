# E6 (replay, synthetic): Agent Arena pipeline check

**What this is:** the Arena machinery (manifest, seeded schedule, replay runner, limits, comparison) run end to end on 24 **synthetic** traces.
**What this is not:** evidence that any strategy saves tokens. The traces come from a generator, and the difference between the arms was written into it. Real E6 needs live runs on frozen tasks (TASKS P7-06, P7-08), which are not done.

Reproduce:

```
cargo run -p token-autopsy-bench -- --export-arena    # regenerates fixtures/synthetic/arena (seed 2026)
token-autopsy benchmark demo --json                   # or: benchmark run fixtures/synthetic/arena/manifest.json
```

Setup:

- Manifest `arena-demo`.
- 12 repeats × 2 arms, interleaved, seed 7.
- Per-run limit: 400,000 known tokens.
- Quality gate: margin 5 points, pre-registered, ≥ 10 runs per arm.
- Acceptance: `cargo build` (weight 1) and `cargo test` (weight 3), both required, matched against the agent's own runs.

| | A (baseline: original instructions) | B (candidate: read once, fix before re-testing) |
|---|---|---|
| Runs (all count in the success rate) | 12: 10 succeeded, 1 failed, 1 censored | 12: 11 succeeded, 1 failed |
| Success rate (Wilson 95%) | 83% (55–95%) | 92% (65–99%) |
| Known tokens per run, median [IQR] | 288,880 [274,800–325,730] | 98,700 [98,700–137,020] |
| Tokens to acceptance, successes only | 288,880 [232,560–288,880], n=10 | 98,700 [98,700–137,020], n=11 |
| Regressions | 1 | 0 |
| Cost | N/A (synthetic model is not priced) | N/A |

- Δ median tokens (B − A): **−190,180**. Bootstrap 95% CI: −232,720 to −151,860 (2,000 resamples, seed 7).
- Savings ratio of the recorded traces: 65.8%.
- **Verdict: `observed_trend`.** A replay can never yield "verified improvement".

Checks the run demonstrates (all covered by tests in `crates/experiment/tests/replay.rs`):

- Failed and censored runs stay in the denominator.
- The censored run's tokens (420,320) exceed the 400,000 limit by the one request that crossed it, and the run is labelled accordingly.
- Replayed tokens equal a normal import of the same trace.
- Cancellation and the batch budget record the remaining runs as `cancelled`.
- A changed trace changes the manifest ID.
- A corrupt trace becomes an `unverified` run with zero evidence, not a crash.