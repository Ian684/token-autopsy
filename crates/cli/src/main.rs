//! `token-autopsy` command-line interface.
//! Exit codes: 0 success, 1 failure, 2 invalid arguments (AGENTS.md §7).
//! Machine-readable output goes to stdout (`--json`); errors go to stderr.

mod benchmark;
mod guard;
mod optimize;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use token_autopsy_air::{Provider, Tally, UsageTotals};

use clap::{Parser, Subcommand, ValueEnum};
use serde_json::json;
use token_autopsy_analysis::diagnose::{self, Finding, Level};
use token_autopsy_analysis::pricing::{self, CostSummary};
use token_autopsy_analysis::{Metric, build_tree, flamegraph, reconcile};
use token_autopsy_server::service::{
    price_table, run_diagnosis, session_events, session_timelines,
};
use token_autopsy_store::{Filter, ImportReport, Store, discover};

/// Product name lives in one place so a rename touches one line (AGENTS.md §2).
const APP: &str = "token-autopsy";

#[derive(Parser)]
#[command(name = APP, version, about = "Local-first performance engineering for AI coding agents.")]
struct Cli {
    /// SQLite database path (default: OS data dir, or $TOKEN_AUTOPSY_DB).
    #[arg(long, global = true)]
    db: Option<PathBuf>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Clone, Copy, ValueEnum)]
enum Agent {
    Codex,
    Claude,
    /// Gemini CLI JSONL session logs (emits AIR v1 `other`).
    Gemini,
    /// OpenCode JSONL message logs (emits AIR v1 `other`).
    Opencode,
    /// Aider JSONL analytics/session logs (emits AIR v1 `other`).
    Aider,
    /// Canonical AIR v1 JSONL written by any producer (see crates/sdk).
    Air,
}

impl Agent {
    fn provider(self) -> Provider {
        match self {
            Agent::Codex => Provider::Codex,
            Agent::Claude => Provider::ClaudeCode,
            Agent::Gemini | Agent::Opencode | Agent::Aider | Agent::Air => Provider::Other,
        }
    }

    fn adapter_name(self) -> Option<&'static str> {
        match self {
            Agent::Gemini => Some("gemini"),
            Agent::Opencode => Some("opencode"),
            Agent::Aider => Some("aider"),
            _ => None,
        }
    }
}

#[derive(Subcommand)]
enum Cmd {
    /// Analyse bundled synthetic logs in memory. Reads none of your data.
    Demo {
        #[arg(long)]
        json: bool,
    },
    /// Import local agent logs (read-only). The first scan of a folder needs --allow.
    Scan {
        #[arg(long, value_enum)]
        agent: Agent,
        /// Log folder (default: $CODEX_HOME/sessions or ~/.claude/projects).
        #[arg(long)]
        path: Option<PathBuf>,
        /// Record your permission to read this folder.
        #[arg(long)]
        allow: bool,
        #[arg(long)]
        json: bool,
    },
    /// Keep importing new lines from folders already allowed with `scan`.
    /// Polls file sizes; Ctrl-C stops at once.
    Watch {
        /// Only this agent's folders (default: all allowed folders).
        #[arg(long, value_enum)]
        agent: Option<Agent>,
        /// Seconds between polls.
        #[arg(long, default_value_t = 2.0)]
        interval: f64,
        /// Live waste guard: alert on new findings or cache-read hit ratio drops.
        #[arg(long)]
        guard: bool,
        /// Cache-read share floor for `--guard` alerts (0.0–1.0).
        #[arg(long, default_value_t = 0.30)]
        min_cache_share: f64,
        /// Minimum requests per session before checking cache-read share.
        #[arg(long, default_value_t = 4)]
        min_requests_for_cache: u64,
        /// Optional per-session token budget ceiling for `--guard`.
        #[arg(long)]
        max_tokens: Option<u64>,
        /// Optional per-session API-equivalent cost ceiling (USD) for `--guard`.
        #[arg(long)]
        max_cost_usd: Option<f64>,
        /// Exit non-zero if any `--guard` alert fires (for CI / scripts).
        #[arg(long)]
        fail_on_alert: bool,
        /// Minimum finding confidence for `--guard` alerts.
        #[arg(long, value_enum, default_value_t = ConfArg::Medium)]
        min_confidence: ConfArg,
        /// Print one JSON object per change.
        #[arg(long)]
        json: bool,
        /// Stop after this many polls (for scripts and tests).
        #[arg(long, hide = true)]
        polls: Option<u64>,
    },
    /// List imported sessions.
    Sessions {
        #[arg(long, value_enum)]
        agent: Option<Agent>,
        #[arg(long)]
        json: bool,
    },
    /// Projects: sessions grouped by a salted working-directory fingerprint (no paths).
    Projects {
        #[arg(long, value_enum)]
        agent: Option<Agent>,
        #[arg(long)]
        json: bool,
    },
    /// Token usage totals (unknown values are counted, never shown as 0).
    Usage {
        #[arg(long, value_enum)]
        agent: Option<Agent>,
        #[arg(long)]
        session: Option<String>,
        /// First UTC day to include (YYYY-MM-DD).
        #[arg(long, value_parser = parse_day)]
        since: Option<String>,
        /// Last UTC day to include (YYYY-MM-DD).
        #[arg(long, value_parser = parse_day)]
        until: Option<String>,
        /// Add an API-equivalent cost estimate (list prices; N/A when unknown).
        #[arg(long)]
        cost: bool,
        /// Extra price table (token-autopsy-prices/1 JSON) to add or override models.
        #[arg(long)]
        prices: Option<PathBuf>,
        /// Split tokens by primary category (exploration, implementation, …).
        #[arg(long)]
        by_category: bool,
        /// Only this project (ID from `token-autopsy projects`).
        #[arg(long)]
        project: Option<String>,
        /// Only usage of this model.
        #[arg(long)]
        model: Option<String>,
        /// Add per-UTC-day totals (used by scripts/e1_crosscheck.py).
        #[arg(long)]
        daily: bool,
        #[arg(long)]
        json: bool,
    },
    /// Token flame graph: session → turn → [subagent] → request, conserved totals.
    Flamegraph {
        #[arg(long, value_enum)]
        agent: Option<Agent>,
        #[arg(long)]
        session: Option<String>,
        #[arg(long, value_enum, default_value = "svg")]
        format: FlameFormat,
        #[arg(long, value_enum, default_value = "total")]
        metric: MetricArg,
        /// Write to this file instead of stdout.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Use the bundled synthetic data instead of your database.
        #[arg(long)]
        demo: bool,
    },
    /// Session timeline: span, tool wall time (parallel tools merged), idle gaps.
    Timeline {
        #[arg(long, value_enum)]
        agent: Option<Agent>,
        #[arg(long)]
        session: Option<String>,
        /// Gaps between events at least this many minutes long are listed as idle.
        #[arg(long, default_value_t = 5)]
        idle_minutes: u32,
        #[arg(long)]
        json: bool,
        /// Use the bundled synthetic data instead of your database.
        #[arg(long)]
        demo: bool,
    },
    /// Offline report (HTML or JSON). Identifiers are pseudonymized by default.
    Report {
        #[arg(long, value_enum)]
        agent: Option<Agent>,
        #[arg(long)]
        session: Option<String>,
        #[arg(long, value_parser = parse_day)]
        since: Option<String>,
        #[arg(long, value_parser = parse_day)]
        until: Option<String>,
        #[arg(long, value_enum, default_value = "html")]
        format: ReportFormat,
        /// Write to this file instead of stdout.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Show real session IDs instead of report-local pseudonyms.
        #[arg(long)]
        no_redact: bool,
        /// Extra price table (token-autopsy-prices/1 JSON).
        #[arg(long)]
        prices: Option<PathBuf>,
        /// Use the bundled synthetic data instead of your database.
        #[arg(long)]
        demo: bool,
    },
    /// A week, month or all-time summary and a share card (aggregates only).
    Wrapped {
        #[arg(long, value_enum, default_value = "week")]
        period: PeriodArg,
        /// Any day inside the period (default: today UTC; for --demo, the newest day).
        #[arg(long, value_parser = parse_day)]
        date: Option<String>,
        #[arg(long, value_enum)]
        agent: Option<Agent>,
        #[arg(long, value_enum, default_value = "text")]
        format: WrappedFormat,
        /// Write to this file (required for png).
        #[arg(long)]
        out: Option<PathBuf>,
        /// Extra price table (token-autopsy-prices/1 JSON).
        #[arg(long)]
        prices: Option<PathBuf>,
        /// Use the bundled synthetic data instead of your database.
        #[arg(long)]
        demo: bool,
    },
    /// Waste findings (R01–R06) with evidence, counter-evidence and confidence.
    Diagnose {
        #[arg(long, value_enum)]
        agent: Option<Agent>,
        #[arg(long)]
        session: Option<String>,
        /// Hide findings below this confidence level (low-confidence ones are
        /// candidates only, e.g. R05 context growth; use `low` to see them).
        #[arg(long, value_enum, default_value = "medium")]
        min_confidence: ConfArg,
        /// Only this rule (e.g. R03).
        #[arg(long)]
        rule: Option<String>,
        /// Record a local label for a finding: FINDING_ID=accept|reject|ignore.
        #[arg(long)]
        mark: Option<String>,
        /// Show one finding with the original log lines behind its evidence,
        /// read live from your local files (shown on screen, never stored).
        #[arg(long)]
        explain: Option<String>,
        /// With --explain or --sample: hide confidence, severity and basis so
        /// the label is not influenced by them.
        #[arg(long)]
        blind: bool,
        /// Stratified sample of N unlabeled findings (by rule × confidence) for labelling.
        #[arg(long)]
        sample: Option<usize>,
        /// Seed for --sample (same seed, same sample).
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// Recall pass: a seeded sample of N sessions with no findings, to review for missed waste.
        #[arg(long)]
        recall_sample: Option<usize>,
        /// Record a recall review: SESSION_ID=none or SESSION_ID=R01,R03 (rules whose waste was missed).
        #[arg(long)]
        review: Option<String>,
        /// Precision per rule × confidence from your labels (Wilson 95% interval).
        #[arg(long)]
        labels_report: bool,
        /// With --labels-report: a second annotator's database, for agreement (Cohen's kappa).
        #[arg(long)]
        compare_db: Option<PathBuf>,
        #[arg(long)]
        json: bool,
        /// Use the bundled synthetic data instead of your database.
        #[arg(long)]
        demo: bool,
    },
    /// Behaviour graph: tools, requests, file versions, error clusters, and
    /// state cycles (the session returning to an earlier state).
    Graph {
        #[arg(long, value_enum)]
        agent: Option<Agent>,
        /// One session (required for json/dot); without it, a per-session summary.
        #[arg(long)]
        session: Option<String>,
        #[arg(long, value_enum, default_value = "text")]
        format: GraphFormat,
        /// Write to this file instead of stdout.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Use the bundled synthetic data instead of your database.
        #[arg(long)]
        demo: bool,
    },
    /// Instruction files (AGENTS.md, CLAUDE.md…): read-only audit (R07).
    Prompt {
        #[command(subcommand)]
        cmd: PromptCmd,
    },
    /// Progress against a frozen acceptance spec (no spec → no percentage).
    Progress {
        #[command(subcommand)]
        cmd: ProgressCmd,
    },
    /// Optimizer: rule-based instruction patches with preview / apply / rollback.
    Optimize {
        #[command(subcommand)]
        cmd: optimize::OptCmd,
    },
    /// Agent Arena: experiment manifests, replay runs and comparisons.
    Benchmark {
        #[command(subcommand)]
        cmd: benchmark::BenchCmd,
    },
    /// Open the local Web Studio (127.0.0.1 only; a fresh access token each start).
    Dashboard {
        /// Port to listen on (0 = pick a free one).
        #[arg(long, default_value_t = 0)]
        port: u16,
        /// Serve the bundled synthetic data instead of your database.
        #[arg(long)]
        demo: bool,
        /// Extra price table (token-autopsy-prices/1 JSON).
        #[arg(long)]
        prices: Option<PathBuf>,
        /// Start watching allowed folders right away (can be paused in the Live Monitor).
        #[arg(long)]
        watch: bool,
    },
    /// Tasks above sessions: link sessions to a task ID (e.g. an acceptance spec's task_id).
    Task {
        #[command(subcommand)]
        cmd: TaskCmd,
    },
    /// Manage Token Autopsy's own data: purge, rebuild, retention. Log files are never touched.
    Data {
        #[command(subcommand)]
        cmd: DataCmd,
    },
    /// Show versions, database location, authorized folders and data health.
    Doctor {
        #[arg(long)]
        json: bool,
    },
}

fn main() -> ExitCode {
    // The command tree is large; unoptimized builds overflow the 1 MiB main
    // thread stack on Windows while parsing it. Run on a thread with room.
    std::thread::Builder::new()
        .name("main-cli".into())
        .stack_size(8 * 1024 * 1024)
        .spawn(cli_main)
        .expect("spawn the CLI thread")
        .join()
        .unwrap_or(ExitCode::from(101))
}

fn cli_main() -> ExitCode {
    let cli = Cli::parse(); // exits with code 2 on invalid arguments
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{APP}: error: {e}");
            ExitCode::from(1)
        }
    }
}

pub(crate) type R<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

fn default_db() -> R<PathBuf> {
    if let Some(p) = std::env::var_os("TOKEN_AUTOPSY_DB") {
        return Ok(PathBuf::from(p));
    }
    let dirs = directories::ProjectDirs::from("dev", APP, APP)
        .ok_or("cannot determine a data directory; pass --db")?;
    Ok(dirs.data_local_dir().join(format!("{APP}.db")))
}

/// Default log folders. Codex keeps live sessions in `sessions/` and older
/// ones in `archived_sessions/` (both may hold `.jsonl.zst`). Only folders
/// that exist are returned.
fn default_roots(agent: Agent) -> R<Vec<PathBuf>> {
    let home = || -> R<PathBuf> {
        Ok(directories::BaseDirs::new()
            .ok_or("cannot determine home directory; pass --path")?
            .home_dir()
            .to_path_buf())
    };
    let roots = match agent {
        Agent::Codex => {
            let base = match std::env::var_os("CODEX_HOME") {
                Some(h) => PathBuf::from(h),
                None => home()?.join(".codex"),
            };
            vec![base.join("sessions"), base.join("archived_sessions")]
        }
        Agent::Claude => vec![match std::env::var_os("CLAUDE_CONFIG_DIR") {
            Some(h) => PathBuf::from(h).join("projects"),
            None => home()?.join(".claude").join("projects"),
        }],
        Agent::Air => return Err("AIR files have no default folder; pass --path DIR".into()),
        Agent::Gemini => vec![home()?.join(".gemini").join("tmp")],
        Agent::Opencode => vec![home()?.join(".local").join("share").join("opencode")],
        Agent::Aider => return Err("Aider logs have no default folder; pass --path DIR".into()),
    };
    let found: Vec<PathBuf> = roots.iter().filter(|p| p.is_dir()).cloned().collect();
    if found.is_empty() {
        return Err(format!(
            "no log folder found (looked in {}); pass --path",
            roots
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        )
        .into());
    }
    Ok(found)
}

fn open_db(cli_db: &Option<PathBuf>) -> R<(Store, PathBuf)> {
    let path = match cli_db {
        Some(p) => p.clone(),
        None => default_db()?,
    };
    Ok((Store::open(&path)?, path))
}

fn run(cli: Cli) -> R<()> {
    match cli.cmd {
        Cmd::Demo { json } => demo(json),
        Cmd::Scan {
            agent,
            path,
            allow,
            json,
        } => {
            let (mut store, _) = open_db(&cli.db)?;
            let roots = match path {
                Some(p) => vec![p],
                None => default_roots(agent)?,
            };
            scan(&mut store, agent, &roots, allow, json)
        }
        Cmd::Watch {
            agent,
            interval,
            guard: enable_guard,
            min_cache_share,
            min_requests_for_cache,
            max_tokens,
            max_cost_usd,
            fail_on_alert,
            min_confidence,
            json,
            polls,
        } => {
            let (mut store, _) = open_db(&cli.db)?;
            let min = match min_confidence {
                ConfArg::Low => Level::Low,
                ConfArg::Medium => Level::Medium,
                ConfArg::High => Level::High,
            };
            let gcfg = if enable_guard {
                Some(guard::GuardConfig {
                    min_confidence: min,
                    min_cache_share,
                    min_requests_for_cache,
                    max_tokens,
                    max_cost_usd,
                    fail_on_alert,
                })
            } else {
                None
            };
            watch(&mut store, agent, interval, gcfg, json, polls)
        }
        Cmd::Projects { agent, json } => {
            let (store, _) = open_db(&cli.db)?;
            let items = store.projects(agent.map(Agent::provider))?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "data": "local", "projects": items }))?
                );
            } else {
                println!(
                    "{:<18} {:>8} {:>16}  {:<20}  last request (UTC)",
                    "project", "sessions", "known tokens", "requests"
                );
                for p in &items {
                    let t = p.usage.total;
                    println!(
                        "{:<18} {:>8} {:>16}  {:<20}  {}",
                        p.project_id.as_deref().unwrap_or("(unknown)"),
                        p.sessions,
                        group(t.known),
                        format!(
                            "{}{}",
                            p.usage.requests,
                            if t.unknown_count > 0 {
                                format!(" (+{} unknown)", t.unknown_count)
                            } else {
                                String::new()
                            }
                        ),
                        p.last_timestamp_utc.as_deref().unwrap_or("-")
                    );
                }
                println!(
                    "Project IDs are salted fingerprints of the working directory; paths are never stored."
                );
            }
            Ok(())
        }
        Cmd::Sessions { agent, json } => {
            let (store, _) = open_db(&cli.db)?;
            sessions(&store, agent, json)
        }
        Cmd::Usage {
            agent,
            session,
            since,
            until,
            cost,
            prices,
            by_category,
            project,
            model,
            daily,
            json,
        } => {
            let (store, _) = open_db(&cli.db)?;
            let f = Filter {
                provider: agent.map(Agent::provider),
                session_id: session,
                since,
                until,
                project,
                model,
            };
            let t = store.usage_totals(&f)?;
            let cost = if cost || prices.is_some() {
                let table = price_table(prices.as_deref())?;
                Some(pricing::summarize(&table, &store.usage_rows(&f)?))
            } else {
                None
            };
            let cats = if by_category {
                Some(token_autopsy_server::service::categories(&store, &f)?)
            } else {
                None
            };
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "data": "local",
                        "usage": t,
                        "cost": cost,
                        "categories": cats,
                        "daily": if daily { Some(token_autopsy_server::service::daily_usage(&store, &f)?) } else { None },
                    }))?
                );
            } else {
                if let Some(a) = &cats {
                    println!(
                        "Primary category (each request counted once; shares are not savings)"
                    );
                    for name in token_autopsy_analysis::category::CATEGORIES {
                        let c = &a.categories[name];
                        let pct = if a.total.tokens.known > 0 {
                            format!(
                                "{:5.1}%",
                                c.tokens.known as f64 * 100.0 / a.total.tokens.known as f64
                            )
                        } else {
                            "  n/a".into()
                        };
                        println!(
                            "  {name:<20} {pct}  {:>14} known tokens  {:>6} requests{}",
                            group(c.tokens.known),
                            c.requests,
                            if c.tokens.unknown_count > 0 {
                                format!("  (+{} unknown)", c.tokens.unknown_count)
                            } else {
                                String::new()
                            }
                        );
                    }
                    for b in &a.basis {
                        println!("  note: {b}");
                    }
                    println!();
                }
                print_usage(&t);
                if let Some(c) = &cost {
                    print_cost(c);
                }
            }
            Ok(())
        }
        Cmd::Flamegraph {
            agent,
            session,
            format,
            metric,
            out,
            demo,
        } => flamegraph(
            &cli.db,
            FlameArgs {
                agent,
                session,
                format,
                metric,
                out,
                demo,
            },
        ),
        Cmd::Timeline {
            agent,
            session,
            idle_minutes,
            json,
            demo,
        } => {
            let store = if demo {
                demo_store()?.0
            } else {
                open_db(&cli.db)?.0
            };
            let f = Filter {
                provider: agent.map(Agent::provider),
                session_id: session,
                ..Default::default()
            };
            timeline_cmd(&store, &f, i64::from(idle_minutes) * 60_000, json, demo)
        }
        Cmd::Report {
            agent,
            session,
            since,
            until,
            format,
            out,
            no_redact,
            prices,
            demo,
        } => {
            let store = if demo {
                demo_store()?.0
            } else {
                open_db(&cli.db)?.0
            };
            let f = Filter {
                provider: agent.map(Agent::provider),
                session_id: session,
                since,
                until,
                project: None,
                model: None,
            };
            let table = price_table(prices.as_deref())?;
            let r = token_autopsy_server::service::build_report(
                &store,
                &f,
                demo,
                !no_redact,
                &table,
                format!("{APP} {}", env!("CARGO_PKG_VERSION")),
            )?;
            let body = match format {
                ReportFormat::Html => token_autopsy_report::render_html(&r),
                ReportFormat::Json => serde_json::to_string_pretty(&r)?,
                ReportFormat::Csv => token_autopsy_report::render_csv(&r),
            };
            match out {
                Some(p) => {
                    std::fs::write(&p, body)?;
                    eprintln!("wrote {}", p.display());
                }
                None => print!("{body}"),
            }
            Ok(())
        }
        Cmd::Wrapped {
            period,
            date,
            agent,
            format,
            out,
            prices,
            demo,
        } => {
            use token_autopsy_report::wrapped::{PeriodKind, render_png, render_svg};
            let store = if demo {
                demo_store()?.0
            } else {
                open_db(&cli.db)?.0
            };
            let kind = match period {
                PeriodArg::Week => PeriodKind::Week,
                PeriodArg::Month => PeriodKind::Month,
                PeriodArg::All => PeriodKind::All,
            };
            let f = Filter {
                provider: agent.map(Agent::provider),
                ..Default::default()
            };
            let table = price_table(prices.as_deref())?;
            let w = token_autopsy_server::service::wrapped(
                &store,
                &f,
                kind,
                date.as_deref(),
                demo,
                &table,
                format!("{APP} {}", env!("CARGO_PKG_VERSION")),
            )?;
            let body: Vec<u8> = match format {
                WrappedFormat::Json => serde_json::to_string_pretty(&w)?.into_bytes(),
                WrappedFormat::Svg => render_svg(&w).into_bytes(),
                WrappedFormat::Png => {
                    if out.is_none() {
                        return Err("--format png needs --out FILE.png".into());
                    }
                    render_png(&w)
                }
                WrappedFormat::Text => wrapped_text(&w).into_bytes(),
            };
            match out {
                Some(p) => {
                    std::fs::write(&p, body)?;
                    eprintln!("wrote {}", p.display());
                }
                None => {
                    use std::io::Write;
                    std::io::stdout().write_all(&body)?;
                }
            }
            Ok(())
        }
        Cmd::Diagnose {
            agent,
            session,
            min_confidence,
            rule,
            mark,
            explain,
            blind,
            sample,
            seed,
            recall_sample,
            review,
            labels_report,
            compare_db,
            json,
            demo,
        } => {
            // Keep demo files alive for the whole command (needed by --explain).
            let (store, _demo_dir) = if demo {
                let (s, _, d) = demo_store_keep()?;
                (s, Some(d))
            } else {
                (open_db(&cli.db)?.0, None)
            };
            let f = Filter {
                provider: agent.map(Agent::provider),
                session_id: session,
                ..Default::default()
            };
            let min = match min_confidence {
                ConfArg::Low => Level::Low,
                ConfArg::Medium => Level::Medium,
                ConfArg::High => Level::High,
            };
            if let Some(r) = review {
                return review_cmd(&store, &r, agent, json);
            }
            if let Some(n) = recall_sample {
                return recall_sample_cmd(&store, &f, n, seed, json);
            }
            if labels_report {
                return labels_report_cmd(&store, &f, compare_db.as_deref(), json);
            }
            if let Some(id) = explain {
                return explain_cmd(&store, &f, &id, blind, json);
            }
            diagnose_cmd(
                &store,
                &f,
                &DiagOpts {
                    min,
                    rule: rule.as_deref(),
                    mark: mark.as_deref(),
                    sample: sample.map(|n| (n, seed)),
                    blind,
                    json,
                    demo,
                },
            )
        }
        Cmd::Graph {
            agent,
            session,
            format,
            out,
            demo,
        } => {
            let store = if demo {
                demo_store()?.0
            } else {
                open_db(&cli.db)?.0
            };
            let f = Filter {
                provider: agent.map(Agent::provider),
                session_id: session.clone(),
                ..Default::default()
            };
            graph_cmd(&store, &f, session.is_some(), format, out.as_deref(), demo)
        }
        Cmd::Prompt {
            cmd:
                PromptCmd::Audit {
                    file,
                    preview,
                    json,
                },
        } => {
            use token_autopsy_analysis::prompt;
            let meta = std::fs::metadata(&file)?;
            if meta.len() as usize > prompt::MAX_BYTES {
                return Err(format!("file larger than {} bytes", prompt::MAX_BYTES).into());
            }
            let text = String::from_utf8_lossy(&std::fs::read(&file)?).into_owned();
            let a = prompt::audit(&text);
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(
                        &json!({ "file": file.display().to_string(), "audit": a })
                    )?
                );
                return Ok(());
            }
            if preview {
                print!("{}", prompt::compacted(&text, &a.removable_lines));
                return Ok(());
            }
            println!(
                "{}: {} lines, {} words, ~{} tokens (estimate; paid on every turn if the agent loads this file each time)",
                file.display(),
                a.lines,
                a.words,
                group(a.estimated_tokens as u64)
            );
            println!("\nLargest sections:");
            let mut secs = a.sections.clone();
            secs.sort_by_key(|s| std::cmp::Reverse(s.estimated_tokens));
            for s in secs.iter().take(6) {
                println!(
                    "  ~{:>6} tokens  line {:>4}  {}",
                    group(s.estimated_tokens as u64),
                    s.line,
                    s.heading
                );
            }
            if a.issues.is_empty() {
                println!("\nNo duplicates or candidate conflicts found.");
            }
            for i in &a.issues {
                println!(
                    "\n[{} · {} confidence] lines {:?}{}",
                    i.kind,
                    i.confidence_level,
                    i.lines,
                    i.similarity
                        .map_or(String::new(), |s| format!(" · similarity {s:.2}"))
                );
                for e in &i.excerpt {
                    println!("    \"{e}\"");
                }
                for c in &i.counterevidence {
                    println!("    - {c}");
                }
                println!("    → {}", i.recommendation);
            }
            println!(
                "\nRemoving exact duplicates would drop {} lines (~{} tokens). Preview: {APP} prompt audit {} --preview",
                a.removable_lines.len(),
                a.removable_estimated_tokens,
                file.display()
            );
            println!("Nothing was changed. {}", a.limitations.join(" "));
            Ok(())
        }
        Cmd::Optimize { cmd } => optimize::opt_cmd(&cli.db, cmd),
        Cmd::Benchmark {
            cmd: cmd @ benchmark::BenchCmd::Live { .. },
        } => {
            let (mut store, _) = open_db(&cli.db)?;
            benchmark::live_cmd(&mut store, cmd)
        }
        Cmd::Benchmark { cmd } => {
            let needs_db = !matches!(
                cmd,
                benchmark::BenchCmd::Plan { .. } | benchmark::BenchCmd::Demo { .. }
            );
            if needs_db {
                let (store, _) = open_db(&cli.db)?;
                benchmark::bench_cmd(Some(&store), cmd)
            } else {
                benchmark::bench_cmd(None, cmd)
            }
        }
        Cmd::Progress { cmd } => {
            let (store, _) = open_db(&cli.db)?;
            progress_cmd(&store, cmd)
        }
        Cmd::Dashboard {
            port,
            demo,
            prices,
            watch,
        } => {
            // Demo files must outlive the server so explain can read them.
            let (store, _demo_dir) = if demo {
                let (s, _, d) = demo_store_keep()?;
                arena_demo_into(&s, &d.0.join("arena"))?;
                (s, Some(d))
            } else {
                (open_db(&cli.db)?.0, None)
            };
            let table = price_table(prices.as_deref())?;
            if !token_autopsy_server::ui_embedded() {
                eprintln!(
                    "note: this binary was built without the Web Studio; only the API is available."
                );
            }
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()?;
            rt.block_on(token_autopsy_server::serve(
                store,
                port,
                demo,
                table,
                env!("CARGO_PKG_VERSION"),
                watch,
                |addr, token| {
                    println!(
                        "{APP} Web Studio ({}) on http://{addr}/#token={token}",
                        if demo { "DEMO data" } else { "your local data" }
                    );
                    println!("Listening on loopback only. The token changes every start. Press Ctrl-C to stop.");
                },
            ))?;
            Ok(())
        }
        Cmd::Task { cmd } => {
            let (store, _) = open_db(&cli.db)?;
            match cmd {
                TaskCmd::Link {
                    task,
                    session,
                    agent,
                } => {
                    store.link_task(&task, agent.provider(), &session)?;
                    println!(
                        "linked {} session {session} to task {task}",
                        agent.provider().as_str()
                    );
                }
                TaskCmd::Unlink {
                    task,
                    session,
                    agent,
                } => {
                    let removed = store.unlink_task(&task, agent.provider(), &session)?;
                    println!("{}", if removed { "unlinked" } else { "no such link" });
                }
                TaskCmd::List { json } => {
                    let links = store.task_links()?;
                    if json {
                        let v: Vec<_> = links
                            .iter()
                            .map(
                                |(t, p, s)| json!({ "task_id": t, "provider": p, "session_id": s }),
                            )
                            .collect();
                        println!("{}", serde_json::to_string_pretty(&json!({ "links": v }))?);
                    } else if links.is_empty() {
                        println!(
                            "No tasks yet. Link one with `{APP} task link TASK --session ID`."
                        );
                    } else {
                        for (t, p, s) in &links {
                            println!("{t:<24} {p}:{s}");
                        }
                    }
                }
            }
            Ok(())
        }
        Cmd::Data { cmd } => {
            let (mut store, _) = open_db(&cli.db)?;
            data_cmd(&mut store, cmd)
        }
        Cmd::Doctor { json } => {
            let (store, path) = open_db(&cli.db)?;
            doctor(&store, &path, json)
        }
    }
}

fn scan(store: &mut Store, agent: Agent, roots: &[PathBuf], allow: bool, json: bool) -> R<()> {
    let provider = agent.provider();
    let mut canon = Vec::with_capacity(roots.len());
    for root in roots {
        if !root.is_dir() {
            return Err(format!("log folder not found: {}", root.display()).into());
        }
        canon.push(root.canonicalize()?);
    }
    // Check every folder before reading any of them.
    let missing: Vec<&PathBuf> = canon
        .iter()
        .filter(|r| !store.is_authorized(provider, r).unwrap_or(false))
        .collect();
    if !missing.is_empty() && !allow {
        return Err(format!(
            "{APP} has not been allowed to read:\n{}\n\
             It reads *.jsonl and *.jsonl.zst files there read-only and stores token counts and event \
             metadata only (no prompts, tool arguments or output).\n\
             Re-run with --allow to grant access.",
            missing.iter().map(|r| format!("  {}", r.display())).collect::<Vec<_>>().join("\n")
        )
        .into());
    }
    // Always record/refresh adapter_name on authorized roots so watch routes
    // gemini/opencode/aider through their named adapter instead of AirAdapter.
    for r in &canon {
        if missing.contains(&r) || agent.adapter_name().is_some() {
            store.authorize_root_with_adapter(provider, r, agent.adapter_name())?;
        }
    }
    let mut files = Vec::new();
    for r in &canon {
        files.extend(discover(r)?);
    }
    let root_list = canon
        .iter()
        .map(|r| r.display().to_string())
        .collect::<Vec<_>>()
        .join("; ");
    let mut total = ImportReport {
        provider: provider.as_str(),
        path: root_list.clone(),
        ..Default::default()
    };
    let mut failures = Vec::new();
    for f in &files {
        let res = match agent.adapter_name() {
            Some(name) => store.ingest_file_agent(name, f),
            None => store.ingest_file(provider, f),
        };
        match res {
            Ok(rep) => total.merge(&rep),
            Err(e) => {
                failures.push(json!({ "file": f.display().to_string(), "error": e.to_string() }))
            }
        }
    }
    let retained = store
        .apply_retention(token_autopsy_store::purge::today_day())?
        .map_or(0, |c| c.events + c.usage);
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "files": files.len(),
                "report": total,
                "failures": failures,
                "retention_deleted": retained,
            }))?
        );
    } else {
        println!("Scanned {} files under {}", files.len(), root_list);
        println!(
            "  new requests: {}   duplicates skipped: {}   stream updates: {}   new events: {}",
            total.usage_inserted,
            total.usage_duplicates,
            total.usage_updated,
            total.events_inserted
        );
        let d = &total.diagnostics;
        println!(
            "  records: {}   corrupt lines: {}   oversized: {}   repeated emissions: {}   unknown kinds: {}",
            d.records,
            d.corrupt_lines,
            d.oversized_lines,
            d.duplicate_records,
            d.unknown_types.values().sum::<u64>()
        );
        if !failures.is_empty() {
            eprintln!("  {} files failed (use --json for details)", failures.len());
        }
    }
    Ok(())
}

fn watch(
    store: &mut Store,
    agent: Option<Agent>,
    interval: f64,
    guard_cfg: Option<guard::GuardConfig>,
    json: bool,
    polls: Option<u64>,
) -> R<()> {
    use token_autopsy_store::watch::Watcher;
    if !(0.2..=3600.0).contains(&interval) {
        return Err("--interval must be between 0.2 and 3600 seconds".into());
    }
    if let Some(ref g) = guard_cfg
        && !(0.0..=1.0).contains(&g.min_cache_share)
    {
        return Err("--min-cache-share must be between 0.0 and 1.0".into());
    }
    let provider = agent.map(Agent::provider);
    let adapter_filter = agent.and_then(Agent::adapter_name).map(str::to_owned);
    let roots: Vec<(String, String, Option<String>)> = store
        .authorized_roots_with_adapters()?
        .into_iter()
        .filter(|(p, _, a)| {
            provider.is_none_or(|x| x.as_str() == p)
                && adapter_filter
                    .as_deref()
                    .is_none_or(|want| a.as_deref() == Some(want))
        })
        .collect();
    if roots.is_empty() {
        return Err(format!(
            "no allowed log folders yet. Run `{APP} scan --agent codex|claude|gemini|opencode|aider --allow` first."
        )
        .into());
    }
    if !json {
        println!(
            "Watching {} folder(s) every {interval}s. Press Ctrl-C to stop.",
            roots.len()
        );
        for (p, r, a) in &roots {
            match a {
                Some(name) => println!("  {p} ({name}): {r}"),
                None => println!("  {p}: {r}"),
            }
        }
    }
    let fail_on_alert = guard_cfg.as_ref().is_some_and(|g| g.fail_on_alert);
    if let Some(ref g) = guard_cfg
        && g.max_cost_usd.is_some_and(|c| c < 0.0 || !c.is_finite())
    {
        return Err("--max-cost-usd must be a non-negative finite number".into());
    }
    let mut w = Watcher::for_adapter(provider, adapter_filter);
    let mut seen_alerts = std::collections::BTreeSet::new();
    let mut n = 0u64;
    let mut total_alerts = 0usize;
    loop {
        let t = w.poll(store)?;
        n += 1;
        if t.is_news() {
            let r = &t.report;
            let alerts = guard_cfg
                .as_ref()
                .map(|cfg| guard::evaluate_guard(store, &r.sessions_touched, &mut seen_alerts, cfg))
                .unwrap_or_default();
            total_alerts += alerts.len();
            if json {
                println!(
                    "{}",
                    json!({
                        "at": token_autopsy_experiment::now_rfc3339(),
                        "files": t.files,
                        "changed_files": t.changed,
                        "new_events": r.events_inserted,
                        "new_requests": r.usage_inserted,
                        "updated_requests": r.usage_updated,
                        "truncated_or_rewritten": t.resets.len(),
                        "failures": t.failures.len(),
                        "vanished": t.vanished,
                        "sessions": r.sessions_touched,
                        "alerts": alerts,
                    })
                );
            } else {
                println!(
                    "{}  +{} events  +{} requests  {} updated  sessions: {}",
                    token_autopsy_experiment::now_rfc3339(),
                    r.events_inserted,
                    r.usage_inserted,
                    r.usage_updated,
                    if r.sessions_touched.is_empty() {
                        "-".to_owned()
                    } else {
                        r.sessions_touched.join(", ")
                    }
                );
                for a in &alerts {
                    println!(
                        "  [GUARD ALERT] [{}] {} ({}): {}",
                        a.severity.to_ascii_uppercase(),
                        a.rule_id,
                        a.session_id,
                        a.summary
                    );
                }
                if !t.resets.is_empty() {
                    println!(
                        "  {} file(s) were truncated or rewritten and read again from the start",
                        t.resets.len()
                    );
                }
                for (f, e) in &t.failures {
                    eprintln!("  failed: {f}: {e}");
                }
                if t.vanished > 0 {
                    println!("  {} file(s) disappeared (rotated or deleted)", t.vanished);
                }
            }
            use std::io::Write;
            std::io::stdout().flush()?;
            if fail_on_alert && !alerts.is_empty() {
                return Err(format!("guard raised {} alert(s)", alerts.len()).into());
            }
        }
        if polls.is_some_and(|p| n >= p) {
            if fail_on_alert && total_alerts > 0 {
                return Err(format!("guard raised {total_alerts} alert(s)").into());
            }
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_secs_f64(interval));
    }
}

fn sessions(store: &Store, agent: Option<Agent>, json: bool) -> R<()> {
    let list = store.sessions(&Filter {
        provider: agent.map(Agent::provider),
        session_id: None,
        ..Default::default()
    })?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({ "data": "local", "sessions": list }))?
        );
        return Ok(());
    }
    if list.is_empty() {
        println!("No sessions imported yet. Try `{APP} demo` or `{APP} scan --agent codex`.");
        return Ok(());
    }
    println!(
        "{:<12} {:<38} {:<20} {:>8} {:>16}  models",
        "agent", "session", "first event (UTC)", "requests", "total tokens"
    );
    for s in list {
        println!(
            "{:<12} {:<38} {:<20} {:>8} {:>16}  {}",
            s.provider,
            s.session_id,
            s.first_timestamp_utc
                .as_deref()
                .map_or("Unknown", |t| &t[..t.len().min(19)]),
            s.usage.requests,
            tally(s.usage.total),
            s.models.join(",")
        );
    }
    Ok(())
}

fn doctor(store: &Store, db: &Path, json: bool) -> R<()> {
    let diag = store.import_diagnostics()?;
    let roots = store.authorized_roots()?;
    let caps = token_autopsy_server::service::capabilities();
    let report = json!({
        "version": env!("CARGO_PKG_VERSION"),
        "air_schema": token_autopsy_air::SCHEMA_VERSION,
        "adapters": {
            "codex": token_autopsy_adapters::codex::VERSION,
            "claude_code": token_autopsy_adapters::claude::VERSION,
        },
        "capabilities": caps,
        "database": db.display().to_string(),
        "db_schema_version": store.schema_version()?,
        "sources": store.source_count()?,
        "authorized_roots": roots.iter().map(|(p, r)| json!({"provider": p, "path": r})).collect::<Vec<_>>(),
        "import_diagnostics": diag,
        "network": "none (no telemetry, no outbound requests)",
        "ai_api": "none (no LLM, no API key needed)",
    });
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!(
            "{APP} {}  (AIR {})",
            env!("CARGO_PKG_VERSION"),
            token_autopsy_air::SCHEMA_VERSION
        );
        println!(
            "database: {} (schema v{})",
            db.display(),
            store.schema_version()?
        );
        println!("sources imported: {}", store.source_count()?);
        if roots.is_empty() {
            println!("authorized folders: none");
        }
        for (p, r) in &roots {
            println!("authorized: {p} {r}");
        }
        println!(
            "data health: {} records, {} corrupt, {} oversized, {} unknown kinds",
            diag.records,
            diag.corrupt_lines,
            diag.oversized_lines,
            diag.unknown_types.values().sum::<u64>()
        );
        println!("network: none (no telemetry, no outbound requests)");
    }
    Ok(())
}

// ---- demo ----

const DEMO_FILES: &[(Provider, &str, &str)] = &[
    (
        Provider::Codex,
        "codex_normal.jsonl",
        include_str!("../assets/fixtures/synthetic/codex/normal.jsonl"),
    ),
    (
        Provider::Codex,
        "codex_edge.jsonl",
        include_str!("../assets/fixtures/synthetic/codex/edge.jsonl"),
    ),
    (
        Provider::ClaudeCode,
        "claude_normal.jsonl",
        include_str!("../assets/fixtures/synthetic/claude/normal.jsonl"),
    ),
    (
        Provider::ClaudeCode,
        "claude_edge.jsonl",
        include_str!("../assets/fixtures/synthetic/claude/edge.jsonl"),
    ),
    // Three labeled benchmark scenarios, so `diagnose --demo` has findings to show.
    (
        Provider::ClaudeCode,
        "claude_waste.jsonl",
        include_str!("../assets/fixtures/synthetic/claude/waste.jsonl"),
    ),
];

/// Builds an in-memory store from the bundled synthetic fixtures, using the
/// same import engine as real scans. Never touches the user's database.
fn demo_store() -> R<(Store, ImportReport)> {
    let (store, rep, _dir) = demo_store_keep()?;
    Ok((store, rep))
}

/// Temporary demo folder, removed when dropped.
struct DemoDir(PathBuf);

impl Drop for DemoDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Like `demo_store`, but keeps the synthetic files until the guard is
/// dropped, so `--explain` can show the demo log lines.
fn demo_store_keep() -> R<(Store, ImportReport, DemoDir)> {
    let dir = DemoDir(std::env::temp_dir().join(format!("{APP}-demo-{}", std::process::id())));
    std::fs::create_dir_all(&dir.0)?;
    let mut store = Store::open_in_memory()?;
    let mut rep = ImportReport::default();
    for (provider, name, body) in DEMO_FILES {
        let p = dir.0.join(name);
        std::fs::write(&p, body)?;
        rep.merge(&store.ingest_file(*provider, &p)?);
    }
    // A demo acceptance spec, so progress views have something to show.
    let spec = token_autopsy_analysis::progress::AcceptanceSpec::parse(include_str!(
        "../assets/fixtures/synthetic/demo-spec.json"
    ))?;
    store.save_spec(
        &spec.id(),
        &spec.task_id,
        &spec.version(),
        &serde_json::to_string(&spec)?,
    )?;
    Ok((store, rep, dir))
}

/// The synthetic Arena demo (manifest, spec, one trace per run), bundled so
/// `benchmark demo` and `dashboard --demo` work without a checkout.
pub(crate) const ARENA_FILES: &[(&str, &str)] = &[
    (
        "manifest.json",
        include_str!("../assets/fixtures/synthetic/arena/manifest.json"),
    ),
    (
        "spec.json",
        include_str!("../assets/fixtures/synthetic/arena/spec.json"),
    ),
    (
        "traces/A-01.jsonl",
        include_str!("../assets/fixtures/synthetic/arena/traces/A-01.jsonl"),
    ),
    (
        "traces/A-02.jsonl",
        include_str!("../assets/fixtures/synthetic/arena/traces/A-02.jsonl"),
    ),
    (
        "traces/A-03.jsonl",
        include_str!("../assets/fixtures/synthetic/arena/traces/A-03.jsonl"),
    ),
    (
        "traces/A-04.jsonl",
        include_str!("../assets/fixtures/synthetic/arena/traces/A-04.jsonl"),
    ),
    (
        "traces/A-05.jsonl",
        include_str!("../assets/fixtures/synthetic/arena/traces/A-05.jsonl"),
    ),
    (
        "traces/A-06.jsonl",
        include_str!("../assets/fixtures/synthetic/arena/traces/A-06.jsonl"),
    ),
    (
        "traces/A-07.jsonl",
        include_str!("../assets/fixtures/synthetic/arena/traces/A-07.jsonl"),
    ),
    (
        "traces/A-08.jsonl",
        include_str!("../assets/fixtures/synthetic/arena/traces/A-08.jsonl"),
    ),
    (
        "traces/A-09.jsonl",
        include_str!("../assets/fixtures/synthetic/arena/traces/A-09.jsonl"),
    ),
    (
        "traces/A-10.jsonl",
        include_str!("../assets/fixtures/synthetic/arena/traces/A-10.jsonl"),
    ),
    (
        "traces/A-11.jsonl",
        include_str!("../assets/fixtures/synthetic/arena/traces/A-11.jsonl"),
    ),
    (
        "traces/A-12.jsonl",
        include_str!("../assets/fixtures/synthetic/arena/traces/A-12.jsonl"),
    ),
    (
        "traces/B-01.jsonl",
        include_str!("../assets/fixtures/synthetic/arena/traces/B-01.jsonl"),
    ),
    (
        "traces/B-02.jsonl",
        include_str!("../assets/fixtures/synthetic/arena/traces/B-02.jsonl"),
    ),
    (
        "traces/B-03.jsonl",
        include_str!("../assets/fixtures/synthetic/arena/traces/B-03.jsonl"),
    ),
    (
        "traces/B-04.jsonl",
        include_str!("../assets/fixtures/synthetic/arena/traces/B-04.jsonl"),
    ),
    (
        "traces/B-05.jsonl",
        include_str!("../assets/fixtures/synthetic/arena/traces/B-05.jsonl"),
    ),
    (
        "traces/B-06.jsonl",
        include_str!("../assets/fixtures/synthetic/arena/traces/B-06.jsonl"),
    ),
    (
        "traces/B-07.jsonl",
        include_str!("../assets/fixtures/synthetic/arena/traces/B-07.jsonl"),
    ),
    (
        "traces/B-08.jsonl",
        include_str!("../assets/fixtures/synthetic/arena/traces/B-08.jsonl"),
    ),
    (
        "traces/B-09.jsonl",
        include_str!("../assets/fixtures/synthetic/arena/traces/B-09.jsonl"),
    ),
    (
        "traces/B-10.jsonl",
        include_str!("../assets/fixtures/synthetic/arena/traces/B-10.jsonl"),
    ),
    (
        "traces/B-11.jsonl",
        include_str!("../assets/fixtures/synthetic/arena/traces/B-11.jsonl"),
    ),
    (
        "traces/B-12.jsonl",
        include_str!("../assets/fixtures/synthetic/arena/traces/B-12.jsonl"),
    ),
];

/// Writes the Arena demo into `dir` and replays it into `store`.
pub(crate) fn arena_demo_into(store: &Store, dir: &Path) -> R<String> {
    for (name, body) in ARENA_FILES {
        let p = dir.join(name);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&p, body)?;
    }
    let l = token_autopsy_experiment::load(&dir.join("manifest.json"))?;
    let (batch, _) = token_autopsy_experiment::record::run_and_record(
        store,
        &l,
        &token_autopsy_analysis::pricing::PriceTable::builtin(),
        &std::sync::atomic::AtomicBool::new(false),
        |_| {},
    )?;
    Ok(batch)
}

#[derive(Subcommand)]
enum PromptCmd {
    /// Size, duplicates, near duplicates and candidate conflicts. Never edits the file.
    Audit {
        file: PathBuf,
        /// Print the file with exact duplicate lines removed (preview only).
        #[arg(long)]
        preview: bool,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum ProgressCmd {
    /// Validate and freeze a spec file (token-autopsy-acceptance/1 JSON). Editing
    /// the file later creates a new version; old results stay with the old one.
    AddSpec { file: PathBuf },
    /// List stored specs.
    Specs {
        #[arg(long)]
        json: bool,
    },
    /// Run the spec's runner commands in REPO. Shows them first; needs --yes to execute.
    Run {
        spec: String,
        #[arg(long)]
        repo: PathBuf,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        json: bool,
    },
    /// Record a manual result for one check.
    Mark {
        spec: String,
        check: String,
        #[arg(value_parser = ["pass", "fail", "unknown"])]
        result: String,
    },
    /// Show progress curves (observed in a session, runner, manual) and R08 stalls.
    Show {
        spec: String,
        #[arg(long)]
        session: Option<String>,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum GraphFormat {
    Text,
    Json,
    Dot,
}

#[derive(Clone, Copy, ValueEnum)]
enum ConfArg {
    Low,
    Medium,
    High,
}

#[derive(Subcommand)]
enum TaskCmd {
    /// Link a session to a task.
    Link {
        task: String,
        #[arg(long)]
        session: String,
        #[arg(long, value_enum, default_value = "claude")]
        agent: Agent,
    },
    /// Remove a link.
    Unlink {
        task: String,
        #[arg(long)]
        session: String,
        #[arg(long, value_enum, default_value = "claude")]
        agent: Agent,
    },
    /// List tasks and their sessions.
    List {
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum DataCmd {
    /// Delete imported data. Shows what would be deleted; --yes deletes it.
    Purge {
        #[arg(long, value_enum)]
        agent: Option<Agent>,
        #[arg(long)]
        session: Option<String>,
        /// Only rows strictly before this UTC day.
        #[arg(long, value_parser = parse_day)]
        before: Option<String>,
        /// Only sessions of this project (ID from `token-autopsy projects`).
        #[arg(long)]
        project: Option<String>,
        /// Everything imported (labels, specs, experiments and allowed folders stay).
        #[arg(long)]
        all: bool,
        /// Everything, including labels, specs, experiments and allowed folders.
        #[arg(long)]
        everything: bool,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        json: bool,
    },
    /// Drop all imported rows and re-import the allowed folders from the start.
    Rebuild {
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        json: bool,
    },
    /// Show or set how many days of events and usage to keep.
    Retention {
        /// Keep this many days (applied after each scan, rescan and watch poll).
        #[arg(long, conflicts_with = "off")]
        days: Option<u32>,
        /// Keep everything (the default).
        #[arg(long)]
        off: bool,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum PeriodArg {
    Week,
    Month,
    All,
}

#[derive(Clone, Copy, ValueEnum)]
enum WrappedFormat {
    Text,
    Json,
    Svg,
    Png,
}

#[derive(Clone, Copy, ValueEnum)]
enum ReportFormat {
    Html,
    Json,
    Csv,
}

#[derive(Clone, Copy, ValueEnum)]
enum FlameFormat {
    Svg,
    Text,
    Json,
}

#[derive(Clone, Copy, ValueEnum)]
enum MetricArg {
    Total,
    Input,
    InputUncached,
    CacheRead,
    CacheWrite,
    Output,
}

impl MetricArg {
    fn metric(self) -> Metric {
        match self {
            MetricArg::Total => Metric::Total,
            MetricArg::Input => Metric::InputTotal,
            MetricArg::InputUncached => Metric::InputUncached,
            MetricArg::CacheRead => Metric::CacheRead,
            MetricArg::CacheWrite => Metric::CacheWrite,
            MetricArg::Output => Metric::Output,
        }
    }
}

struct FlameArgs {
    agent: Option<Agent>,
    session: Option<String>,
    format: FlameFormat,
    metric: MetricArg,
    out: Option<PathBuf>,
    demo: bool,
}

fn flamegraph(cli_db: &Option<PathBuf>, a: FlameArgs) -> R<()> {
    let (store, label) = if a.demo {
        (demo_store()?.0, "DEMO")
    } else {
        (open_db(cli_db)?.0, "local")
    };
    let filter = Filter {
        provider: a.agent.map(Agent::provider),
        session_id: a.session.clone(),
        ..Default::default()
    };
    let usages = store.usage_rows(&filter)?;
    if usages.is_empty() && a.session.is_some() {
        return Err(format!(
            "no usage found for session {}",
            a.session.unwrap_or_default()
        )
        .into());
    }
    let metric = a.metric.metric();
    let root = match &a.session {
        Some(s) => format!("session {s}"),
        None => "all sessions".to_owned(),
    };
    let tree = build_tree(&usages, metric, &root);
    let rec = reconcile(&tree, &usages, metric);
    if !rec.conserved {
        // Never print a chart whose numbers do not add up.
        return Err(format!("internal error: attribution not conserved: {rec:?}").into());
    }
    let body = match a.format {
        FlameFormat::Svg => {
            let banner = a.demo.then_some("DEMO — synthetic data, not your usage");
            flamegraph::render_svg(&tree, metric, &rec, banner)
        }
        FlameFormat::Text => {
            let mut t = String::new();
            if a.demo {
                t.push_str("=== DEMO (synthetic data, not your usage) ===\n");
            }
            t.push_str(&flamegraph::render_text(&tree, metric, &rec));
            t
        }
        FlameFormat::Json => serde_json::to_string_pretty(&json!({
            "data": label,
            "metric": metric,
            "reconciliation": rec,
            "tree": tree,
        }))?,
    };
    match a.out {
        Some(p) => {
            std::fs::write(&p, body)?;
            eprintln!("wrote {}", p.display());
        }
        None => print!("{body}"),
    }
    Ok(())
}

fn demo(json: bool) -> R<()> {
    let (store, rep) = demo_store()?;
    {
        let all = Filter::default();
        let totals = store.usage_totals(&all)?;
        let sessions = store.sessions(&all)?;
        let flags = store.flag_counts(&all)?;
        if json {
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "data": "DEMO",
                    "notice": "Synthetic fixtures only. Not your usage.",
                    "usage": totals,
                    "sessions": sessions,
                    "quality_flags": flags,
                    "import": rep,
                }))?
            );
        } else {
            println!("=== DEMO (synthetic data, not your usage) ===\n");
            print_usage(&totals);
            println!();
            for s in &sessions {
                println!(
                    "  {:<12} {:<18} requests {:>2}  total {}",
                    s.provider,
                    s.session_id,
                    s.usage.requests,
                    tally(s.usage.total)
                );
            }
            println!(
                "\nDeduplicated: {} repeated emissions, {} duplicate lines, {} stream updates.",
                rep.diagnostics.duplicate_records, rep.usage_duplicates, rep.usage_updated
            );
            println!(
                "Data health: {} corrupt lines, {} unknown record kinds, quality flags: {:?}",
                rep.diagnostics.corrupt_lines,
                rep.diagnostics.unknown_types.values().sum::<u64>(),
                flags
            );
            println!(
                "\nTry: `{APP} flamegraph --demo --format text` to see where the tokens went."
            );
            println!(
                "Next: `{APP} scan --agent codex` to analyse your own logs (read-only, asks first)."
            );
        }
    }
    Ok(())
}

fn timeline_cmd(store: &Store, f: &Filter, idle_ms: i64, json: bool, demo: bool) -> R<()> {
    let list = session_timelines(store, f, idle_ms)?;
    if list.is_empty() && f.session_id.is_some() {
        return Err("no events found for that session".into());
    }
    if json {
        let sessions: Vec<_> = list
            .iter()
            .map(|(p, s, t)| json!({ "provider": p, "session_id": s, "timeline": t }))
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "data": if demo { "DEMO" } else { "local" },
                "sessions": sessions,
            }))?
        );
        return Ok(());
    }
    if demo {
        println!("=== DEMO (synthetic data, not your usage) ===");
    }
    for (p, s, t) in &list {
        println!("\n{p} {s}");
        println!(
            "  span {}   events {} ({} without a usable timestamp)",
            t.span_ms.map_or("Unknown".to_owned(), fmt_ms),
            t.events,
            t.untimed_events
        );
        println!(
            "  tools: {} calls, {} paired, {} without result, {} orphan results, {} errors",
            t.tool_calls, t.paired_tools, t.unpaired_calls, t.orphan_results, t.tool_errors
        );
        println!(
            "  tool wall time {} (parallel merged)   tool work time {} (sum)   max concurrency {}",
            fmt_ms(t.tool_wall_ms),
            fmt_ms(t.tool_work_ms),
            t.max_concurrency
        );
        if t.negative_spans > 0 {
            println!(
                "  {} results logged before their call (excluded)",
                t.negative_spans
            );
        }
        for g in &t.idle_gaps {
            println!(
                "  idle gap {} ({} → {})",
                fmt_ms(g.end_ms - g.start_ms),
                fmt_utc(g.start_ms),
                fmt_utc(g.end_ms)
            );
        }
    }
    Ok(())
}

fn fmt_ms(ms: i64) -> String {
    if ms < 60_000 {
        return format!("{:.1}s", ms as f64 / 1000.0);
    }
    let s = ms / 1000;
    let (h, m, s) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 {
        format!("{h}h {m:02}m {s:02}s")
    } else {
        format!("{m}m {s:02}s")
    }
}

/// UTC wall-clock text for a Unix-ms instant (inverse of the civil-day algorithm).
fn fmt_utc(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}Z",
        sod / 3600,
        (sod % 3600) / 60,
        sod % 60
    )
}

struct DiagOpts<'a> {
    min: Level,
    rule: Option<&'a str>,
    mark: Option<&'a str>,
    sample: Option<(usize, u64)>,
    blind: bool,
    json: bool,
    demo: bool,
}

fn diagnose_cmd(store: &Store, f: &Filter, o: &DiagOpts) -> R<()> {
    let DiagOpts {
        min,
        rule,
        mark,
        sample,
        blind,
        json,
        demo,
    } = *o;
    let (mut findings, bytes) = run_diagnosis(store, f)?;
    if let Some(m) = mark {
        let (id, label) = m
            .split_once('=')
            .ok_or("--mark expects FINDING_ID=accept|reject|ignore")?;
        if !matches!(label, "accept" | "reject" | "ignore") {
            return Err("label must be accept, reject or ignore".into());
        }
        let found = findings
            .iter()
            .find(|x| x.finding_id == id)
            .ok_or_else(|| format!("no finding with id {id} in this selection"))?;
        store.set_feedback(id, label, found.rule_id)?;
        eprintln!("marked {id} as {label} (stored locally only)");
    }
    findings.retain(|x| rule.is_none_or(|r| x.rule_id.eq_ignore_ascii_case(r)));
    let before = findings.len();
    findings.retain(|x| x.confidence_level >= min);
    let hidden = before - findings.len();
    let feedback = store.feedback()?;
    if let Some((n, seed)) = sample {
        let unlabeled: Vec<Finding> = findings
            .into_iter()
            .filter(|x| !feedback.contains_key(&x.finding_id))
            .collect();
        findings = stratified_sample(unlabeled, n, seed);
    }
    let summary = diagnose::summarize(&findings, &bytes);
    if json {
        let list: Vec<_> = findings
            .iter()
            .map(|x| {
                let mut v = serde_json::to_value(x).unwrap_or_default();
                v["feedback"] = feedback
                    .get(&x.finding_id)
                    .map_or(serde_json::Value::Null, |l| json!(l));
                if blind && let Some(o) = v.as_object_mut() {
                    for k in ["confidence_level", "confidence_basis", "severity"] {
                        o.remove(k);
                    }
                }
                v
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "data": if demo { "DEMO" } else { "local" },
                "rule_version": diagnose::RULE_VERSION,
                "summary": summary,
                "hidden_below_min_confidence": hidden,
                "findings": list,
            }))?
        );
        return Ok(());
    }
    if demo {
        println!("=== DEMO (synthetic data, not your usage) ===");
    }
    let hidden_note = || {
        if hidden > 0 {
            println!(
                "{hidden} lower-confidence candidates hidden; show them with --min-confidence low."
            );
        }
    };
    if findings.is_empty() {
        println!(
            "No findings at this confidence level. That means no rule matched, not that nothing was wasted."
        );
        hidden_note();
        return Ok(());
    }
    for x in &findings {
        let lvl = |l: Level| format!("{l:?}").to_lowercase();
        let grade = if blind {
            "confidence hidden".to_owned()
        } else {
            format!(
                "{} confidence · {} severity",
                lvl(x.confidence_level),
                lvl(x.severity)
            )
        };
        println!(
            "\n[{grade}] {} {}  session {}  ({} → {})",
            x.rule_id,
            x.rule_name,
            x.session_id,
            x.time_window.0.as_deref().unwrap_or("?"),
            x.time_window.1.as_deref().unwrap_or("?")
        );
        for e in &x.evidence {
            println!("    + {e}");
        }
        for c in &x.counterevidence {
            println!("    - {c}");
        }
        if !blind {
            println!("    basis: {}", x.confidence_basis);
        }
        if let Some(t) = x.impact.estimated_context_tokens {
            println!(
                "    estimated context added by the repeats: ~{} tokens (estimate, not a saving)",
                group(t)
            );
        }
        println!(
            "    id {}  {}",
            x.finding_id,
            feedback
                .get(&x.finding_id)
                .map_or("(unlabeled)".to_owned(), |l| format!("label: {l}"))
        );
    }
    println!(
        "\n{} findings {:?}; estimated context from redundant results (union, no double counting): ~{} tokens",
        summary.findings,
        summary.by_rule,
        group(summary.estimated_context_tokens_union)
    );
    hidden_note();
    println!("Label a finding locally with --mark ID=accept|reject|ignore.");
    Ok(())
}

fn graph_cmd(
    store: &Store,
    f: &Filter,
    one: bool,
    format: GraphFormat,
    out: Option<&Path>,
    demo: bool,
) -> R<()> {
    let groups = session_events(store, f)?;
    if one && groups.is_empty() {
        return Err("no events found for that session".into());
    }
    if !one && !matches!(format, GraphFormat::Text) {
        return Err("--format json/dot needs --session (one graph at a time)".into());
    }
    let body = if one {
        let (_, events) = groups.iter().next().expect("checked non-empty");
        let g = token_autopsy_analysis::graph::build(events);
        match format {
            GraphFormat::Json => {
                let mut v = g.to_json();
                v["data"] = json!(if demo { "DEMO" } else { "local" });
                serde_json::to_string_pretty(&v)?
            }
            GraphFormat::Dot => g.to_dot(),
            GraphFormat::Text => {
                let s = &g.summary;
                let mut t = String::new();
                if demo {
                    t.push_str("=== DEMO (synthetic data, not your usage) ===\n");
                }
                t.push_str(&format!(
                    "nodes: {:?}\nedges (kind/provenance): {:?}\n",
                    s.nodes, s.edges
                ));
                t.push_str(&format!(
                    "observed states: {} distinct over {} observations (after edits/writes and command results)\n",
                    s.distinct_states, s.observations
                ));
                if s.cycles.is_empty() {
                    t.push_str("state cycles: none (the session never returned to an earlier observed state)\n");
                }
                for c in &s.cycles {
                    t.push_str(&format!(
                        "state cycle: {} states revisited over {} observations, {} → {}{}\n  evidence events: {}\n",
                        c.states,
                        c.visits,
                        c.first_time.as_deref().unwrap_or("?"),
                        c.last_time.as_deref().unwrap_or("?"),
                        if c.involves_failure { " (involves failing results)" } else { "" },
                        c.evidence.join(", ")
                    ));
                }
                for l in &s.limitations {
                    t.push_str(&format!("limitation: {l}\n"));
                }
                t
            }
        }
    } else {
        let mut rows: Vec<(String, String, usize, usize, usize, usize)> = groups
            .iter()
            .map(|((p, sid), evs)| {
                let g = token_autopsy_analysis::graph::build(evs);
                let calls = g.summary.nodes.get("tool_call").copied().unwrap_or(0);
                let deps = g
                    .summary
                    .edges
                    .get("inferreddependency/inferred")
                    .copied()
                    .unwrap_or(0);
                (
                    p.as_str().to_owned(),
                    sid.clone(),
                    calls,
                    deps,
                    g.summary.distinct_states,
                    g.summary.cycles.len(),
                )
            })
            .collect();
        rows.sort_by(|a, b| b.5.cmp(&a.5).then(b.2.cmp(&a.2)));
        let mut t = String::new();
        if demo {
            t.push_str("=== DEMO (synthetic data, not your usage) ===\n");
        }
        t.push_str(&format!(
            "{:<12} {:<40} {:>10} {:>12} {:>8} {:>8}\n",
            "agent", "session", "tool calls", "dependencies", "states", "cycles"
        ));
        for (p, s, calls, deps, states, cycles) in &rows {
            t.push_str(&format!(
                "{p:<12} {s:<40} {calls:>10} {deps:>12} {states:>8} {cycles:>8}\n"
            ));
        }
        t.push_str("\nShow one: token-autopsy graph --session ID [--format text|json|dot]\n");
        t
    };
    match out {
        Some(p) => {
            std::fs::write(p, body)?;
            eprintln!("wrote {}", p.display());
        }
        None => print!("{body}"),
    }
    Ok(())
}

// ---- progress ----

/// Current UTC time as RFC 3339 (`2026-11-27T10:00:00Z`).
fn now_rfc3339() -> String {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    fmt_utc(ms).replace(' ', "T")
}

/// Environment passed to runner commands. Everything else (API keys, tokens,
/// credentials in env vars) is removed (AGENTS.md §8).
const RUNNER_ENV: &[&str] = &[
    "PATH",
    "PATHEXT",
    "SYSTEMROOT",
    "SystemDrive",
    "WINDIR",
    "TEMP",
    "TMP",
    "HOME",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "LANG",
    "LC_ALL",
    "CARGO_HOME",
    "RUSTUP_HOME",
    "TERM",
];

struct RunOutcome {
    passed: Option<bool>,
    exit_code: Option<i64>,
    duration_ms: i64,
    note: String,
}

fn run_one(argv: &[String], cwd: &Path, timeout_s: u64, expected: i64) -> RunOutcome {
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..])
        .current_dir(cwd)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for k in RUNNER_ENV {
        if let Some(v) = std::env::var_os(k) {
            cmd.env(k, v);
        }
    }
    let start = std::time::Instant::now();
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return RunOutcome {
                passed: None,
                exit_code: None,
                duration_ms: 0,
                note: format!("could not start: {e}"),
            };
        }
    };
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let code = status.code().map(i64::from);
                return RunOutcome {
                    passed: code.map(|c| c == expected),
                    exit_code: code,
                    duration_ms: start.elapsed().as_millis() as i64,
                    note: match code {
                        Some(c) => format!("exit code {c}"),
                        None => "terminated by a signal".into(),
                    },
                };
            }
            Ok(None) if start.elapsed().as_secs() >= timeout_s => {
                let _ = child.kill();
                let _ = child.wait();
                return RunOutcome {
                    passed: None,
                    exit_code: None,
                    duration_ms: start.elapsed().as_millis() as i64,
                    note: format!("timed out after {timeout_s}s (result unknown)"),
                };
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(50)),
            Err(e) => {
                return RunOutcome {
                    passed: None,
                    exit_code: None,
                    duration_ms: 0,
                    note: format!("wait failed: {e}"),
                };
            }
        }
    }
}

fn pctf(x: f64) -> String {
    format!("{:.0}%", x * 100.0)
}

fn progress_cmd(store: &Store, cmd: ProgressCmd) -> R<()> {
    use token_autopsy_analysis::progress::AcceptanceSpec;
    use token_autopsy_server::service::{load_spec, progress_report};
    match cmd {
        ProgressCmd::AddSpec { file } => {
            if std::fs::metadata(&file)?.len() > 1024 * 1024 {
                return Err("spec file larger than 1 MiB".into());
            }
            let spec = AcceptanceSpec::parse(&std::fs::read_to_string(&file)?)?;
            let id = spec.id();
            let new = store.save_spec(
                &id,
                &spec.task_id,
                &spec.version(),
                &serde_json::to_string(&spec)?,
            )?;
            println!(
                "{} spec {id} ({} checks, total weight {})",
                if new { "stored" } else { "already stored:" },
                spec.checks.len(),
                spec.total_weight()
            );
            Ok(())
        }
        ProgressCmd::Specs { json } => {
            let list = store.specs()?;
            if json {
                let v: Vec<_> = list
                    .iter()
                    .map(|(id, t, v, _)| json!({"spec_id": id, "task_id": t, "version": v}))
                    .collect();
                println!("{}", serde_json::to_string_pretty(&v)?);
            } else if list.is_empty() {
                println!("No specs yet. Add one with `{APP} progress add-spec FILE`.");
            } else {
                for (id, _, _, _) in list {
                    println!("{id}");
                }
            }
            Ok(())
        }
        ProgressCmd::Run {
            spec,
            repo,
            yes,
            json,
        } => {
            let s = load_spec(store, &spec)?;
            if !repo.is_dir() {
                return Err(format!("repository folder not found: {}", repo.display()).into());
            }
            let repo = repo.canonicalize()?;
            let checks: Vec<_> = s.checks.iter().filter(|c| c.runner.is_some()).collect();
            if checks.is_empty() {
                return Err("no check in this spec has a runner".into());
            }
            eprintln!(
                "Will run in {} (no shell, cleared environment, output not stored):",
                repo.display()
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
            if !yes {
                return Err(
                    "review the commands above, then re-run with --yes to execute them".into(),
                );
            }
            let mut rows = Vec::new();
            for c in checks {
                let r = c.runner.as_ref().expect("filtered");
                let cwd = repo.join(r.cwd.as_deref().unwrap_or(""));
                let cwd = cwd
                    .canonicalize()
                    .map_err(|e| format!("{}: {e}", cwd.display()))?;
                if !cwd.starts_with(&repo) {
                    return Err(format!(
                        "check {}: working directory escapes the repository",
                        c.check_id
                    )
                    .into());
                }
                let out = run_one(
                    &r.argv,
                    &cwd,
                    r.timeout_s,
                    c.expected_exit_code.unwrap_or(0),
                );
                let at = now_rfc3339();
                let id = store.add_result(
                    &spec,
                    &c.check_id,
                    out.passed,
                    &at,
                    "runner",
                    out.exit_code,
                    Some(out.duration_ms),
                )?;
                rows.push(json!({"check_id": c.check_id, "passed": out.passed, "exit_code": out.exit_code, "duration_ms": out.duration_ms, "note": out.note, "result_id": id}));
                if !json {
                    let mark = match out.passed {
                        Some(true) => "✓ pass",
                        Some(false) => "✗ fail",
                        None => "? unknown",
                    };
                    println!(
                        "  {mark:<10} {}  ({}, {} ms)",
                        c.check_id, out.note, out.duration_ms
                    );
                }
            }
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({"spec_id": spec, "results": rows}))?
                );
            }
            Ok(())
        }
        ProgressCmd::Mark {
            spec,
            check,
            result,
        } => {
            let s = load_spec(store, &spec)?;
            if !s.checks.iter().any(|c| c.check_id == check) {
                return Err(format!("spec {spec} has no check {check:?}").into());
            }
            let passed = match result.as_str() {
                "pass" => Some(true),
                "fail" => Some(false),
                _ => None,
            };
            store.add_result(&spec, &check, passed, &now_rfc3339(), "manual", None, None)?;
            println!(
                "recorded manual result {result} for {check} (kept separate from runner/observed results)"
            );
            Ok(())
        }
        ProgressCmd::Show {
            spec,
            session,
            json,
        } => {
            let v = progress_report(store, &spec, session.as_deref())?;
            if json {
                println!("{}", serde_json::to_string_pretty(&v)?);
                return Ok(());
            }
            println!(
                "Spec {}  —  {}",
                v["spec_id"].as_str().unwrap_or("?"),
                v["definition"].as_str().unwrap_or("")
            );
            let show = |name: &str, s: &serde_json::Value| {
                let n = s["points"].as_array().map_or(0, Vec::len);
                if n == 0 {
                    println!("\n{name}: no results");
                    return;
                }
                println!(
                    "\n{name}: progress {}–{} after {n} results; accepted at {}; regressions {}{}",
                    pctf(s["final_lower"].as_f64().unwrap_or(0.0)),
                    pctf(s["final_upper"].as_f64().unwrap_or(0.0)),
                    s["accepted_at"].as_str().unwrap_or("never"),
                    s["regressions"],
                    s["flaky_suspects"]
                        .as_array()
                        .filter(|a| !a.is_empty())
                        .map_or(String::new(), |a| format!("; flaky suspects {a:?}"))
                );
                for p in s["points"].as_array().into_iter().flatten() {
                    println!(
                        "  {}  {:<16} {:<8} → {}–{}{}",
                        p["at"].as_str().unwrap_or("?"),
                        p["check_id"].as_str().unwrap_or("?"),
                        match p["passed"].as_bool() {
                            Some(true) => "pass",
                            Some(false) => "fail",
                            None => "unknown",
                        },
                        pctf(p["lower"].as_f64().unwrap_or(0.0)),
                        pctf(p["upper"].as_f64().unwrap_or(0.0)),
                        if p["regression"] == true {
                            "  ← regression"
                        } else {
                            ""
                        }
                    );
                }
            };
            if v["observed"].is_null() {
                println!("\nobserved: pass --session ID to match the agent's own test runs");
            } else {
                let o = &v["observed"];
                show(
                    &format!(
                        "observed (session {})",
                        o["session"].as_str().unwrap_or("?")
                    ),
                    &o["series"],
                );
                let t = &o["tokens"];
                println!(
                    "  tokens to acceptance: {} (requests {}, unknown {}); session total {} known + {} unknown requests",
                    t["tokens_to_acceptance"]
                        .as_u64()
                        .map_or("not accepted".into(), group),
                    t["requests_to_acceptance"],
                    t["unknown_requests_before_acceptance"],
                    group(t["tokens_total"].as_u64().unwrap_or(0)),
                    t["unknown_requests_total"]
                );
                let tv = &o["time"];
                let dur = |v: &serde_json::Value| {
                    v.as_i64().map_or("unknown".to_owned(), |ms| {
                        if ms < 60_000 {
                            format!("{:.1}s", ms as f64 / 1000.0)
                        } else {
                            format!("{}m {:02}s", ms / 60_000, (ms % 60_000) / 1000)
                        }
                    })
                };
                println!(
                    "  time to first pass: {}   time to acceptance: {}   recoveries: {} (median {}), unrecovered regressions: {}",
                    dur(&tv["time_to_first_pass_ms"]),
                    dur(&tv["time_to_acceptance_ms"]),
                    tv["recoveries"].as_array().map_or(0, Vec::len),
                    dur(&tv["median_recovery_ms"]),
                    tv["unrecovered_regressions"]
                );
                for st in o["stalls"].as_array().into_iter().flatten() {
                    println!(
                        "  R08 progress stall ({} confidence): {} → {}, {} observations at {}–{}, {} tokens over {} requests",
                        st["confidence_level"].as_str().unwrap_or("?"),
                        st["from"].as_str().unwrap_or("?"),
                        st["to"].as_str().unwrap_or("?"),
                        st["observations"],
                        pctf(st["lower"].as_f64().unwrap_or(0.0)),
                        pctf(st["upper"].as_f64().unwrap_or(0.0)),
                        group(st["tokens"].as_u64().unwrap_or(0)),
                        st["requests"]
                    );
                }
                if let Some(a) = o["checks_without_observe"]
                    .as_array()
                    .filter(|a| !a.is_empty())
                {
                    println!("  checks with no `observe` command (never matched in logs): {a:?}");
                }
            }
            show("runner", &v["runner"]);
            show("manual", &v["manual"]);
            println!("\n{}", v["note"].as_str().unwrap_or(""));
            Ok(())
        }
    }
}

// ---- labelling support ----

/// Deterministic stratified sample: round-robin over (rule, confidence)
/// strata, each stratum ordered by a seeded hash of the finding ID.
fn stratified_sample(findings: Vec<Finding>, n: usize, seed: u64) -> Vec<Finding> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let key = |id: &str| {
        // DefaultHasher::new() uses fixed keys, so this is reproducible.
        let mut h = DefaultHasher::new();
        seed.hash(&mut h);
        id.hash(&mut h);
        h.finish()
    };
    let mut strata: std::collections::BTreeMap<(String, Level), Vec<Finding>> = Default::default();
    for x in findings {
        strata
            .entry((x.rule_id.to_owned(), x.confidence_level))
            .or_default()
            .push(x);
    }
    for v in strata.values_mut() {
        v.sort_by_key(|x| std::cmp::Reverse(key(&x.finding_id)));
    }
    let mut out = Vec::new();
    while out.len() < n && strata.values().any(|v| !v.is_empty()) {
        for v in strata.values_mut() {
            if out.len() < n
                && let Some(x) = v.pop()
            {
                out.push(x);
            }
        }
    }
    out
}

fn explain_cmd(store: &Store, f: &Filter, id: &str, blind: bool, json: bool) -> R<()> {
    let ex = token_autopsy_server::service::explain(store, f, id)?;
    let x = &ex.finding;
    if json {
        let mut v = serde_json::to_value(&ex)?;
        if blind && let Some(o) = v["finding"].as_object_mut() {
            for k in ["confidence_level", "confidence_basis", "severity"] {
                o.remove(k);
            }
        }
        println!("{}", serde_json::to_string_pretty(&v)?);
        return Ok(());
    }
    println!(
        "Finding {} — {} {} — session {}",
        x.finding_id, x.rule_id, x.rule_name, x.session_id
    );
    if !blind {
        println!(
            "confidence {:?} · severity {:?} · basis: {}",
            x.confidence_level, x.severity, x.confidence_basis
        );
    }
    for e in &x.evidence {
        println!("  + {e}");
    }
    for c in &x.counterevidence {
        println!("  - {c}");
    }
    println!(
        "\nOriginal log lines (read now from {}; shown here only, not stored):",
        ex.source_file.as_deref().unwrap_or("unavailable source")
    );
    let half = token_autopsy_server::service::EXPLAIN_MAX_ROWS / 2;
    for (i, r) in ex.events.iter().enumerate() {
        if ex.omitted_middle_events > 0 && i == half {
            println!(
                "  … {} events in the middle not shown …",
                ex.omitted_middle_events
            );
        }
        println!(
            "  {} {:<12} {:<9} {}",
            r["time"].as_str().unwrap_or("?"),
            r["type"].as_str().unwrap_or("?"),
            format!("[{}]", r["role"].as_str().unwrap_or("?")),
            r["shown"].as_str().unwrap_or("")
        );
    }
    println!(
        "  [first] = first occurrence (assumed needed) · [counted] = counted as redundant · [context] = other events in between"
    );
    println!(
        "\nLabel it: token-autopsy diagnose --mark {}=accept|reject|ignore   (see docs/research/labeling-rubric.md)",
        x.finding_id
    );
    Ok(())
}

/// Wilson 95% interval for k successes out of n.
fn wilson(k: u64, n: u64) -> Option<(f64, f64)> {
    if n == 0 {
        return None;
    }
    let (z, n_f, p) = (1.96f64, n as f64, k as f64 / n as f64);
    let denom = 1.0 + z * z / n_f;
    let centre = (p + z * z / (2.0 * n_f)) / denom;
    let half = z * ((p * (1.0 - p) / n_f) + z * z / (4.0 * n_f * n_f)).sqrt() / denom;
    Some(((centre - half).max(0.0), (centre + half).min(1.0)))
}

/// Cohen's kappa over paired labels.
fn cohen_kappa(pairs: &[(String, String)]) -> Option<f64> {
    if pairs.is_empty() {
        return None;
    }
    let n = pairs.len() as f64;
    let cats = ["accept", "reject", "ignore"];
    let po = pairs.iter().filter(|(a, b)| a == b).count() as f64 / n;
    let pe: f64 = cats
        .iter()
        .map(|c| {
            let a = pairs.iter().filter(|(x, _)| x == c).count() as f64 / n;
            let b = pairs.iter().filter(|(_, y)| y == c).count() as f64 / n;
            a * b
        })
        .sum();
    if (1.0 - pe).abs() < f64::EPSILON {
        return None; // both annotators used a single identical category
    }
    Some((po - pe) / (1.0 - pe))
}

/// Seeded sample of sessions with no findings at any confidence (recall pass).
fn recall_sample_cmd(store: &Store, f: &Filter, n: usize, seed: u64, json: bool) -> R<()> {
    let (findings, _) = run_diagnosis(store, f)?;
    // Only findings that are shown by default count: a session whose only
    // finding is a hidden low-confidence candidate (e.g. R05) is exactly
    // where missed waste would go unnoticed.
    let flagged: std::collections::HashSet<&str> = findings
        .iter()
        .filter(|x| x.confidence_level >= diagnose::Level::Medium)
        .map(|x| x.session_id.as_str())
        .collect();
    let reviewed: std::collections::HashSet<String> = store
        .session_reviews()?
        .into_iter()
        .map(|(_, s, _)| s)
        .collect();
    // Every rule except R05 needs repeated tool calls, so a session with
    // fewer than this many cannot show the waste being looked for; sampling
    // it would only inflate the "nothing missed" count.
    const MIN_TOOL_CALLS: u64 = 5;
    let tools = store.tool_call_counts()?;
    let mut too_small = 0usize;
    let mut pool: Vec<_> = store
        .sessions(f)?
        .into_iter()
        .filter(|s| {
            s.events > 0
                && !flagged.contains(s.session_id.as_str())
                && !reviewed.contains(&s.session_id)
        })
        .filter(|s| {
            let ok = tools.get(&s.session_id).copied().unwrap_or(0) >= MIN_TOOL_CALLS;
            too_small += usize::from(!ok);
            ok
        })
        .collect();
    pool.sort_by(|a, b| a.session_id.cmp(&b.session_id));
    // Seeded Fisher–Yates (SplitMix64): same seed, same sample.
    let mut x = seed;
    let mut next = || {
        x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = x;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    for i in (1..pool.len()).rev() {
        let j = (next() % (i as u64 + 1)) as usize;
        pool.swap(i, j);
    }
    pool.truncate(n);
    if json {
        let v: Vec<_> = pool
            .iter()
            .map(|s| json!({ "session_id": s.session_id, "provider": s.provider, "events": s.events, "requests": s.usage.requests, "tool_calls": tools.get(&s.session_id).copied().unwrap_or(0) }))
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(
                &json!({ "seed": seed, "min_tool_calls": MIN_TOOL_CALLS, "excluded_too_few_tool_calls": too_small, "sessions_without_findings": v })
            )?
        );
        return Ok(());
    }
    println!(
        "Recall pass, seed {seed}: {} session(s) with no findings and at least {MIN_TOOL_CALLS} tool calls (not reviewed yet; {too_small} smaller session(s) left out).",
        pool.len()
    );
    println!(
        "Open each one (`{APP} sessions`, the Session Explorer, or `timeline --session ID`) and look for waste the rules missed."
    );
    println!("Then record: `{APP} diagnose --review ID=none` or `--review ID=R01,R03`.\n");
    for s in &pool {
        println!(
            "  {}  {}  {} events, {} requests, {} tool calls",
            s.provider,
            s.session_id,
            s.events,
            s.usage.requests,
            tools.get(&s.session_id).copied().unwrap_or(0)
        );
    }
    Ok(())
}

fn review_cmd(store: &Store, spec: &str, agent: Option<Agent>, json: bool) -> R<()> {
    let (sid, missed) = spec
        .split_once('=')
        .ok_or("expected SESSION_ID=none or SESSION_ID=R01,R03")?;
    let missed: Vec<String> = if missed.eq_ignore_ascii_case("none") {
        vec![]
    } else {
        missed
            .split(',')
            .map(|r| r.trim().to_ascii_uppercase())
            .collect()
    };
    if let Some(bad) = missed.iter().find(|r| {
        !matches!(
            r.as_str(),
            "R01" | "R02" | "R03" | "R04" | "R05" | "R06" | "R07" | "R08" | "R09"
        )
    }) {
        return Err(format!("unknown rule {bad:?}").into());
    }
    let provider = match agent {
        Some(a) => a.provider(),
        None => {
            let hits = store.sessions(&Filter {
                session_id: Some(sid.to_owned()),
                ..Default::default()
            })?;
            match hits.as_slice() {
                [s] => Provider::parse(s.provider),
                [] => return Err(format!("no session {sid:?}").into()),
                _ => return Err("several agents have this session id; pass --agent".into()),
            }
        }
    };
    store.review_session(provider, sid, &missed)?;
    if json {
        println!("{}", json!({ "session_id": sid, "missed": missed }));
    } else {
        println!(
            "reviewed {sid}: {}",
            if missed.is_empty() {
                "no missed waste".into()
            } else {
                missed.join(", ")
            }
        );
    }
    Ok(())
}

fn labels_report_cmd(store: &Store, f: &Filter, compare: Option<&Path>, json: bool) -> R<()> {
    let (findings, _) = run_diagnosis(store, f)?;
    let labels = store.feedback()?;
    #[derive(Default, serde::Serialize)]
    struct Cell {
        findings: u64,
        labelled: u64,
        accept: u64,
        reject: u64,
        ignore: u64,
        precision: Option<f64>,
        ci95: Option<(f64, f64)>,
        exploratory: bool,
    }
    let mut cells: std::collections::BTreeMap<String, Cell> = Default::default();
    for x in &findings {
        let c = cells
            .entry(format!(
                "{} {}",
                x.rule_id,
                format!("{:?}", x.confidence_level).to_lowercase()
            ))
            .or_default();
        c.findings += 1;
        match labels.get(&x.finding_id).map(String::as_str) {
            Some("accept") => {
                c.labelled += 1;
                c.accept += 1
            }
            Some("reject") => {
                c.labelled += 1;
                c.reject += 1
            }
            Some("ignore") => {
                c.labelled += 1;
                c.ignore += 1
            }
            _ => {}
        }
    }
    for c in cells.values_mut() {
        let judged = c.accept + c.reject;
        c.precision = (judged > 0).then_some(c.accept as f64 / judged as f64);
        c.ci95 = wilson(c.accept, judged);
        c.exploratory = judged < 10;
    }
    // Recall pass (P4-07c): reviewed sessions without findings that still had waste.
    let reviews = store.session_reviews()?;
    let missed_sessions = reviews.iter().filter(|r| !r.2.is_empty()).count() as u64;
    let mut by_rule: std::collections::BTreeMap<String, u64> = Default::default();
    for r in &reviews {
        for m in &r.2 {
            *by_rule.entry(m.clone()).or_default() += 1;
        }
    }
    let recall = json!({
        "reviewed_sessions": reviews.len(),
        "sessions_with_missed_waste": missed_sessions,
        "miss_rate": (!reviews.is_empty()).then_some(missed_sessions as f64 / reviews.len() as f64),
        "ci95": wilson(missed_sessions, reviews.len() as u64),
        "missed_by_rule": by_rule,
        "exploratory": reviews.len() < 10,
    });
    let agreement = match compare {
        Some(p) => {
            let other = Store::open(p)?.feedback()?;
            let pairs: Vec<(String, String)> = findings
                .iter()
                .filter_map(|x| {
                    Some((
                        labels.get(&x.finding_id)?.clone(),
                        other.get(&x.finding_id)?.clone(),
                    ))
                })
                .collect();
            let agree = pairs.iter().filter(|(a, b)| a == b).count();
            Some(
                json!({ "paired_findings": pairs.len(), "raw_agreement": if pairs.is_empty() { None } else { Some(agree as f64 / pairs.len() as f64) }, "cohen_kappa": cohen_kappa(&pairs) }),
            )
        }
        None => None,
    };
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "rule_version": diagnose::RULE_VERSION,
                "precision_definition": "accept / (accept + reject); ignore = could not judge, excluded",
                "cells": cells,
                "agreement": agreement,
                "recall_pass": recall,
                "note": "Precision from finding labels; the recall pass estimates how often a reviewed session without findings still had waste.",
            }))?
        );
        return Ok(());
    }
    println!(
        "Labelled precision by rule × confidence (accept / (accept + reject); 'ignore' excluded)\n"
    );
    println!(
        "{:<14} {:>8} {:>8} {:>7} {:>7} {:>7} {:>10}  95% interval",
        "stratum", "findings", "labelled", "accept", "reject", "ignore", "precision"
    );
    for (k, c) in &cells {
        println!(
            "{:<14} {:>8} {:>8} {:>7} {:>7} {:>7} {:>10}  {}{}",
            k,
            c.findings,
            c.labelled,
            c.accept,
            c.reject,
            c.ignore,
            c.precision.map_or("n/a".into(), |p| format!("{p:.2}")),
            c.ci95
                .map_or("n/a".into(), |(a, b)| format!("[{a:.2}, {b:.2}]")),
            if c.exploratory && c.labelled > 0 {
                "  (fewer than 10 judged: exploratory)"
            } else {
                ""
            }
        );
    }
    if let Some(a) = agreement {
        println!("\nSecond annotator: {a}");
    }
    println!("\nRecall pass: {recall}");
    println!(
        "A miss rate over reviewed sessions without findings; it bounds recall, it is not recall itself (see the rubric §5)."
    );
    Ok(())
}

fn data_cmd(store: &mut Store, cmd: DataCmd) -> R<()> {
    use token_autopsy_store::purge::PurgeScope;
    match cmd {
        DataCmd::Purge {
            agent,
            session,
            before,
            project,
            all,
            everything,
            yes,
            json,
        } => {
            let scope = PurgeScope {
                agent: agent.map(|a| a.provider().as_str().to_owned()),
                session_id: session,
                before,
                project,
                all,
                everything,
            };
            let plan = store.purge_preview(&scope)?;
            let done = if yes {
                Some(store.purge(&scope, &plan.confirm_token)?)
            } else {
                None
            };
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "plan": plan, "deleted": done }))?
                );
            } else {
                let c = &plan.counts;
                println!(
                    "{} sessions, {} events, {} usage rows{}{}",
                    c.sessions,
                    c.events,
                    c.usage,
                    if c.cursors_forgotten > 0 {
                        format!(", {} import cursors", c.cursors_forgotten)
                    } else {
                        String::new()
                    },
                    if scope.everything {
                        format!(
                            ", {} labels, {} acceptance specs, {} experiment batches, {} allowed folders",
                            c.labels,
                            c.acceptance_specs,
                            c.experiment_batches,
                            c.authorized_folders
                        )
                    } else {
                        String::new()
                    }
                );
                for n in &plan.notes {
                    println!("  {n}");
                }
                if done.is_some() {
                    println!("Deleted.");
                } else {
                    println!("Nothing deleted yet. Re-run with --yes to delete exactly this.");
                }
            }
            Ok(())
        }
        DataCmd::Rebuild { yes, json } => {
            let (files, missing) = store.rebuild_preview()?;
            if !yes {
                if json {
                    println!(
                        "{}",
                        json!({ "imported_files": files, "missing_files": missing, "rebuilt": false })
                    );
                } else {
                    println!(
                        "A rebuild drops all imported rows and re-imports {files} log file(s) from the allowed folders."
                    );
                    if missing > 0 {
                        println!(
                            "  WARNING: {missing} of them no longer exist; their data would be lost."
                        );
                    }
                    println!(
                        "Labels, acceptance specs, experiments and allowed folders are kept. Re-run with --yes."
                    );
                }
                return Ok(());
            }
            store.clear_imported()?;
            let (seen, failures, report, retained) =
                token_autopsy_server::service::rescan_authorized(store)?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(
                        &json!({ "rebuilt": true, "missing_files": missing, "files": seen, "failures": failures, "report": report, "retention_deleted": retained })
                    )?
                );
            } else {
                println!(
                    "Rebuilt from {seen} file(s): {} requests, {} events ({failures} failures).",
                    report.usage_inserted, report.events_inserted
                );
            }
            Ok(())
        }
        DataCmd::Retention { days, off, json } => {
            if off {
                store.set_retention_days(None)?;
            } else if let Some(d) = days {
                store.set_retention_days(Some(d))?;
            }
            let applied = if off || days.is_some() {
                store
                    .apply_retention(token_autopsy_store::purge::today_day())?
                    .map_or(0, |c| c.events + c.usage)
            } else {
                0
            };
            let cur = store.retention_days()?;
            if json {
                println!(
                    "{}",
                    json!({ "retention_days": cur, "deleted_now": applied })
                );
            } else {
                match cur {
                    Some(d) => println!(
                        "Keeping {d} day(s) of events and usage ({applied} rows deleted now)."
                    ),
                    None => println!("Keeping everything (no retention limit)."),
                }
            }
            Ok(())
        }
    }
}

fn wrapped_text(w: &token_autopsy_report::wrapped::Wrapped) -> String {
    use std::fmt::Write as _;
    use token_autopsy_analysis::flamegraph::group;
    let mut s = String::new();
    let period = match (&w.period.start, &w.period.end) {
        (Some(a), Some(b)) => format!("{a} to {b} (UTC)"),
        _ => "all time".into(),
    };
    let demo = if w.data == "DEMO" {
        "  [DEMO data]"
    } else {
        ""
    };
    let _ = writeln!(s, "{APP} Wrapped: {period}{demo}");
    let t = w.usage.total;
    let unk = if t.unknown_count > 0 {
        format!("  (+ {} requests with unknown usage)", t.unknown_count)
    } else {
        String::new()
    };
    let _ = writeln!(s, "  known tokens: {}{unk}", group(t.known));
    let _ = writeln!(
        s,
        "  sessions: {}   requests: {}   active days: {}",
        w.sessions, w.usage.requests, w.active_days
    );
    if let Some(prev) = w.previous_period_total {
        let unk = if prev.unknown_count > 0 {
            format!(" (+ {} unknown)", prev.unknown_count)
        } else {
            String::new()
        };
        let _ = writeln!(
            s,
            "  previous period: {} known tokens{unk}",
            group(prev.known)
        );
    }
    let share = w.cache_read_share.map_or("N/A".into(), |x| {
        format!(
            "{:.1}% (over {} requests)",
            x * 100.0,
            w.cache_share_basis_requests
        )
    });
    let _ = writeln!(s, "  cache read share of input: {share}");
    let cost = w.cost_usd_estimate.as_ref().map_or("N/A".into(), |c| {
        format!(
            "${c} ({} coverage, API-equivalent list price)",
            w.cost_coverage
        )
    });
    let _ = writeln!(s, "  estimated cost: {cost}");
    if let Some(d) = &w.busiest_day {
        let _ = writeln!(
            s,
            "  busiest day: {} ({} known tokens)",
            d.day,
            group(d.total.known)
        );
    }
    if !w.top_models.is_empty() {
        let m: Vec<String> = w
            .top_models
            .iter()
            .map(|(m, n)| format!("{m} ({n})"))
            .collect();
        let _ = writeln!(s, "  top models: {}", m.join(", "));
    }
    let r: Vec<String> = w
        .findings_by_rule
        .iter()
        .map(|(r, n)| format!("{r} x{n}"))
        .collect();
    let rules = if r.is_empty() {
        String::new()
    } else {
        format!(": {}", r.join(", "))
    };
    let _ = writeln!(
        s,
        "  waste candidates: {} ({} high confidence){rules}",
        w.findings, w.high_confidence_findings
    );
    for n in &w.notes {
        let _ = writeln!(s, "  note: {n}");
    }
    s
}

fn parse_day(s: &str) -> Result<String, String> {
    match token_autopsy_air::parse_rfc3339_ms(&format!("{s}T00:00:00Z")) {
        Some(_) if s.len() == 10 => Ok(s.to_owned()),
        _ => Err(format!("expected a date like 2026-11-27, got {s:?}")),
    }
}

fn print_cost(c: &CostSummary) {
    println!("\nEstimated cost (API-equivalent list prices, not subscription spend)");
    println!(
        "  {}  ({} priced requests, {} N/A)",
        c.display(),
        c.priced_requests,
        c.unpriced_requests
    );
    for row in &c.model_breakdown {
        let name = row
            .model
            .as_deref()
            .unwrap_or("(unknown model)")
            .escape_debug();
        let total = row
            .usd
            .as_ref()
            .map_or_else(|| "N/A".to_owned(), |p| format!("${}", p.total));
        println!(
            "    {name}  {total}  ({}/{} priced)",
            row.priced_requests, row.requests
        );
        if let Some(p) = &row.usd {
            println!(
                "      input ${} · cache read ${} · cache write ${} · output ${}",
                p.input, p.cache_read, p.cache_write, p.output
            );
        }
        if !row.unpriced_reasons.is_empty() {
            println!("      N/A: {}", row.reasons());
        }
    }
    for (r, n) in &c.unpriced_reasons {
        println!("    N/A: {r} ×{n}");
    }
    if c.geo_not_reported > 0 {
        println!(
            "    {} requests had no region reported and were priced at the base rate",
            c.geo_not_reported
        );
    }
    if c.unpriced_reasons.contains_key("no_price_for_model") {
        println!("    Add prices for other models with --prices FILE (see pricing/README.md).");
    }
}

// ---- formatting ----

pub(crate) fn group(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn tally(t: Tally) -> String {
    match (t.known, t.unknown_count) {
        (k, 0) => group(k),
        (0, u) => format!("Unknown ({u})"),
        (k, u) => format!("{} + {u} unknown", group(k)),
    }
}

fn print_usage(t: &UsageTotals) {
    println!("Requests                {}", t.requests);
    println!("Input (uncached)        {}", tally(t.input_uncached));
    println!("Input (cache read)      {}", tally(t.input_cache_read));
    println!("Input (cache write)     {}", tally(t.input_cache_write));
    println!("Output                  {}", tally(t.output_total));
    println!("  of which reasoning    {}", tally(t.reasoning_subset));
    println!("Total input             {}", tally(t.input_total));
    println!("Total                   {}", tally(t.total));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wilson_and_kappa() {
        // Known values: 8/10 → [0.49, 0.94] (Wilson 95%).
        let (lo, hi) = wilson(8, 10).unwrap();
        assert!(
            (lo - 0.490).abs() < 0.005 && (hi - 0.943).abs() < 0.005,
            "{lo} {hi}"
        );
        assert_eq!(wilson(0, 0), None);
        let (lo, hi) = wilson(0, 5).unwrap();
        assert!(lo == 0.0 && hi > 0.4);
        let s = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(
            cohen_kappa(&[s("accept", "accept"), s("reject", "reject")]),
            Some(1.0)
        );
        // Agreement no better than chance → 0.
        let k = cohen_kappa(&[
            s("accept", "accept"),
            s("accept", "reject"),
            s("reject", "accept"),
            s("reject", "reject"),
        ])
        .unwrap();
        assert!(k.abs() < 1e-9);
        assert_eq!(cohen_kappa(&[]), None);
    }

    #[test]
    fn utc_formatting_round_trips() {
        for s in [
            "1970-01-01T00:00:00Z",
            "2024-02-29T23:59:59Z",
            "2026-11-27T08:05:09Z",
            "1999-12-31T00:00:00Z",
        ] {
            let ms = token_autopsy_air::parse_rfc3339_ms(s).unwrap();
            assert_eq!(fmt_utc(ms), s.replace('T', " "));
        }
        assert_eq!(fmt_ms(4_000), "4.0s");
        assert_eq!(fmt_ms(594_000), "9m 54s");
        assert_eq!(fmt_ms(3_723_000), "1h 02m 03s");
    }

    #[test]
    fn grouping() {
        assert_eq!(group(0), "0");
        assert_eq!(group(999), "999");
        assert_eq!(group(1000), "1,000");
        assert_eq!(group(15885), "15,885");
        assert_eq!(group(1234567), "1,234,567");
    }

    #[test]
    fn tally_shows_unknown_explicitly() {
        assert_eq!(
            tally(Tally {
                known: 5,
                unknown_count: 0
            }),
            "5"
        );
        assert_eq!(
            tally(Tally {
                known: 0,
                unknown_count: 2
            }),
            "Unknown (2)"
        );
        assert_eq!(
            tally(Tally {
                known: 110,
                unknown_count: 1
            }),
            "110 + 1 unknown"
        );
    }
}
