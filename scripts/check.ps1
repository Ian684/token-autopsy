# Cross-platform check entry point (Windows). Mirrors scripts/check.sh.
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
function Invoke-Step($name, [scriptblock]$cmd) {
    Write-Host "==> $name"
    & $cmd
    if ($LASTEXITCODE -ne 0) { Write-Host "FAILED: $name"; exit 1 }
}
# Web Studio first, so the Rust build embeds the current UI.
if (Get-Command pnpm -ErrorAction SilentlyContinue) {
    Push-Location apps/web
    Invoke-Step 'web install (frozen lockfile)' { pnpm install --frozen-lockfile }
    Invoke-Step 'web typecheck' { pnpm typecheck }
    Invoke-Step 'web test' { pnpm test }
    Invoke-Step 'web build' { pnpm build }
    Pop-Location
} else {
    Write-Host 'pnpm not found: skipping Web Studio checks (the API still builds and is tested).'
}
Invoke-Step 'fmt'    { cargo fmt --all -- --check }
Invoke-Step 'clippy' { cargo clippy --workspace --all-targets -- -D warnings }
Invoke-Step 'test'   { cargo test --workspace }
Write-Host 'All checks passed.'
