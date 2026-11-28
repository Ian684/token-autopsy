# Cross-platform check entry point (Windows). Mirrors scripts/check.sh.
# Order: web checks + build (so the binary embeds the current UI), Rust checks,
# release build, then end-to-end tests against the real binary.
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
function Invoke-Step($name, [scriptblock]$cmd) {
    Write-Host "==> $name"
    & $cmd
    if ($LASTEXITCODE -ne 0) { Write-Host "FAILED: $name"; exit 1 }
}
$web = [bool](Get-Command pnpm -ErrorAction SilentlyContinue)
if ($web) {
    Push-Location apps/web
    Invoke-Step 'web install (frozen lockfile)' { pnpm install --frozen-lockfile }
    Invoke-Step 'web lint' { pnpm lint }
    Invoke-Step 'web typecheck' { pnpm typecheck }
    Invoke-Step 'web unit tests' { pnpm test }
    Invoke-Step 'web build' { pnpm build }
    Pop-Location
} else {
    Write-Host 'pnpm not found: skipping Web Studio checks (the API still builds and is tested).'
}
Invoke-Step 'fmt'    { cargo fmt --all -- --check }
Invoke-Step 'clippy' { cargo clippy --workspace --all-targets -- -D warnings }
Invoke-Step 'test'   { cargo test --workspace }
if ($web -and $env:SKIP_E2E -ne '1') {
    Invoke-Step 'release build' { cargo build --release -p token-autopsy }
    Push-Location apps/web
    Invoke-Step 'web e2e (real binary, demo data)' { pnpm e2e }
    Pop-Location
}
Write-Host 'All checks passed.'
