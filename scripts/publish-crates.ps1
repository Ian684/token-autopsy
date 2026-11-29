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
    # 0.1.0 shipped a build older than the last web change (pre-rename
    # help text). Refuse a stale build for a real upload.
    $built = (Get-Item apps/web/dist/index.html).LastWriteTimeUtc
    $changed = [datetime]::Parse((git log -1 --format=%cI -- apps/web/src apps/web/index.html)).ToUniversalTime()
    if ($changed -gt $built) {
        $msg = "apps/web/dist ($built UTC) is older than the last web source change ($changed UTC); rebuild it (pnpm build)"
        if ($Publish) { throw $msg } else { Write-Warning $msg }
    } else {
        Write-Warning 'pnpm not found: using the existing apps/web/dist build (newer than the last web change)'
    }
} elseif ($Publish) {
    throw 'pnpm not found and no apps/web/dist: the published crate would have no Web Studio'
} else {
    Write-Warning 'pnpm not found and no apps/web/dist: packaging without the Web Studio'
}
$dest = 'crates/server/web-dist'
if (Test-Path $dest) { Remove-Item -Recurse -Force $dest }
Copy-Item -Recurse apps/web/dist $dest

# A previous dry run leaves packaged and extracted copies of the same version
# behind (~/.cargo/registry/src), which cargo would reuse
# instead of the current sources.
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' }
Get-ChildItem (Join-Path $cargoHome 'registry/src') -Directory -ErrorAction SilentlyContinue |
    ForEach-Object { Get-ChildItem $_.FullName -Directory -Filter 'token-autopsy-*' } |
    Remove-Item -Recurse -Force

# 3. Package every crate in dependency order and build each package in
#    isolation (cargo resolves the not-yet-published siblings locally).
# Verification builds go to their own folder: cargo never rebuilds a registry
# crate of an unchanged version, so a shared target/ would reuse stale builds.
$env:CARGO_TARGET_DIR = Join-Path (Get-Location) 'target/publish-check'
if (Test-Path $env:CARGO_TARGET_DIR) { Remove-Item -Recurse -Force $env:CARGO_TARGET_DIR }
$cargoArgs = @('publish', '--workspace', '--exclude', 'token-autopsy-bench', '--locked', '--allow-dirty')
if (-not $Publish) { $cargoArgs += '--dry-run' }
cargo @cargoArgs
if ($LASTEXITCODE -ne 0) { throw 'cargo publish failed' }
if ($Publish) { 'Published. Check https://crates.io/crates/token-autopsy' } else { 'Dry run OK: nothing was uploaded.' }
