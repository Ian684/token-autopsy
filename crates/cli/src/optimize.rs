//! `token-autopsy optimize …`: rule-based StrategyPatch candidates for an
//! instruction file, with preview / apply / rollback (AGENTS.md §6.5–6.6).
//! Nothing is applied without an explicit `apply`; the original is never
//! overwritten without a backup.

use std::path::{Path, PathBuf};

use clap::Subcommand;
use serde_json::json;
use token_autopsy_experiment::optimize::{self, StrategyPatch, candidates, search};
use token_autopsy_store::Filter;

use crate::R;

#[derive(Subcommand)]
pub enum OptCmd {
    /// Preview candidate patches and the Pareto front of combinations (dry run).
    Plan {
        /// Instruction file (AGENTS.md, CLAUDE.md…). Read only.
        #[arg(long)]
        file: PathBuf,
        /// Limit the findings to one session.
        #[arg(long)]
        session: Option<String>,
        /// Use the bundled synthetic demo sessions instead of your database.
        #[arg(long)]
        demo: bool,
        /// Largest combination size searched (1–3).
        #[arg(long, default_value_t = 2)]
        max_k: usize,
        /// Write a standalone unified diff of the top Pareto patch combination.
        #[arg(long)]
        out_diff: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Apply one or more patches (by ID from `plan`). Writes to --out, or with
    /// --in-place keeps FILE.token-autopsy-orig for rollback.
    Apply {
        #[arg(long)]
        file: PathBuf,
        #[arg(long = "patch", required = true)]
        patches: Vec<String>,
        #[arg(long, conflicts_with = "in_place")]
        out: Option<PathBuf>,
        #[arg(long)]
        in_place: bool,
        #[arg(long)]
        session: Option<String>,
        #[arg(long)]
        demo: bool,
    },
    /// Restore FILE from FILE.token-autopsy-orig, only if FILE is unchanged since apply.
    Rollback {
        #[arg(long)]
        file: PathBuf,
    },
    /// Write an Arena manifest that tests a patch against the original
    /// (for runs you execute by hand and import).
    Experiment {
        #[arg(long)]
        file: PathBuf,
        #[arg(long = "patch", required = true)]
        patches: Vec<String>,
        /// Acceptance spec for the task (copied into the experiment folder).
        #[arg(long)]
        spec: PathBuf,
        /// Baseline commit or tree hash both arms start from.
        #[arg(long)]
        baseline: String,
        /// New folder for the experiment.
        #[arg(long)]
        out_dir: PathBuf,
        #[arg(long, default_value_t = 10)]
        repeats: u32,
        #[arg(long)]
        session: Option<String>,
        #[arg(long)]
        demo: bool,
    },
}

const MAX_FILE: u64 = 2 * 1024 * 1024;

fn read_file(p: &Path) -> R<String> {
    if std::fs::metadata(p)?.len() > MAX_FILE {
        return Err("instruction file larger than 2 MiB".into());
    }
    Ok(std::fs::read_to_string(p)?)
}

fn plan_for(
    db: &Option<PathBuf>,
    file: &Path,
    session: Option<&str>,
    demo: bool,
) -> R<(String, Vec<StrategyPatch>)> {
    let text = read_file(file)?;
    let store = if demo {
        crate::demo_store()?.0
    } else {
        crate::open_db(db)?.0
    };
    let f = Filter {
        session_id: session.map(str::to_owned),
        ..Default::default()
    };
    let (findings, bytes) = token_autopsy_server::service::run_diagnosis(&store, &f)?;
    Ok((text.clone(), candidates(&text, &findings, &bytes)))
}

fn pick(text: &str, cands: &[StrategyPatch], ids: &[String]) -> R<StrategyPatch> {
    let chosen: Vec<&StrategyPatch> = ids
        .iter()
        .map(|id| {
            cands.iter().find(|p| &p.patch_id == id).ok_or_else(|| {
                format!("no candidate {id} for this file and data (run `optimize plan` again)")
            })
        })
        .collect::<Result<_, _>>()?;
    if chosen.len() == 1 {
        optimize::validate(text, chosen[0])?;
        Ok(chosen[0].clone())
    } else {
        Ok(optimize::combine(text, &chosen)?)
    }
}

fn backup_path(file: &Path) -> PathBuf {
    let mut s = file.as_os_str().to_owned();
    s.push(".token-autopsy-orig");
    PathBuf::from(s)
}

fn applied_marker(file: &Path) -> PathBuf {
    let mut s = file.as_os_str().to_owned();
    s.push(".token-autopsy-applied");
    PathBuf::from(s)
}

pub fn opt_cmd(db: &Option<PathBuf>, cmd: OptCmd) -> R<()> {
    match cmd {
        OptCmd::Plan {
            file,
            session,
            demo,
            max_k,
            out_diff,
            json,
        } => {
            let (text, cands) = plan_for(db, &file, session.as_deref(), demo)?;
            let combos = search(&cands, max_k);
            let mut exported_diff: Option<String> = None;
            if let (Some(diff_path), Some(top)) =
                (out_diff.as_deref(), combos.iter().find(|c| c.pareto))
            {
                let mut parts = Vec::new();
                for pid in &top.patch_ids {
                    if let Some(p) = cands.iter().find(|c| &c.patch_id == pid) {
                        parts.push(format!(
                            "--- a/{}\n+++ b/{}\n# patch {} ({})\n{}\n",
                            file.display(),
                            file.display(),
                            p.patch_id,
                            p.title,
                            p.diff
                        ));
                    }
                }
                if !parts.is_empty() {
                    std::fs::write(diff_path, parts.join("\n"))?;
                    exported_diff = Some(diff_path.display().to_string());
                }
            }
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "data": if demo { "DEMO" } else { "local" },
                        "file_sha256": optimize::sha16(&text),
                        "candidates": cands,
                        "combinations": combos,
                        "exported_diff": exported_diff,
                        "note": "Estimates, not savings. Test a candidate with `optimize experiment` and the Arena before calling it an improvement.",
                    }))?
                );
                return Ok(());
            }
            if demo {
                println!("DEMO findings (synthetic sessions).");
            }
            if cands.is_empty() {
                println!(
                    "No candidate: no matching findings, and no removable duplicates in {}.",
                    file.display()
                );
                return Ok(());
            }
            println!(
                "{} candidate patch(es) for {} (nothing is changed):\n",
                cands.len(),
                file.display()
            );
            for p in &cands {
                println!(
                    "[{}] {}\n  why: {}\n  hypothesis: {}\n  estimated affected context: ~{} tokens (estimate, not a saving); instruction size {:+} tokens\n  must not change: {}\n{}\n",
                    p.patch_id,
                    p.title,
                    p.rationale,
                    p.hypothesis,
                    p.estimated_affected_tokens,
                    p.instruction_token_delta,
                    p.must_not_change.join(", "),
                    p.diff
                        .lines()
                        .map(|l| format!("    {l}"))
                        .collect::<Vec<_>>()
                        .join("\n")
                );
            }
            println!("Pareto front (max estimated affected context, min added instruction size):");
            for c in combos.iter().filter(|c| c.pareto) {
                println!(
                    "  {}  ~{} tokens affected (sum, upper estimate), instruction {:+} tokens",
                    c.patch_ids.join(" + "),
                    c.estimated_affected_tokens,
                    c.instruction_token_delta
                );
            }
            if let Some(dp) = exported_diff {
                println!("\nExported unified patch diff -> {dp}");
            }
            if let Some(top) = combos.iter().find(|c| c.pareto) {
                let pflags = top
                    .patch_ids
                    .iter()
                    .map(|id| format!("--patch {id}"))
                    .collect::<Vec<_>>()
                    .join(" ");
                println!(
                    "\nNext:\n  token-autopsy optimize apply --file {} {pflags} --in-place\n  token-autopsy optimize experiment --file {} {pflags} --spec SPEC.json --baseline HEAD --out-dir exp-out",
                    file.display(),
                    file.display()
                );
            } else {
                println!(
                    "\nNext: `optimize apply --file F --patch ID --out COPY` to preview the result, or `optimize experiment` to test it."
                );
            }
            Ok(())
        }
        OptCmd::Apply {
            file,
            patches,
            out,
            in_place,
            session,
            demo,
        } => {
            let (text, cands) = plan_for(db, &file, session.as_deref(), demo)?;
            let p = pick(&text, &cands, &patches)?;
            let new = optimize::apply(&text, &p)?;
            if in_place {
                let bak = backup_path(&file);
                if bak.exists() {
                    return Err(
                        format!("{} exists: roll back or remove it first", bak.display()).into(),
                    );
                }
                std::fs::write(&bak, &text)?;
                std::fs::write(&file, &new)?;
                std::fs::write(applied_marker(&file), optimize::sha16(&new))?;
                println!(
                    "applied {} in place; original kept at {} (`optimize rollback --file {}` restores it)",
                    p.patch_id,
                    bak.display(),
                    file.display()
                );
            } else {
                let out = out.ok_or("give --out COPY (or --in-place)")?;
                if out.exists() {
                    return Err(format!("{} already exists", out.display()).into());
                }
                if out.canonicalize().ok() == file.canonicalize().ok() {
                    return Err("--out must differ from --file".into());
                }
                std::fs::write(&out, &new)?;
                println!(
                    "wrote {} with {} applied; {} is unchanged",
                    out.display(),
                    p.patch_id,
                    file.display()
                );
            }
            Ok(())
        }
        OptCmd::Rollback { file } => {
            let bak = backup_path(&file);
            let marker = applied_marker(&file);
            let orig = std::fs::read_to_string(&bak)
                .map_err(|_| format!("no backup {}", bak.display()))?;
            let want = std::fs::read_to_string(&marker).unwrap_or_default();
            let now = read_file(&file)?;
            if optimize::sha16(&now) != want.trim() {
                return Err(format!(
                    "{} changed after the patch was applied; not overwriting your edits (backup is at {})",
                    file.display(),
                    bak.display()
                )
                .into());
            }
            std::fs::write(&file, orig)?;
            std::fs::remove_file(&bak)?;
            std::fs::remove_file(&marker)?;
            println!("restored {}", file.display());
            Ok(())
        }
        OptCmd::Experiment {
            file,
            patches,
            spec,
            baseline,
            out_dir,
            repeats,
            session,
            demo,
        } => {
            let (text, cands) = plan_for(db, &file, session.as_deref(), demo)?;
            let p = pick(&text, &cands, &patches)?;
            let new = optimize::apply(&text, &p)?;
            let spec_text = read_file(&spec)?;
            let s = token_autopsy_analysis::progress::AcceptanceSpec::parse(&spec_text)?;
            if out_dir.exists() {
                return Err(format!("{} already exists", out_dir.display()).into());
            }
            std::fs::create_dir_all(&out_dir)?;
            let name = file
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("AGENTS.md");
            std::fs::write(out_dir.join(format!("baseline-{name}")), &text)?;
            std::fs::write(out_dir.join(format!("candidate-{name}")), &new)?;
            std::fs::write(out_dir.join("spec.json"), &spec_text)?;
            std::fs::write(
                out_dir.join("patch.json"),
                serde_json::to_string_pretty(&p)?,
            )?;
            let manifest = json!({
                "schema": "token-autopsy-experiment/1",
                "experiment_id": format!("opt-{}", p.patch_id),
                "hypothesis": p.hypothesis,
                "task": {"task_id": s.task_id, "baseline": baseline, "acceptance": "spec.json"},
                "agent": {"name": "fill in: your agent CLI", "model": null, "version": null},
                "environment": {"tools_permissions": "same for both arms", "network": "record what you used", "cache": "fresh session per run"},
                "arms": [
                    {"arm_id": "A", "role": "baseline", "strategy": format!("original {name}"), "patch": format!("baseline-{name}")},
                    {"arm_id": "B", "role": "candidate", "strategy": p.title, "patch": format!("candidate-{name}")}
                ],
                "repeats": repeats,
                "seed": 1,
                "order": "interleaved",
                "limits": {"max_tokens_per_run": null, "max_wall_s_per_run": null, "max_total_tokens": null},
                "quality_gate": {"non_inferiority_margin": 0.05, "pre_registered": true, "min_runs_per_arm": 10},
            });
            let mp = out_dir.join("manifest.json");
            std::fs::write(&mp, serde_json::to_string_pretty(&manifest)?)?;
            token_autopsy_experiment::load(&mp)?; // validates the folder as written
            println!(
                "wrote {}:\n  manifest.json, spec.json, patch.json, baseline-{name}, candidate-{name}\nNext: edit agent.name, run `token-autopsy benchmark register {}`, then run each planned run by hand (order from `benchmark plan`) and import the sessions with `benchmark import`.",
                out_dir.display(),
                mp.display()
            );
            Ok(())
        }
    }
}
