#!/usr/bin/env sh
# Cross-platform check entry point (Linux/macOS). Mirrors scripts/check.ps1.
set -eu
cd "$(dirname "$0")/.."
# Web Studio first, so the Rust build embeds the current UI.
if command -v pnpm >/dev/null 2>&1; then
  (cd apps/web && echo "==> web" && pnpm install --frozen-lockfile && pnpm typecheck && pnpm test && pnpm build)
else
  echo "pnpm not found: skipping Web Studio checks (the API still builds and is tested)."
fi
echo "==> fmt";    cargo fmt --all -- --check
echo "==> clippy"; cargo clippy --workspace --all-targets -- -D warnings
echo "==> test";   cargo test --workspace
echo "All checks passed."
