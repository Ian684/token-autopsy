# Releasing

`.github/workflows/release.yml` builds and packages the binaries. Publishing is always a person's decision.

## Dry run (nothing is published)

Run it from **Actions → release → Run workflow**. A push to `main` that changes the workflow file also triggers a dry run.

For Linux x86_64, macOS arm64 and Windows x86_64, the workflow:
1. builds with the Web Studio embedded;
2. smoke-tests the binary: `--version`, `demo`, and `doctor` must report `network: none`;
3. packages the binary with LICENSE, README, CHANGELOG and THIRD_PARTY_LICENSES;
4. uploads each archive and its `.sha256` as workflow artifacts.

## Release

1. Set `version` in the root `Cargo.toml`, and move the `[Unreleased]` notes in CHANGELOG.md to the new version. Commit both.
2. Push a tag that matches the version exactly, for example `v0.1.0`. A mismatched tag fails the build.
3. The workflow then creates a **draft** GitHub Release with the three archives and `SHA256SUMS`, and checks `sha256sum -c` before uploading.
4. Download an archive, verify it against `SHA256SUMS`, try `token-autopsy demo`, edit the notes, and press **Publish**.

## Not done here

- No crates.io or npm publishing.
- No code signing or notarization. macOS may ask users to allow the unsigned binary.
- No Intel macOS build. Add `x86_64-apple-darwin` on `macos-13` to the matrix if it is needed.
