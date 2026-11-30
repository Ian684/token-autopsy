//! `token-autopsy benchmark …`: Agent Arena on the command line (AGENTS.md §6.5).

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use clap::{Subcommand, ValueEnum};
use serde_json::json;
use token_autopsy_experiment::compare::{ArmStats, Comparison};
use token_autopsy_experiment::record::{compare_refs, load_batch, run_and_record};
use token_autopsy_experiment::replay::Status;
use token_autopsy_experiment::stats::Dist;
use token_autopsy_experiment::{load, schedule};
use token_autopsy_store::Store;

use crate::{R, group};

#[derive(Clone, Copy, ValueEnum)]
pub enum RunnerArg {
    /// Replays recorded traces: free, executes nothing, cannot prove savings.
    Replay,
}

#[derive(Subcommand)]
pub enum BenchCmd {
    /// Replay the bundled synthetic Arena demo in memory (reads none of your data).
    Demo {
        #[arg(long)]
        json: bool,
    },
    /// Validate a manifest and preview exactly what a run would do.
    Plan {
        manifest: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Run every scheduled run of a manifest and store the results.
    Run {
        manifest: PathBuf,
        #[arg(long, value_enum, default_value = "replay")]
        runner: RunnerArg,
        /// Price file merged over the built-in table (for cost estimates).
        #[arg(long)]
        prices: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Freeze a manifest in the database now. Runs started later can then show
    /// that the quality gate was registered before them (pre-registration).
    Register { manifest: PathBuf },
    /// Import live runs you executed by hand with your own agent CLI
    /// (`token-autopsy-runs/1`). Token Autopsy never starts a model itself.
    Import {
        runs: PathBuf,
        #[arg(long)]
        prices: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Check acceptance with the task's trusted runner in each run's
    /// `workspace` (named in the runs file) and write the results into the
    /// runs file for `benchmark import`. An agent that ran the done command
    /// chained with others is otherwise only "unverified". Shows the commands
    /// first; needs --yes to execute them.
    Verify {
        runs: PathBuf,
        #[arg(long)]
        yes: bool,
    },
    /// Optional and off by default: start YOUR agent CLI once per planned run,
    /// each in a fresh copy of the task repository (no shell, secrets removed
    /// from the environment, wall-clock limit, cancel by creating STOP in the
    /// work folder). Shows the plan and does nothing without --yes. This uses
    /// your model quota or money. Afterwards it writes a runs file for
    /// `benchmark import`.
    Live {
        manifest: PathBuf,
        /// Baseline repository each run starts from (copied, never changed).
        #[arg(long)]
        task_repo: PathBuf,
        /// Folder for the run workspaces (must not exist yet or be empty of them).
        #[arg(long)]
        workdir: PathBuf,
        /// Wall-clock limit per run, in seconds.
        #[arg(long, default_value_t = 1800)]
        timeout_s: u64,
        /// Run only the first N planned runs.
        #[arg(long)]
        max_runs: Option<usize>,
        /// Prompt appended as the agent's last argument.
        #[arg(
            long,
            default_value = "Read TASK.md in this folder and complete the task it describes."
        )]
        prompt: String,
        /// Actually start the agent (otherwise only the plan is shown).
        #[arg(long)]
        yes: bool,
        /// The agent command and its fixed arguments, after `--`,
        /// e.g. `-- claude -p`.
        #[arg(last = true, required = true)]
        agent: Vec<String>,
    },
    /// Measured Pareto front over arms of stored batches (success rate, tokens,
    /// wall time, cost when known). All batches when none are given.
    Pareto {
        batches: Vec<String>,
        #[arg(long)]
        json: bool,
    },
    /// List stored experiment batches.
    Runs {
        #[arg(long)]
        json: bool,
    },
    /// Every run of one batch, failed and cancelled ones included.
    Show {
        batch: String,
        #[arg(long)]
        json: bool,
    },
    /// Compare two arms (`BATCH:ARM` or `ARM` in the latest batch). With no
    /// arguments: baseline vs first candidate of the latest batch.
    Compare {
        a: Option<String>,
        b: Option<String>,
        #[arg(long)]
        json: bool,
    },
}

fn num(x: Option<f64>) -> String {
    x.map_or("n/a".into(), |v| group(v.round() as u64))
}

fn dist_line(d: &Dist) -> String {
    match (d.median, d.q1, d.q3) {
        (Some(m), Some(a), Some(b)) => format!(
            "{} [IQR {}–{}] n={}",
            num(Some(m)),
            num(Some(a)),
            num(Some(b)),
            d.n
        ),
        _ => "n/a (n=0)".into(),
    }
}

fn print_arm(s: &ArmStats) {
    let counts: Vec<String> = s
        .status_counts
        .iter()
        .map(|(k, v)| format!("{k} {v}"))
        .collect();
    println!(
        "  {}: {} runs ({})\n    success {}/{} = {}{}\n    known tokens per run {}\n    tokens to acceptance (successes) {}\n    wall time ms {}\n    regressions {}; unknown requests {}; cost {}",
        s.arm_id,
        s.runs,
        counts.join(", "),
        s.successes,
        s.runs,
        s.success_rate
            .map_or("n/a".into(), |r| format!("{:.0}%", r * 100.0)),
        s.success_ci95.map_or(String::new(), |(a, b)| format!(
            " (95% CI {:.0}–{:.0}%)",
            a * 100.0,
            b * 100.0
        )),
        dist_line(&s.tokens_total),
        dist_line(&s.tokens_to_acceptance),
        dist_line(&s.wall_ms),
        s.regressions,
        s.unknown_requests,
        match s.cost_usd.median {
            Some(m) => format!("median ${m:.6} over {} fully priced runs", s.cost_usd.n),
            None => "N/A (no fully priced run)".into(),
        }
    );
}

pub fn print_comparison(c: &Comparison) {
    println!("Comparison ({} runner)", c.runner);
    print_arm(&c.baseline);
    print_arm(&c.candidate);
    println!(
        "  median known tokens, candidate − baseline: {}{}",
        c.median_tokens_delta
            .map_or("n/a".into(), |d| format!("{d:+.0}")),
        c.delta_ci95
            .map_or(" (no CI: exploratory)".into(), |(a, b)| format!(
                " (bootstrap 95% CI {a:+.0} to {b:+.0}, {} resamples)",
                c.bootstrap_resamples
            ))
    );
    println!(
        "  savings ratio 1 − candidate/baseline: {}",
        c.savings_ratio.map_or(
            "not reported (quality not maintained or not comparable)".into(),
            |s| if c.runner == "live" { format!("{:.1}%", s * 100.0) } else { format!("{:.1}% of the recorded traces (a property of the traces, not evidence of a real saving)", s * 100.0) }
        )
    );
    println!(
        "  verdict: {}",
        serde_json::to_value(c.verdict)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default()
    );
    for r in &c.reasons {
        println!("    – {r}");
    }
}

pub fn bench_cmd(store: Option<&Store>, cmd: BenchCmd) -> R<()> {
    match cmd {
        BenchCmd::Demo { json } => {
            let dir =
                std::env::temp_dir().join(format!("{}-arena-{}", crate::APP, std::process::id()));
            let mem = Store::open_in_memory()?;
            let res = crate::arena_demo_into(&mem, &dir);
            let _ = std::fs::remove_dir_all(&dir);
            res?;
            let c = compare_refs(&mem, None, None)?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({"data": "DEMO", "comparison": c}))?
                );
            } else {
                println!("DEMO — synthetic traces replayed through the real pipeline (24 runs).\n");
                print_comparison(&c);
            }
            Ok(())
        }
        BenchCmd::Plan { manifest, json } => {
            let l = load(&manifest)?;
            let m = &l.manifest;
            let slots = schedule(m);
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "manifest_id": l.manifest_id,
                        "spec_id": l.spec.id(),
                        "manifest": m,
                        "digests": l.digests,
                        "schedule": slots,
                        "runners": {
                            "replay": m.replay.is_some(),
                            "live": "not available in this version",
                        },
                    }))?
                );
                return Ok(());
            }
            println!(
                "Experiment {}  (manifest {})",
                m.experiment_id, l.manifest_id
            );
            if let Some(h) = &m.hypothesis {
                println!("  hypothesis: {h}");
            }
            println!(
                "  task {} at baseline {}; acceptance spec {} ({} checks)",
                m.task.task_id,
                m.task.baseline,
                l.spec.id(),
                l.spec.checks.len()
            );
            println!(
                "  agent {} model {} version {}",
                m.agent.name,
                m.agent.model.as_deref().unwrap_or("unknown"),
                m.agent.version.as_deref().unwrap_or("unknown")
            );
            for a in &m.arms {
                println!(
                    "  arm {} ({}): {}{}",
                    a.arm_id,
                    if a.role == token_autopsy_experiment::Role::Baseline {
                        "baseline"
                    } else {
                        "candidate"
                    },
                    a.strategy,
                    a.patch
                        .as_ref()
                        .map_or(String::new(), |p| format!(" [patch {p}]"))
                );
            }
            println!(
                "  {} repeats × {} arms = {} runs, order {}, seed {}",
                m.repeats,
                m.arms.len(),
                slots.len(),
                if m.order == token_autopsy_experiment::Order::Random {
                    "random"
                } else {
                    "interleaved"
                },
                m.seed
            );
            let order: Vec<String> = slots
                .iter()
                .take(8)
                .map(|s| format!("{}{}", s.arm_id, s.repeat + 1))
                .collect();
            println!(
                "  schedule: {}{}",
                order.join(" "),
                if slots.len() > 8 { " …" } else { "" }
            );
            let lim = &m.limits;
            println!(
                "  limits: tokens/run {}, wall s/run {}, batch tokens {}",
                lim.max_tokens_per_run.map_or("none".into(), group),
                lim.max_wall_s_per_run
                    .map_or("none".into(), |x| x.to_string()),
                lim.max_total_tokens.map_or("none".into(), group)
            );
            let g = &m.quality_gate;
            println!(
                "  quality gate: success rate may drop ≤ {:.0} points, {}; ≥ {} runs per arm for a CI",
                g.non_inferiority_margin * 100.0,
                if g.pre_registered {
                    "pre-registered"
                } else {
                    "NOT pre-registered"
                },
                g.min_runs_per_arm
            );
            match &m.replay {
                Some(r) => println!(
                    "  runner replay: {} recorded {} traces, digested; nothing is executed, no model is called",
                    r.traces.values().map(Vec::len).sum::<usize>(),
                    r.provider
                ),
                None => println!("  runner replay: not configured (no `replay` section)"),
            }
            println!("  runner live: not available in this version");
            Ok(())
        }
        BenchCmd::Run {
            manifest,
            runner: RunnerArg::Replay,
            prices,
            json,
        } => {
            let store = store.ok_or("no database")?;
            let l = load(&manifest)?;
            let table = token_autopsy_server::service::price_table(prices.as_deref())?;
            let cancel = AtomicBool::new(false);
            let (batch, runs) = run_and_record(store, &l, &table, &cancel, |r| {
                if !json {
                    eprintln!(
                        "  #{:<3} {}{:<3} {:<10} {:>9} tokens  to acceptance {:>9}  {}",
                        r.seq + 1,
                        r.arm_id,
                        r.repeat + 1,
                        r.status.as_str(),
                        group(r.tokens_known),
                        r.tokens_to_acceptance.map_or("—".into(), group),
                        r.censored_by.as_deref().unwrap_or(&r.note)
                    );
                }
            })?;
            let cmp = compare_refs(store, None, None)?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(
                        &json!({"batch_id": batch, "runs": runs, "comparison": cmp})
                    )?
                );
            } else {
                println!(
                    "Stored batch {batch}: {} runs ({} errors).\n",
                    runs.len(),
                    runs.iter().filter(|r| r.status == Status::Error).count()
                );
                print_comparison(&cmp);
            }
            Ok(())
        }
        BenchCmd::Live { .. } => Err("`benchmark live` is handled by live_cmd".into()),
        BenchCmd::Register { manifest } => {
            let store = store.ok_or("no database")?;
            let l = load(&manifest)?;
            let new = token_autopsy_experiment::manual::register(store, &l)?;
            println!(
                "{} manifest {} — runs started from now on can show the gate was pre-registered",
                if new {
                    "registered"
                } else {
                    "already registered:"
                },
                l.manifest_id
            );
            Ok(())
        }
        BenchCmd::Verify { runs, yes } => {
            use token_autopsy_experiment::manual::{RunsFile, Verified};
            let meta = std::fs::metadata(&runs)?;
            if meta.len() > 1024 * 1024 {
                return Err("runs file larger than 1 MiB".into());
            }
            let mut file = RunsFile::parse(&std::fs::read_to_string(&runs)?)?;
            let dir = runs
                .parent()
                .unwrap_or(std::path::Path::new("."))
                .canonicalize()?;
            let loaded = load(&token_autopsy_experiment::resolve_inside(
                &dir,
                &file.manifest,
            )?)?;
            let checks: Vec<_> = loaded
                .spec
                .checks
                .iter()
                .filter(|c| c.runner.is_some())
                .collect();
            if checks.is_empty() {
                return Err("no check in the task's spec has a runner".into());
            }
            let mut todo = Vec::new();
            for (i, r) in file.runs.iter().enumerate() {
                let Some(ws) = &r.workspace else { continue };
                let p = PathBuf::from(ws);
                let p = if p.is_absolute() { p } else { dir.join(p) };
                let p = p
                    .canonicalize()
                    .map_err(|e| format!("run {} workspace {ws}: {e}", i + 1))?;
                if !p.is_dir() {
                    return Err(format!("run {} workspace {ws} is not a folder", i + 1).into());
                }
                todo.push((i, p));
            }
            if todo.is_empty() {
                return Err(
                    "no run in the runs file names a workspace (add \"workspace\": \"<folder>\")"
                        .into(),
                );
            }
            eprintln!(
                "Will run in each of {} workspaces (no shell, cleared environment, output not stored):",
                todo.len()
            );
            for c in &checks {
                let r = c.runner.as_ref().expect("filtered");
                eprintln!(
                    "  [{}] {}   (cwd: {}, timeout {}s)",
                    c.check_id,
                    r.argv.join(" "),
                    r.cwd.as_deref().unwrap_or("."),
                    r.timeout_s
                );
            }
            for (_, p) in &todo {
                eprintln!("  in {}", p.display());
            }
            if !yes {
                return Err(
                    "review the commands above, then re-run with --yes to execute them".into(),
                );
            }
            for (i, ws) in todo {
                let mut map = std::collections::BTreeMap::new();
                for c in &checks {
                    let r = c.runner.as_ref().expect("filtered");
                    let cwd = ws.join(r.cwd.as_deref().unwrap_or("")).canonicalize()?;
                    if !cwd.starts_with(&ws) {
                        return Err(format!(
                            "check {}: working directory escapes the workspace",
                            c.check_id
                        )
                        .into());
                    }
                    let out = crate::run_one(
                        &r.argv,
                        &cwd,
                        r.timeout_s,
                        c.expected_exit_code.unwrap_or(0),
                    );
                    map.insert(c.check_id.clone(), out.passed);
                }
                let run = &mut file.runs[i];
                let shown: Vec<String> = map
                    .iter()
                    .map(|(k, v)| {
                        let m = match v {
                            Some(true) => "pass",
                            Some(false) => "fail",
                            None => "unknown",
                        };
                        format!("{k} {m}")
                    })
                    .collect();
                println!("  run {} (arm {}): {}", i + 1, run.arm_id, shown.join(", "));
                run.verified = Some(Verified {
                    at: token_autopsy_experiment::now_rfc3339(),
                    checks: map,
                });
            }
            std::fs::write(&runs, serde_json::to_string_pretty(&file)? + "\n")?;
            println!(
                "Wrote the results into {}. Next: `{} benchmark import {}`",
                runs.display(),
                crate::APP,
                runs.display()
            );
            Ok(())
        }
        BenchCmd::Import { runs, prices, json } => {
            let store = store.ok_or("no database")?;
            let table = token_autopsy_server::service::price_table(prices.as_deref())?;
            let imp = token_autopsy_experiment::manual::import(store, &runs, &table)?;
            let base = compare_refs(store, None, None)?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "batch_id": imp.batch_id,
                        "registered_before_runs": imp.registered_before_runs,
                        "order_note": imp.order_note,
                        "runs": imp.runs,
                        "comparison": base,
                    }))?
                );
            } else {
                println!(
                    "Imported batch {} ({} runs, {} planned but missing). Manifest registered before the runs: {}.",
                    imp.batch_id,
                    imp.runs.len(),
                    imp.runs
                        .iter()
                        .filter(|r| r.status == Status::Cancelled)
                        .count(),
                    if imp.registered_before_runs {
                        "yes"
                    } else {
                        "no"
                    }
                );
                if let Some(n) = &imp.order_note {
                    println!("Note: {n}");
                }
                println!();
                print_comparison(&base);
            }
            Ok(())
        }
        BenchCmd::Pareto { batches, json } => {
            let store = store.ok_or("no database")?;
            let pts = token_autopsy_experiment::optimize::pareto_points(store, &batches)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&pts)?);
                return Ok(());
            }
            if pts.is_empty() {
                println!("No experiment batches yet.");
            }
            for p in &pts {
                println!(
                    "{} {}:{:<4} {:<7} runs {:>3}  success {:>5}  median tokens {:>10}  wall {:>8}  {}",
                    if p.pareto { "★" } else { " " },
                    p.batch_id,
                    p.arm_id,
                    p.runner,
                    p.runs,
                    p.success_rate
                        .map_or("n/a".into(), |s| format!("{:.0}%", s * 100.0)),
                    num(p.median_tokens),
                    p.median_wall_ms
                        .map_or("n/a".into(), |w| format!("{:.0}s", w / 1000.0)),
                    if p.runner == "live" {
                        ""
                    } else {
                        "(replay: a property of recorded traces)"
                    }
                );
            }
            println!(
                "★ = not dominated on success rate, tokens, wall time (and cost when every arm has it)."
            );
            Ok(())
        }
        BenchCmd::Runs { json } => {
            let store = store.ok_or("no database")?;
            let list = store.batches()?;
            if json {
                println!("{}", serde_json::to_string_pretty(&list)?);
            } else if list.is_empty() {
                println!(
                    "No experiment batches yet. Try `{} benchmark run fixtures/synthetic/arena/manifest.json`.",
                    crate::APP
                );
            } else {
                for b in list {
                    println!(
                        "{}  {}  {} runs  {}  started {}",
                        b.batch_id, b.runner, b.runs, b.status, b.started_at
                    );
                }
            }
            Ok(())
        }
        BenchCmd::Show { batch, json } => {
            let store = store.ok_or("no database")?;
            let b = load_batch(store, &batch)?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(
                        &json!({"batch_id": b.batch_id, "runner": b.runner, "manifest": b.record, "runs": b.runs})
                    )?
                );
                return Ok(());
            }
            println!(
                "Batch {} ({} runner), experiment {}",
                b.batch_id, b.runner, b.manifest.experiment_id
            );
            for r in &b.runs {
                println!(
                    "  #{:<3} {}{:<3} {:<10} {:>9} known tokens ({} requests, {} unknown)  regressions {}  {}",
                    r.seq + 1,
                    r.arm_id,
                    r.repeat + 1,
                    r.status.as_str(),
                    group(r.tokens_known),
                    r.requests,
                    r.unknown_requests,
                    r.regressions,
                    r.censored_by.as_deref().unwrap_or(&r.note)
                );
            }
            Ok(())
        }
        BenchCmd::Compare { a, b, json } => {
            let store = store.ok_or("no database")?;
            let c = compare_refs(store, a.as_deref(), b.as_deref())?;
            if json {
                println!("{}", serde_json::to_string_pretty(&c)?);
            } else {
                print_comparison(&c);
            }
            Ok(())
        }
    }
}

/// `benchmark live`: needs a writable store to import the new logs afterwards.
pub fn live_cmd(store: &mut Store, cmd: BenchCmd) -> R<()> {
    let BenchCmd::Live {
        manifest,
        task_repo,
        workdir,
        timeout_s,
        max_runs,
        prompt,
        yes,
        agent,
    } = cmd
    else {
        return Err("not a live command".into());
    };
    use token_autopsy_experiment::live;
    let loaded = load(&manifest)?;
    let cfg = live::LiveConfig {
        agent_argv: agent,
        prompt,
        task_repo: std::path::absolute(&task_repo)?,
        workdir: std::path::absolute(&workdir)?,
        timeout: std::time::Duration::from_secs(timeout_s.max(1)),
        max_runs,
    };
    for line in live::preview(&loaded, &cfg) {
        println!("{line}");
    }
    if !yes {
        println!("Nothing was started. Re-run with --yes to start the agent.");
        return Ok(());
    }
    let runs = live::run_batch(&loaded, &cfg, |r| {
        if !r.workspace.is_empty() {
            println!(
                "run {:>3} arm {} #{}: {} ({:.1} s)",
                r.seq + 1,
                r.arm_id,
                r.repeat + 1,
                r.outcome,
                r.wall_ms as f64 / 1000.0
            );
        }
    })?;
    std::fs::write(
        cfg.workdir.join("live-batch.json"),
        serde_json::to_string_pretty(&runs)?,
    )?;
    // Import what the agent wrote, then match sessions to workspaces.
    let provider = match loaded.manifest.agent.name.as_str() {
        "claude-code" | "claude" => Some(token_autopsy_air::Provider::ClaudeCode),
        "codex" => Some(token_autopsy_air::Provider::Codex),
        _ => None,
    };
    token_autopsy_store::watch::Watcher::new(provider).poll(store)?;
    let file_name = manifest
        .file_name()
        .ok_or("manifest has no file name")?
        .to_string_lossy()
        .into_owned();
    let (file, notes) = live::runs_file(store, &file_name, &runs)?;
    for n in &notes {
        println!("note: {n}");
    }
    let dir = manifest.parent().unwrap_or(std::path::Path::new("."));
    let mut out = dir.join("live-runs.json");
    let mut i = 2;
    while out.exists() {
        out = dir.join(format!("live-runs-{i}.json"));
        i += 1;
    }
    std::fs::write(&out, serde_json::to_string_pretty(&file)?)?;
    println!(
        "{} of {} runs matched to a session. Wrote {}; import it with `token-autopsy benchmark import {}`.",
        file.runs.len(),
        runs.len(),
        out.display(),
        out.display()
    );
    Ok(())
}
