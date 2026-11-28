# Contributing to Token Autopsy

Thanks for helping. Token Autopsy is a local-first profiler for AI coding agents. Correctness, privacy and reproducibility come before features.

## Ground rules

- **No private data in the repository.** Fixtures are synthetic or explicitly authorized and de-identified. Never commit real session logs, prompts, file paths or secrets, not even "just for a test".
- **Unknown is not zero.** If a value is missing, count it as unknown. Never default it to 0.
- **No network in the product.** No telemetry, CDN, cloud API or LLM client. `crates/cli/tests/offline.rs` fails if an HTTP client or LLM crate enters `Cargo.lock`.
- **Never execute log content.** Logs are data: no `eval`, no shell, no commands taken from logs.
- **Claims need evidence.** Benchmarks go to `benchmarks/results` with their command, seed and environment. Synthetic results are labelled synthetic.

## Setup and checks

You need Rust (see `rust-toolchain.toml`), Node 20+ and pnpm (for the Web Studio).

```powershell
scripts/check.ps1
```

On macOS and Linux, run `scripts/check.sh`. Both run web lint, typecheck, unit tests and build, then `cargo fmt --check`, `cargo clippy -D warnings` and `cargo test --workspace`. They finish with a release build and the Playwright E2E tests against the real binary on demo data. A pull request must pass all of them.

## Adding an adapter (a new agent)

1. Read `docs/adapters/` and the `Adapter` trait in `crates/adapters/src/lib.rs`. An adapter turns raw log lines into AIR events and usage. It is stateful across chunks, so incremental import works.
2. Declare **capabilities** honestly: `observed`, `partial` or `unavailable` for each data kind.
3. Add synthetic fixtures under `fixtures/synthetic/<agent>/`: normal, cumulative or snapshot usage, duplicates/stream updates, truncation, missing values and cache fields. Then add the **hand-computed** expected totals in `fixtures/expected/<name>.json`. Expected values must be computed by hand, not copied from the code's output.
4. Add the case to `crates/store/tests/golden.rs`. It must pass the golden, re-import, incremental, copy and truncation tests.
5. Document the format and its version in `docs/adapters/`.

## Adding a fixture

Keep fixtures small and readable. For each new case, write in the expected file why each total is what it is. Use obviously fake IDs (`syn-…`) and contents.

## Adding or changing a waste rule

1. Rules live in `crates/analysis/src/diagnose.rs`. Each finding needs `evidence`, `counterevidence`, a `confidence_basis`, and `limitations`. Severity and confidence are separate.
2. A rule must abstain or downgrade when key data is missing.
3. Add positive, negative (hard negative) and unknown scenarios to the synthetic benchmark (`crates/bench`), then re-run E2/E5. Do not tune thresholds on the holdout set.
4. Bump `RULE_VERSION` when results can change.

## Privacy checklist for every change

- [ ] No prompt, tool argument, tool output or path is stored or exported by default.
- [ ] Exports stay redacted by default, and CSV cells are formula-safe.
- [ ] New API endpoints go through the token, Host and Origin middleware. GET has no side effects.
- [ ] Demo data stays labelled DEMO and is never mixed with local data.

## Commits and pull requests

- Keep each pull request to one vertical slice: the change, its tests, its docs (README, `docs/`, ADR in `DECISIONS.md` when a design choice is made), and a `CHANGELOG.md` line.
- Describe how you verified the change: commands and results.

## Good first issues

- More synthetic hard-negative scenarios for R01–R06.
- zh-TW wording review of the Web Studio (`apps/web/src/i18n.ts`).
- Adapter research notes for another agent CLI (documentation only: format, versions, where logs live).

## Reporting security issues

See [SECURITY.md](SECURITY.md). Please do not open public issues for vulnerabilities.
