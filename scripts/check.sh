#!/usr/bin/env sh
# Cross-platform check entry point (Linux/macOS). Mirrors scripts/check.ps1.
set -eu
cd "$(dirname "$0")/.."
web=0
if command -v pnpm >/dev/null 2>&1; then
  web=1
  (cd apps/web && echo "==> web" && pnpm install --frozen-lockfile && pnpm lint && pnpm typecheck && pnpm test && pnpm build)
else
  echo "pnpm not found: skipping Web Studio checks (the API still builds and is tested)."
fi
echo "==> fmt";    cargo fmt --all -- --check
echo "==> clippy"; cargo clippy --workspace --all-targets -- -D warnings
echo "==> test";   cargo test --workspace
if [ "$web" = 1 ] && [ "${SKIP_E2E:-0}" != 1 ]; then
  echo "==> e2e"
  cargo build --release -p token-autopsy
  (cd apps/web && pnpm e2e)
fi
echo "All checks passed."
