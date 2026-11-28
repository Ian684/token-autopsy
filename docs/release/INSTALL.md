# Install and uninstall

Token Autopsy has not been released yet. No binaries, package-manager entries or `cargo install token-autopsy` from crates.io exist, so this page only describes building from source. It will gain release instructions when a release exists (TASK P5-08).

## Build from source

Requirements:
- Rust (version pinned in `rust-toolchain.toml`);
- for the embedded Web Studio, Node 20+ and pnpm.

```powershell
git clone https://github.com/Ian684/token-autopsy.git
```

```powershell
cd token-autopsy/apps/web; pnpm install --frozen-lockfile; pnpm build; cd ../..
```

```powershell
cargo install --path crates/cli --locked
```

This installs the `token-autopsy` binary into Cargo's bin folder (`~/.cargo/bin`). If you skip the web build, `dashboard` still serves the API but not the Web Studio.

Try it without reading any of your data:

```powershell
token-autopsy demo
```

```powershell
token-autopsy dashboard --demo
```

No API key, account or network connection is needed at any point.

## Where data lives

`token-autopsy doctor` prints the database path. By default it is the OS data folder:
- Windows: `%LOCALAPPDATA%\token-autopsy\token-autopsy\data\token-autopsy.db`
- macOS: `~/Library/Application Support/dev.token-autopsy.token-autopsy/token-autopsy.db`
- Linux: `$XDG_DATA_HOME/token-autopsy/token-autopsy.db`, usually `~/.local/share/token-autopsy/`

You can override it with `--db FILE` or `TOKEN_AUTOPSY_DB`. The database holds counts, event metadata, salted fingerprints, your labels, specs and experiments. It never holds prompts, tool arguments or outputs. Your agent log files are only read, never changed.

## Uninstall

1. Optionally delete Token Autopsy's data first. Run `token-autopsy data purge --everything` to see what would be deleted, then add `--yes` to delete exactly that. Your agent logs are not touched.
2. Remove the binary:

   ```powershell
   cargo uninstall token-autopsy
   ```

3. Delete the database folder shown by `token-autopsy doctor`, including the `-wal` and `-shm` files next to the database.

Token Autopsy installs no services, hooks, scheduled tasks or global settings, so nothing else is left behind.
