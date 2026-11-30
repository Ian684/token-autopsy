# Releasing

`.github/workflows/release.yml` builds and packages the binaries. Publishing is authorized by the maintainer (ADR-0027): a version tag publishes once every build and smoke test passes.

## Dry run (nothing is published)

Run it from **Actions → release → Run workflow**. A push to `main` that changes the workflow file also triggers a dry run.

For Linux x86_64, macOS arm64, macOS x86_64 (cross-compiled, smoke-tested through Rosetta when available) and Windows x86_64, the workflow:
1. builds with the Web Studio embedded;
2. smoke-tests the binary: `--version`, `demo`, and `doctor` must report `network: none`;
3. packages the binary with LICENSE, README, CHANGELOG and THIRD_PARTY_LICENSES;
4. uploads each archive and its `.sha256` as workflow artifacts.

## Release

1. Set `version` in the root `Cargo.toml`, and move the `[Unreleased]` notes in CHANGELOG.md to the new version. Commit both.
2. Push a tag that matches the version exactly, for example `v0.1.0`. A mismatched tag fails the build.
3. The workflow builds and smoke-tests all three targets. Only if every build passes does it check `sha256sum -c` and publish the GitHub Release, with the archives, `SHA256SUMS`, and notes taken from that version's CHANGELOG section.
4. Afterwards, download one archive, verify it against `SHA256SUMS`, and run `token-autopsy demo`.

## Not done here

- No npm publishing. crates.io: `scripts/publish-crates.ps1` dry-runs all nine crates; `-Publish` uploads them after `cargo login` (the maintainer decides, as an upload cannot be undone). 0.1.0 was published on 2026-11-29 and 0.1.1 on 2026-11-30. The account needs a verified email, and crates.io rate-limits new crates (about one per 10 min after the first five), so a first publish of all nine takes about 40 min; later versions are not limited this way.
- No code signing or notarization. macOS may ask users to allow the unsigned binary.
