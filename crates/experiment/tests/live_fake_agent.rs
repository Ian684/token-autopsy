//! The optional live runner, exercised with a fake agent only: this test
//! binary itself, re-run with a filter that selects `fake_agent_entry`. The
//! fake reads `fake-mode` in its working directory to decide what to do.
//! No model is ever started.

use std::path::{Path, PathBuf};
use std::time::Duration;

use token_autopsy_experiment::live::{self, LiveConfig};

/// Acts as the agent when run inside a workspace (cwd has `fake-mode`);
/// a no-op in a normal test run (it is ignored there anyway).
#[test]
#[ignore]
fn fake_agent_entry() {
    let Ok(mode) = std::fs::read_to_string("fake-mode") else {
        return;
    };
    let env: Vec<String> = std::env::vars().map(|(k, _)| k).collect();
    std::fs::write("env.txt", env.join("\n")).unwrap();
    match mode.trim() {
        "solve" => std::fs::write("done.txt", "ok").unwrap(),
        "hang" => std::thread::sleep(Duration::from_secs(120)),
        other => panic!("unknown fake mode {other}"),
    }
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ta-live-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn setup(
    name: &str,
    mode: &str,
    repeats: u32,
) -> (PathBuf, live::LiveConfig, token_autopsy_experiment::Loaded) {
    let root = tmp(name);
    let exp = root.join("exp");
    std::fs::create_dir_all(exp.join("arms")).unwrap();
    std::fs::write(
        exp.join("spec.json"),
        r#"{"schema": "token-autopsy-acceptance/1", "task_id": "fake-task",
            "checks": [{"check_id": "done", "description": "d", "weight": 1, "required": true,
                        "observe": {"command": "python -m unittest"}}]}"#,
    )
    .unwrap();
    std::fs::write(exp.join("arms/B.md"), "# rules for B\n").unwrap();
    let manifest = serde_json::json!({
        "schema": "token-autopsy-experiment/1",
        "experiment_id": "fake-exp",
        "task": {"task_id": "fake-task", "baseline": "test", "acceptance": "spec.json"},
        "agent": {"name": "fake"},
        "arms": [{"arm_id": "A", "role": "baseline", "strategy": "none"},
                 {"arm_id": "B", "role": "candidate", "strategy": "rules", "patch": "arms/B.md"}],
        "repeats": repeats, "seed": 3
    });
    std::fs::write(exp.join("manifest.json"), manifest.to_string()).unwrap();
    let repo = root.join("repo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("fake-mode"), mode).unwrap();
    std::fs::write(repo.join("src/lib.txt"), "baseline").unwrap();
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::write(repo.join(".git/HEAD"), "x").unwrap();
    let loaded = token_autopsy_experiment::load(&exp.join("manifest.json")).unwrap();
    let exe = std::env::current_exe().unwrap();
    let cfg = LiveConfig {
        agent_argv: vec![
            exe.display().to_string(),
            "fake_agent_entry".into(),
            "--exact".into(),
            "--include-ignored".into(),
            "--test-threads=1".into(),
        ],
        prompt: "Read TASK.md".into(),
        task_repo: repo,
        workdir: root.join("work"),
        timeout: Duration::from_secs(60),
        max_runs: None,
    };
    (root, cfg, loaded)
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap_or_default()
}

#[test]
fn every_run_gets_a_fresh_workspace_with_its_arm_patch_and_no_secrets() {
    let (root, cfg, loaded) = setup("solve", "solve", 2);
    let runs = live::run_batch(&loaded, &cfg, |_| {}).unwrap();
    assert_eq!(runs.len(), 4);
    for r in &runs {
        assert_eq!(r.outcome, "finished", "{r:?}");
        assert_eq!(r.exit_code, Some(0));
        let ws = Path::new(&r.workspace);
        assert_eq!(read(&ws.join("done.txt")), "ok");
        assert_eq!(read(&ws.join("src/lib.txt")), "baseline");
        assert!(!ws.join(".git").exists(), ".git is not copied");
        let has_patch = ws.join("AGENTS.md").exists() && ws.join("CLAUDE.md").exists();
        assert_eq!(has_patch, r.arm_id == "B", "{r:?}");
        let env = read(&ws.join("env.txt"));
        assert!(!env.is_empty());
        for line in env.lines() {
            assert!(
                live::ENV_ALLOWLIST
                    .iter()
                    .any(|a| a.eq_ignore_ascii_case(line)),
                "{line} was passed to the agent"
            );
        }
    }
    // Workspaces are never reused.
    let err = live::run_batch(&loaded, &cfg, |_| {}).unwrap_err();
    assert!(err.contains("already exists"), "{err}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_run_over_the_time_limit_is_killed() {
    let (root, mut cfg, loaded) = setup("timeout", "hang", 1);
    cfg.timeout = Duration::from_millis(1500);
    cfg.max_runs = Some(1);
    let runs = live::run_batch(&loaded, &cfg, |_| {}).unwrap();
    assert_eq!(runs[0].outcome, "timed_out");
    assert!(runs[0].wall_ms < 30_000);
    assert_eq!(runs[1].outcome, "not_started", "max_runs stops the batch");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_stop_file_cancels_the_running_agent_and_the_rest() {
    let (root, cfg, loaded) = setup("cancel", "hang", 2);
    let stop = cfg.workdir.join("STOP");
    let t = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1500));
        std::fs::write(stop, "").unwrap();
    });
    let runs = live::run_batch(&loaded, &cfg, |_| {}).unwrap();
    t.join().unwrap();
    assert_eq!(runs[0].outcome, "cancelled");
    assert!(runs[1..].iter().all(|r| r.outcome == "not_started"));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_missing_agent_is_reported_not_retried() {
    let (root, mut cfg, loaded) = setup("missing", "solve", 1);
    cfg.agent_argv = vec!["token-autopsy-no-such-agent-binary".into()];
    let runs = live::run_batch(&loaded, &cfg, |_| {}).unwrap();
    assert!(runs.iter().all(|r| r.outcome == "failed_to_start"));
    let _ = std::fs::remove_dir_all(root);
}
