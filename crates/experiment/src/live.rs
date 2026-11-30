//! Optional automated live runner (P7-09). Off by default: nothing here runs
//! unless the user passes the agent command and `--yes` on the CLI. The
//! development Agent never runs it against a real model; the tests use a fake
//! agent.
//!
//! For every planned run (the manifest's seeded schedule) it:
//! 1. copies the task repository into a fresh workspace (regular files only,
//!    no symlinks, `.git` skipped) and adds the arm's patch file as
//!    `AGENTS.md` and `CLAUDE.md`;
//! 2. starts the agent from a fixed argv (no shell) with the prompt as the
//!    last argument, the workspace as cwd, stdin/stdout/stderr discarded,
//!    and an environment cleared down to an allowlist (no API keys or other
//!    secrets are passed on);
//! 3. stops it at the wall-clock limit, or when the file `STOP` appears in
//!    the work folder (cancel); later runs are then not started.
//!
//! Token limits cannot be enforced inside a model call. They are applied
//! afterwards, when the sessions are imported (`benchmark import`), at
//! request boundaries, and over-limit runs are censored.
//!
//! Sessions are found by the salted fingerprint of the workspace path, which
//! the adapters record as the project of each session.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::manual::{ManualRun, RUNS_SCHEMA, RunsFile};
use crate::{Loaded, Slot, resolve_inside, schedule};

/// Environment variables passed to the agent. Everything else (API keys,
/// tokens, cloud credentials) is removed. The agent CLI still finds its own
/// login under the user's home folder.
pub const ENV_ALLOWLIST: &[&str] = &[
    "PATH",
    "PATHEXT",
    "HOME",
    "USERPROFILE",
    "HOMEDRIVE",
    "HOMEPATH",
    "APPDATA",
    "LOCALAPPDATA",
    "TEMP",
    "TMP",
    "TMPDIR",
    "SYSTEMROOT",
    "WINDIR",
    "COMSPEC",
    "LANG",
    "LC_ALL",
    "TERM",
    "USER",
    "USERNAME",
    "SHELL",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
];

/// Largest task repository that is copied (bytes, all files together).
pub const MAX_REPO_BYTES: u64 = 200 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct LiveConfig {
    /// Agent command and fixed arguments; the prompt is appended.
    pub agent_argv: Vec<String>,
    pub prompt: String,
    /// Baseline repository each workspace is copied from.
    pub task_repo: PathBuf,
    /// Folder for the workspaces and the `STOP` file.
    pub workdir: PathBuf,
    pub timeout: Duration,
    /// Stop after this many runs (the rest stay planned, not run).
    pub max_runs: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LiveRun {
    pub seq: u32,
    pub arm_id: String,
    pub repeat: u32,
    pub workspace: String,
    /// `finished`, `timed_out`, `cancelled`, `not_started` or `failed_to_start`.
    pub outcome: &'static str,
    pub exit_code: Option<i32>,
    pub wall_ms: u64,
}

/// The environment the agent gets: the allowlisted subset of `vars`.
pub fn child_env(vars: impl IntoIterator<Item = (String, String)>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vars
        .into_iter()
        .filter(|(k, _)| ENV_ALLOWLIST.iter().any(|a| a.eq_ignore_ascii_case(k)))
        .collect();
    out.sort();
    out
}

/// Workspace folder name for one planned run.
pub fn workspace_name(loaded: &Loaded, slot: &Slot) -> String {
    let safe: String = loaded
        .manifest
        .experiment_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{safe}-{}-{:02}", slot.arm_id, slot.repeat + 1)
}

/// What a batch would do, for the preview shown before `--yes`.
pub fn preview(loaded: &Loaded, cfg: &LiveConfig) -> Vec<String> {
    let slots = schedule(&loaded.manifest);
    let n = cfg.max_runs.unwrap_or(slots.len()).min(slots.len());
    let mut lines = vec![
        format!("agent argv: {:?} + [prompt]", cfg.agent_argv),
        format!("prompt: {:?}", cfg.prompt),
        format!(
            "{n} of {} planned runs, each in a fresh copy of {} under {}",
            slots.len(),
            cfg.task_repo.display(),
            cfg.workdir.display()
        ),
        format!(
            "per run: wall-clock limit {} s; stdin/stdout/stderr discarded; environment limited to {}",
            cfg.timeout.as_secs(),
            ENV_ALLOWLIST.join(", ")
        ),
        format!("cancel: create {}", cfg.workdir.join("STOP").display()),
        "This starts your agent CLI, which uses your model quota or money.".to_owned(),
    ];
    for s in slots.iter().take(n) {
        lines.push(format!(
            "  run {:>3}: arm {} #{}",
            s.seq + 1,
            s.arm_id,
            s.repeat + 1
        ));
    }
    lines
}

fn copy_repo(src: &Path, dst: &Path, budget: &mut u64) -> Result<(), String> {
    std::fs::create_dir_all(dst).map_err(|e| format!("{}: {e}", dst.display()))?;
    let entries = std::fs::read_dir(src).map_err(|e| format!("{}: {e}", src.display()))?;
    for e in entries {
        let e = e.map_err(|e| e.to_string())?;
        let name = e.file_name();
        if name == ".git" {
            continue;
        }
        let ft = e.file_type().map_err(|e| e.to_string())?;
        let to = dst.join(&name);
        if ft.is_symlink() {
            continue;
        } else if ft.is_dir() {
            copy_repo(&e.path(), &to, budget)?;
        } else if ft.is_file() {
            let len = e.metadata().map_err(|e| e.to_string())?.len();
            *budget = budget
                .checked_sub(len)
                .ok_or_else(|| format!("task repository is larger than {MAX_REPO_BYTES} bytes"))?;
            std::fs::copy(e.path(), &to).map_err(|e| format!("{}: {e}", to.display()))?;
        }
    }
    Ok(())
}

/// Creates the fresh workspace for one run. Fails if it already exists.
pub fn prepare_workspace(
    loaded: &Loaded,
    cfg: &LiveConfig,
    slot: &Slot,
) -> Result<PathBuf, String> {
    let ws = cfg.workdir.join(workspace_name(loaded, slot));
    if ws.exists() {
        return Err(format!(
            "{} already exists: every run needs a fresh workspace",
            ws.display()
        ));
    }
    let mut budget = MAX_REPO_BYTES;
    copy_repo(&cfg.task_repo, &ws, &mut budget)?;
    let arm = loaded
        .manifest
        .arms
        .iter()
        .find(|a| a.arm_id == slot.arm_id)
        .ok_or("arm not in manifest")?;
    if let Some(p) = &arm.patch {
        let text = std::fs::read(resolve_inside(&loaded.dir, p)?).map_err(|e| e.to_string())?;
        for name in ["AGENTS.md", "CLAUDE.md"] {
            std::fs::write(ws.join(name), &text).map_err(|e| e.to_string())?;
        }
    }
    Ok(ws)
}

fn stop_requested(cfg: &LiveConfig) -> bool {
    cfg.workdir.join("STOP").exists()
}

/// Runs the agent once in `ws` and waits for it, the time limit or a cancel.
pub fn run_agent(cfg: &LiveConfig, ws: &Path) -> (&'static str, Option<i32>, u64) {
    let Some((program, args)) = cfg.agent_argv.split_first() else {
        return ("failed_to_start", None, 0);
    };
    let start = Instant::now();
    let child = Command::new(program)
        .args(args)
        .arg(&cfg.prompt)
        .current_dir(ws)
        .env_clear()
        .envs(child_env(std::env::vars()))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(_) => return ("failed_to_start", None, 0),
    };
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return (
                    "finished",
                    status.code(),
                    start.elapsed().as_millis() as u64,
                );
            }
            Ok(None) => {}
            Err(_) => break,
        }
        let outcome = if stop_requested(cfg) {
            Some("cancelled")
        } else if start.elapsed() >= cfg.timeout {
            Some("timed_out")
        } else {
            None
        };
        if let Some(o) = outcome {
            let _ = child.kill();
            let _ = child.wait();
            return (o, None, start.elapsed().as_millis() as u64);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    let _ = child.wait();
    ("failed_to_start", None, start.elapsed().as_millis() as u64)
}

/// Runs the batch in schedule order. `progress` is called after each run.
pub fn run_batch(
    loaded: &Loaded,
    cfg: &LiveConfig,
    mut progress: impl FnMut(&LiveRun),
) -> Result<Vec<LiveRun>, String> {
    if cfg.agent_argv.is_empty() {
        return Err("no agent command given".into());
    }
    if !cfg.task_repo.is_dir() {
        return Err(format!("{} is not a folder", cfg.task_repo.display()));
    }
    std::fs::create_dir_all(&cfg.workdir).map_err(|e| e.to_string())?;
    let slots = schedule(&loaded.manifest);
    let limit = cfg.max_runs.unwrap_or(slots.len());
    let mut out = Vec::new();
    let mut stopped = false;
    for (i, slot) in slots.iter().enumerate() {
        let mut run = LiveRun {
            seq: slot.seq,
            arm_id: slot.arm_id.clone(),
            repeat: slot.repeat,
            workspace: String::new(),
            outcome: "not_started",
            exit_code: None,
            wall_ms: 0,
        };
        if !stopped && i < limit && !stop_requested(cfg) {
            let ws = prepare_workspace(loaded, cfg, slot)?;
            run.workspace = ws.display().to_string();
            let (outcome, code, ms) = run_agent(cfg, &ws);
            run.outcome = outcome;
            run.exit_code = code;
            run.wall_ms = ms;
            stopped = outcome == "cancelled";
        }
        progress(&run);
        out.push(run);
    }
    Ok(out)
}

/// The project fingerprint a session started in `ws` gets.
pub fn workspace_project(store: &token_autopsy_store::Store, ws: &str) -> String {
    store.fingerprint(
        "cwd",
        &[&token_autopsy_adapters::fingerprint::norm_path(ws)],
    )
}

/// Builds a runs file from a finished batch: each run that started is matched
/// to the one session whose project is its workspace. Runs with no session,
/// or with more than one, are left out (they import as cancelled) and listed
/// in the second return value.
pub fn runs_file(
    store: &token_autopsy_store::Store,
    manifest_rel: &str,
    runs: &[LiveRun],
) -> Result<(RunsFile, Vec<String>), String> {
    let mut matched = Vec::new();
    let mut notes = Vec::new();
    for r in runs.iter().filter(|r| !r.workspace.is_empty()) {
        let f = token_autopsy_store::Filter {
            project: Some(workspace_project(store, &r.workspace)),
            ..Default::default()
        };
        let sessions = store.sessions(&f).map_err(|e| e.to_string())?;
        match sessions.as_slice() {
            [one] => matched.push(ManualRun {
                arm_id: r.arm_id.clone(),
                session_id: Some(one.session_id.clone()),
                trace: None,
                workspace: Some(r.workspace.clone()),
                verified: None,
            }),
            [] => notes.push(format!(
                "run {} (arm {}): no session found for its workspace; scan the agent's logs first",
                r.seq + 1,
                r.arm_id
            )),
            many => notes.push(format!(
                "run {} (arm {}): {} sessions share its workspace; add the right one by hand",
                r.seq + 1,
                r.arm_id,
                many.len()
            )),
        }
    }
    Ok((
        RunsFile {
            schema: RUNS_SCHEMA.into(),
            manifest: manifest_rel.to_owned(),
            provider: None,
            runs: matched,
        },
        notes,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_not_passed_to_the_agent() {
        let vars = [
            ("PATH", "/bin"),
            ("HOME", "/home/u"),
            ("ANTHROPIC_API_KEY", "sk-secret"),
            ("OPENAI_API_KEY", "sk-secret"),
            ("GITHUB_TOKEN", "ghp"),
            ("AWS_SECRET_ACCESS_KEY", "x"),
            ("Path", "C:/Windows"),
        ]
        .map(|(k, v)| (k.to_owned(), v.to_owned()));
        let env = child_env(vars);
        let keys: Vec<&str> = env.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["HOME", "PATH", "Path"]);
        assert!(env.iter().all(|(_, v)| !v.contains("secret")));
    }
}
