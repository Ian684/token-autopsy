# Install and uninstall

AgentDoctor has not been released yet. No binaries, package-manager entries or `cargo install agentdoctor` from crates.io exist, so this page only describes building from source. It will gain release instructions when a release exists (TASK P5-08).

## Build from source

Requirements:
- Rust (version pinned in `rust-toolchain.toml`);
- for the embedded Web Studio, Node 20+ and pnpm.

```powershell
git clone <repository> agentdoctor
```

```powershell
cd agentdoctor/apps/web; pnpm install --frozen-lockfile; pnpm build; cd ../..
```

```powershell
cargo install --path crates/cli --locked
```

This installs the `agentdoctor` binary into Cargo's bin folder (`~/.cargo/bin`). If you skip the web build, `dashboard` still serves the API but not the Web Studio.

Try it without reading any of your data:

```powershell
agentdoctor demo
```

```powershell
agentdoctor dashboard --demo
```

No API key, account or network connection is needed at any point.

## Where data lives

`agentdoctor doctor` prints the database path. By default it is the OS data folder:
- Windows: `%LOCALAPPDATA%\agentdoctor\agentdoctor\data\agentdoctor.db`
- macOS: `~/Library/Application Support/dev.agentdoctor.agentdoctor/agentdoctor.db`
- Linux: `$XDG_DATA_HOME/agentdoctor/agentdoctor.db`, usually `~/.local/share/agentdoctor/`

You can override it with `--db FILE` or `AGENTDOCTOR_DB`. The database holds counts, event metadata, salted fingerprints, your labels, specs and experiments. It never holds prompts, tool arguments or outputs. Your agent log files are only read, never changed.

## Uninstall

1. Optionally delete AgentDoctor's data first. Run `agentdoctor data purge --everything` to see what would be deleted, then add `--yes` to delete exactly that. Your agent logs are not touched.
2. Remove the binary:

   ```powershell
   cargo uninstall agentdoctor
   ```

3. Delete the database folder shown by `agentdoctor doctor`, including the `-wal` and `-shm` files next to the database.

AgentDoctor installs no services, hooks, scheduled tasks or global settings, so nothing else is left behind.
