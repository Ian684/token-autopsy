# Packages (and, with -Publish, uploads) the token-autopsy crates to crates.io.
#
#   pwsh scripts/publish-crates.ps1            # dry run: package and build every crate, upload nothing
#   pwsh scripts/publish-crates.ps1 -Publish   # real upload; needs `cargo login` first
#
# Publishing is irreversible: a version can be yanked but never deleted or
# re-uploaded. token-autopsy-bench is never published (publish = false).
param([switch]$Publish)
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')

# 1. The crate copies of embedded repository files must be current.
python scripts/sync-crate-assets.py
if ($LASTEXITCODE -ne 0) { throw 'sync-crate-assets failed' }

# 2. Build the Web Studio and copy it into the server crate, so the packaged
#    crate embeds the UI (apps/web/dist is outside the crate).
if (Get-Command pnpm -ErrorAction SilentlyContinue) {
    Push-Location apps/web
    pnpm install --frozen-lockfile
    if ($LASTEXITCODE -ne 0) { throw 'pnpm install failed' }
    pnpm build
    if ($LASTEXITCODE -ne 0) { throw 'pnpm build failed' }
    Pop-Location
} elseif (Test-Path apps/web/dist/index.html) {
    Write-Warning 'pnpm not found: using the existing apps/web/dist build'
} elseif ($Publish) {
    throw 'pnpm not found and no apps/web/dist: the published crate would have no Web Studio'
} else {
    Write-Warning 'pnpm not found and no apps/web/dist: packaging without the Web Studio'
}
$dest = 'crates/server/web-dist'
if (Test-Path $dest) { Remove-Item -Recurse -Force $dest }
Copy-Item -Recurse apps/web/dist $dest

# 3. Package every crate in dependency order and build each package in
#    isolation (cargo resolves the not-yet-published siblings locally).
$cargoArgs = @('publish', '--workspace', '--exclude', 'token-autopsy-bench', '--locked', '--allow-dirty')
if (-not $Publish) { $cargoArgs += '--dry-run' }
cargo @cargoArgs
if ($LASTEXITCODE -ne 0) { throw 'cargo publish failed' }
if ($Publish) { 'Published. Check https://crates.io/crates/token-autopsy' } else { 'Dry run OK: nothing was uploaded.' }
