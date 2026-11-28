//! E8 performance (AGENTS.md §9): ingestion throughput, warm query
//! latency (p50/p95) and peak memory at 1k / 100k / 1M events.
//!
//! The input is a synthetic Claude Code log written by `generate` (streamed,
//! never held in memory). Sessions cycle through reads, edits, test runs,
//! failures and compactions, so the rules and the graph see realistic work.
//! Everything runs on a database file in a temporary folder, as a user would.

use std::io::{BufWriter, Write};
use std::path::Path;
use std::time::Instant;

use serde::Serialize;
use serde_json::json;
use token_autopsy_air::Provider;
use token_autopsy_analysis::diagnose::{self, Config, DiagEvent};
use token_autopsy_analysis::{Metric, build_tree};
use token_autopsy_store::{Filter, Store};

fn ts(t: i64) -> String {
    let s = 1_790_000_000 + t;
    let (d, rem) = (s / 86_400, s % 86_400);
    let z = d + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let dd = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{dd:02}T{:02}:{:02}:{:02}.000Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// Writes about `lines` log lines (each tool step is 2 lines) across
/// sessions of `per_session` steps. Returns the number of lines written.
pub fn generate(path: &Path, lines: u64, per_session: u64) -> std::io::Result<u64> {
    let mut w = BufWriter::with_capacity(1 << 20, std::fs::File::create(path)?);
    let (mut n, mut t, mut step) = (0u64, 0i64, 0u64);
    let mut session = 0u64;
    while n < lines {
        if step % per_session == 0 {
            session += 1;
            t += 600;
            let sid = format!("perf-{session:06}");
            writeln!(
                w,
                "{}",
                json!({"type":"user","sessionId":sid,"uuid":format!("{sid}-p"),"isSidechain":false,"cwd":"/work/repo","timestamp":ts(t),"message":{"role":"user","content":"SYNTHETIC PROMPT"}})
            )?;
            n += 1;
        }
        let sid = format!("perf-{session:06}");
        step += 1;
        t += 3;
        let k = step % 10;
        let (name, input, result, err) = match k {
            0..=3 => (
                "Read",
                json!({"file_path": format!("src/m{}.rs", step % 37)}),
                "SYNTHETIC FILE",
                false,
            ),
            4 => (
                "Grep",
                json!({"pattern": "fn main", "path": "src"}),
                "SYNTHETIC MATCHES",
                false,
            ),
            5 | 6 => (
                "Edit",
                json!({"file_path": format!("src/m{}.rs", step % 37), "old_string": format!("a{step}"), "new_string": format!("b{step}")}),
                "ok",
                false,
            ),
            7 => (
                "Bash",
                json!({"command": "cargo test"}),
                "Exit code 101\nerror[E0425]: cannot find value `x`",
                true,
            ),
            8 => (
                "Bash",
                json!({"command": "cargo test"}),
                "test result: ok. 12 passed",
                false,
            ),
            _ => (
                "Bash",
                json!({"command": "git status"}),
                "SYNTHETIC OUTPUT",
                false,
            ),
        };
        let id = format!("{sid}-tu{step}");
        writeln!(
            w,
            "{}",
            json!({"type":"assistant","sessionId":sid,"uuid":format!("{sid}-a{step}"),"isSidechain":false,"cwd":"/work/repo","requestId":format!("{sid}-req{step}"),"timestamp":ts(t),
            "message":{"id":format!("{sid}-msg{step}"),"type":"message","role":"assistant","model":"claude-synthetic",
            "content":[{"type":"tool_use","id":id,"name":name,"input":input}],
            "usage":{"input_tokens":10,"cache_read_input_tokens":2000 + (step % 50) * 100,"cache_creation_input_tokens":0,"output_tokens":50}}})
        )?;
        t += 2;
        writeln!(
            w,
            "{}",
            json!({"type":"user","sessionId":sid,"uuid":format!("{sid}-r{step}"),"isSidechain":false,"timestamp":ts(t),
            "message":{"role":"user","content":[{"type":"tool_result","tool_use_id":id,"content":result,"is_error":err}]}})
        )?;
        n += 2;
        if step % 200 == 0 {
            t += 10;
            writeln!(
                w,
                "{}",
                json!({"type":"system","sessionId":sid,"subtype":"compact_boundary","timestamp":ts(t)})
            )?;
            n += 1;
        }
    }
    w.flush()?;
    Ok(n)
}

/// Peak resident memory of this process in bytes, if the OS tells us.
pub fn peak_rss() -> Option<u64> {
    if cfg!(target_os = "linux") {
        let s = std::fs::read_to_string("/proc/self/status").ok()?;
        let line = s.lines().find(|l| l.starts_with("VmHWM:"))?;
        let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
        return Some(kb * 1024);
    }
    let pid = std::process::id().to_string();
    if cfg!(windows) {
        let o = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                &format!("(Get-Process -Id {pid}).PeakWorkingSet64"),
            ])
            .output()
            .ok()?;
        return String::from_utf8_lossy(&o.stdout).trim().parse().ok();
    }
    // macOS: current RSS in KiB (no peak without extra APIs).
    let o = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &pid])
        .output()
        .ok()?;
    String::from_utf8_lossy(&o.stdout)
        .trim()
        .parse::<u64>()
        .ok()
        .map(|k| k * 1024)
}

fn pct(v: &mut [f64], q: f64) -> f64 {
    v.sort_by(|a, b| a.total_cmp(b));
    let i = ((v.len() as f64 - 1.0) * q).round() as usize;
    v[i.min(v.len() - 1)]
}

#[derive(Debug, Serialize)]
pub struct Query {
    pub name: &'static str,
    pub p50_ms: f64,
    pub p95_ms: f64,
}

#[derive(Debug, Serialize)]
pub struct Result {
    pub lines: u64,
    pub events: u64,
    pub requests: u64,
    pub sessions: usize,
    pub log_bytes: u64,
    pub db_bytes: u64,
    pub import_seconds: f64,
    pub events_per_second: f64,
    pub reimport_seconds: f64,
    pub queries: Vec<Query>,
    pub peak_rss_bytes: Option<u64>,
}

fn time<F: FnMut()>(reps: usize, mut f: F) -> (f64, f64) {
    let mut v: Vec<f64> = (0..reps)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    (pct(&mut v, 0.5), pct(&mut v, 0.95))
}

/// One size: generate, import (twice: the second must add nothing), query.
pub fn run(dir: &Path, lines: u64, reps: usize) -> std::io::Result<Result> {
    let log = dir.join(format!("perf-{lines}.jsonl"));
    let db = dir.join(format!("perf-{lines}.db"));
    for p in [
        &db,
        &db.with_extension("db-wal"),
        &db.with_extension("db-shm"),
    ] {
        let _ = std::fs::remove_file(p);
    }
    let written = generate(&log, lines, 400)?;
    let mut store = Store::open(&db).map_err(std::io::Error::other)?;
    let t = Instant::now();
    store
        .ingest_file(Provider::ClaudeCode, &log)
        .map_err(std::io::Error::other)?;
    let import_seconds = t.elapsed().as_secs_f64();
    let t = Instant::now();
    let again = store
        .ingest_file(Provider::ClaudeCode, &log)
        .map_err(std::io::Error::other)?;
    let reimport_seconds = t.elapsed().as_secs_f64();
    assert_eq!(
        again.usage_inserted + again.events_inserted,
        0,
        "re-import must add nothing"
    );

    let all = Filter::default();
    let events = store.event_count(&all).map_err(std::io::Error::other)?;
    let sessions = store.sessions(&all).map_err(std::io::Error::other)?;
    let requests = store
        .usage_totals(&all)
        .map_err(std::io::Error::other)?
        .requests;
    let one = Filter {
        session_id: sessions.first().map(|s| s.session_id.clone()),
        ..Default::default()
    };
    let mut queries = Vec::new();
    let mut q = |name: &'static str, (p50, p95): (f64, f64)| {
        queries.push(Query {
            name,
            p50_ms: p50,
            p95_ms: p95,
        })
    };
    q(
        "usage totals (all)",
        time(reps, || {
            store.usage_totals(&all).expect("q");
        }),
    );
    q(
        "session list (all)",
        time(reps.min(5), || {
            store.sessions(&all).expect("q");
        }),
    );
    q(
        "flame graph (one session)",
        time(reps, || {
            let rows = store.usage_rows(&one).expect("q");
            build_tree(&rows, Metric::Total, "s");
        }),
    );
    q(
        "waste rules (one session)",
        time(reps, || {
            let evs: Vec<DiagEvent> = store
                .events(&one)
                .expect("q")
                .into_iter()
                .map(|e| DiagEvent {
                    event_id: e.event_id,
                    event_type: e.event_type,
                    timestamp_utc: e.timestamp_utc,
                    tool_call_id: e.tool_call_id,
                    request_id: e.request_id,
                    payload: e.payload,
                })
                .collect();
            let rows = store.usage_rows(&one).expect("q");
            diagnose::diagnose_session("s", &evs, &rows, &Config::default());
        }),
    );
    drop(store);
    let db_bytes = [db.clone(), db.with_extension("db-wal")]
        .iter()
        .filter_map(|p| std::fs::metadata(p).ok())
        .map(|m| m.len())
        .sum();
    let log_bytes = std::fs::metadata(&log)?.len();
    let _ = std::fs::remove_file(&log);
    Ok(Result {
        lines: written,
        events,
        requests,
        sessions: sessions.len(),
        log_bytes,
        db_bytes,
        import_seconds,
        events_per_second: events as f64 / import_seconds.max(1e-9),
        reimport_seconds,
        queries,
        peak_rss_bytes: peak_rss(),
    })
}
