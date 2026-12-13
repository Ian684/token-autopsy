//! Regression tests for the false positives found when labelling 30 real
//! findings (2026-11-29, docs/research/LABELS-2026-11-29.md). Each case is a
//! synthetic trace with the same shape as a rejected real finding, plus a
//! positive control that must still fire.

use serde_json::{Value, json};
use token_autopsy_air::Provider;
use token_autopsy_analysis::diagnose::{Config, DiagEvent, Finding, diagnose_session};
use token_autopsy_store::{Filter, Store};

/// Builds a Claude Code log. Calls and results are separate, so parallel
/// calls (several calls before their results) can be written.
#[derive(Default)]
struct Log {
    lines: Vec<String>,
    n: u32,
}

fn ts(sec: u64) -> String {
    let (d, r) = (sec / 86_400, sec % 86_400);
    format!(
        "2026-11-{:02}T{:02}:{:02}:{:02}.000Z",
        1 + d,
        r / 3600,
        r / 60 % 60,
        r % 60
    )
}

impl Log {
    fn call(&mut self, at: u64, name: &str, input: Value) -> String {
        self.n += 1;
        let n = self.n;
        let id = format!("tu{n}");
        self.lines.push(json!({"type":"assistant","sessionId":"s","uuid":format!("a{n}"),"isSidechain":false,"cwd":"/w","requestId":format!("r{n}"),"timestamp":ts(at),
            "message":{"id":format!("m{n}"),"type":"message","role":"assistant","model":"m","content":[{"type":"tool_use","id":id,"name":name,"input":input}],
            "usage":{"input_tokens":1,"cache_read_input_tokens":0,"cache_creation_input_tokens":0,"output_tokens":1}}}).to_string());
        id
    }
    fn result(&mut self, at: u64, id: &str, content: Value, err: bool) {
        self.n += 1;
        let n = self.n;
        self.lines.push(json!({"type":"user","sessionId":"s","uuid":format!("u{n}"),"isSidechain":false,"timestamp":ts(at),
            "message":{"role":"user","content":[{"type":"tool_result","tool_use_id":id,"content":content,"is_error":err}]}}).to_string());
    }
    fn step(&mut self, at: u64, name: &str, input: Value, out: &str, err: bool) {
        let id = self.call(at, name, input);
        self.result(at + 2, &id, json!(out), err);
    }
    fn bash(&mut self, at: u64, cmd: &str, out: &str, err: bool) {
        self.step(at, "Bash", json!({ "command": cmd }), out, err);
    }
    fn edit(&mut self, at: u64, path: &str, from: &str, to: &str) {
        self.step(
            at,
            "Edit",
            json!({"file_path": path, "old_string": from, "new_string": to}),
            "ok",
            false,
        );
    }
    fn read_image(&mut self, at: u64, path: &str, data: &str) {
        let id = self.call(at, "Read", json!({ "file_path": path }));
        self.result(
            at + 2,
            &id,
            json!([{"type":"image","source":{"type":"base64","media_type":"image/png","data":data}}]),
            false,
        );
    }
    fn findings(&self) -> Vec<Finding> {
        self.findings_with(&Config::default())
    }
    fn findings_with(&self, cfg: &Config) -> Vec<Finding> {
        // Tests run in parallel: every trace gets its own folder.
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let k = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("token-autopsy-labelled-{}-{k}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("s{}.jsonl", self.lines.len()));
        std::fs::write(&path, self.lines.join("\n") + "\n").unwrap();
        let mut store = Store::open_in_memory().unwrap();
        store.ingest_file(Provider::ClaudeCode, &path).unwrap();
        let f = Filter {
            session_id: Some("s".into()),
            ..Default::default()
        };
        let evs: Vec<DiagEvent> = store
            .events(&f)
            .unwrap()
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
        let rows = store.usage_rows(&f).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        diagnose_session("s", &evs, &rows, cfg)
    }
}

fn rules(f: &[Finding]) -> Vec<&'static str> {
    f.iter().map(|f| f.rule_id).collect()
}

#[test]
fn r01_a_regenerated_image_is_not_a_repeated_read() {
    // Like the rejected poster findings: read, rebuild, read again.
    let mut l = Log::default();
    for (i, data) in ["AAAA", "BBBB", "CCCC"].iter().enumerate() {
        let t = i as u64 * 60;
        l.read_image(t, "/w/poster.png", data);
        l.bash(t + 10, "python build_poster.py", "wrote poster.png", false);
    }
    assert!(!rules(&l.findings()).contains(&"R01"));

    // Same bytes after a command that names the file: the agent re-checked
    // its own output, so no repeat is claimed.
    let mut l = Log::default();
    for i in 0..3 {
        l.read_image(i * 60, "/w/poster.png", "SAME");
        l.bash(
            i * 60 + 10,
            "python build_poster.py --out poster.png",
            "wrote",
            false,
        );
    }
    assert!(!rules(&l.findings()).contains(&"R01"));

    // Control (polling): identical reads of a file that shell writes to
    // other files never named; the content is known and unchanged.
    let mut l = Log::default();
    for i in 0..3 {
        l.step(
            i * 60,
            "Read",
            json!({"file_path": "/w/task.output"}),
            "(empty)",
            false,
        );
        l.bash(i * 60 + 10, "echo x > other.txt", "", false);
    }
    assert!(rules(&l.findings()).contains(&"R01"));

    // Control: the identical image read three times with nothing between.
    let mut l = Log::default();
    for i in 0..3 {
        l.read_image(i * 30, "/w/poster.png", "SAME");
    }
    assert!(rules(&l.findings()).contains(&"R01"));

    // Control: different image data with nothing between is not a repeat.
    let mut l = Log::default();
    for (i, data) in ["A", "B", "C"].iter().enumerate() {
        l.read_image(i as u64 * 30, "/w/poster.png", data);
    }
    assert!(!rules(&l.findings()).contains(&"R01"));
}

#[test]
fn r02_a_check_after_a_shell_edit_is_verification() {
    // Like the rejected `node --check` findings: edits made by a script.
    let mut l = Log::default();
    for i in 0..3 {
        let t = i * 60;
        l.bash(
            t,
            "python - <<'EOF'\nfrom pathlib import Path\nPath('app.js').write_text('x')\nEOF",
            "",
            false,
        );
        l.bash(t + 10, "node --check app.js", "", false);
    }
    assert!(!rules(&l.findings()).contains(&"R02"));

    // Control: the same check three times with only reads between.
    let mut l = Log::default();
    for i in 0..3 {
        l.bash(i * 20, "node --check app.js", "", false);
        l.bash(i * 20 + 5, "git status --short", " M app.js", false);
    }
    assert!(rules(&l.findings()).contains(&"R02"));
}

#[test]
fn r03_attempts_days_apart_are_separate_work() {
    let mut l = Log::default();
    for day in 0..3u64 {
        let t = day * 86_400;
        l.bash(
            t,
            "node --check app.js",
            "Exit code 1\nnode : The term 'node' is not recognized",
            true,
        );
        l.edit(t + 30, "/w/app.js", &format!("a{day}"), &format!("b{day}"));
    }
    assert!(!rules(&l.findings()).contains(&"R03"));
}

#[test]
fn r03_a_syntax_error_moving_down_the_file_is_progress() {
    let mut l = Log::default();
    for (i, line) in [1472, 1508, 1800].iter().enumerate() {
        let t = i as u64 * 40;
        l.bash(
            t,
            "python -m py_compile tasks.py",
            &format!(
                "Exit code 1\n  File \"tasks.py\", line {line}\nSyntaxError: unterminated string literal (detected at line {line})"
            ),
            true,
        );
        l.edit(t + 10, "/w/tasks.py", &format!("x{i}"), &format!("y{i}"));
    }
    assert!(!rules(&l.findings()).contains(&"R03"));

    // Control: the same error at the same line after every edit.
    let mut l = Log::default();
    for i in 0..3u64 {
        l.bash(
            i * 40,
            "python -m py_compile tasks.py",
            "Exit code 1\n  File \"tasks.py\", line 1472\nSyntaxError: unterminated string literal (detected at line 1472)",
            true,
        );
        l.edit(
            i * 40 + 10,
            "/w/tasks.py",
            &format!("x{i}"),
            &format!("y{i}"),
        );
    }
    assert!(rules(&l.findings()).contains(&"R03"));
}

#[test]
fn a_search_that_finds_nothing_did_not_fail() {
    // rg exits 1 when nothing matches: checking that no bad text is left.
    let mut l = Log::default();
    for i in 0..3u64 {
        l.bash(i * 40, "rg -n 'TODO' src", "Exit code 1", true);
        l.edit(
            i * 40 + 10,
            "/w/src/a.rs",
            &format!("x{i}"),
            &format!("y{i}"),
        );
    }
    let r = rules(&l.findings());
    assert!(!r.contains(&"R03") && !r.contains(&"R06"), "{r:?}");
}

#[test]
fn r06_parallel_calls_are_not_retries() {
    // Like the rejected Firestore and git findings: one batch sent together.
    let mut l = Log::default();
    let ids: Vec<String> = ["git rev-parse HEAD", "git status --short", "git log -1"]
        .iter()
        .map(|c| l.call(0, "Bash", json!({ "command": c })))
        .collect();
    for id in &ids {
        l.result(
            2,
            id,
            json!("Exit code 128\nfatal: not a git repository (or any of the parent directories): .git"),
            true,
        );
    }
    assert!(!rules(&l.findings()).contains(&"R06"));

    // Different errors one after another: investigation, not a storm.
    let mut l = Log::default();
    l.bash(
        0,
        "cargo build --offline",
        "Exit code 101\nerror: failed to download `aho-corasick`",
        true,
    );
    l.bash(
        10,
        "ls ~/.cargo/registry/cache",
        "Exit code 2\nls: cannot access: No such file or directory",
        true,
    );
    l.bash(
        20,
        "cat Cargo.lock | head",
        "Exit code 1\ncat: Cargo.lock: Permission denied",
        true,
    );
    assert!(!rules(&l.findings()).contains(&"R06"));

    // Control: the same failure, retried after each one came back.
    let mut l = Log::default();
    for i in 0..3u64 {
        l.bash(
            i * 10,
            "git status --short",
            "Exit code 128\nfatal: not a git repository (or any of the parent directories): .git",
            true,
        );
    }
    assert!(rules(&l.findings()).contains(&"R06"));
}

/// The miss found in the recall pass: a known failure re-sent while other
/// commands succeed in between.
#[test]
fn r06_a_known_failure_resent_between_other_successes() {
    const NOT_A_REPO: &str =
        "Exit code 128\nfatal: not a git repository (or any of the parent directories): .git";
    let resent = |gap: u64, between: &str| {
        let mut l = Log::default();
        for i in 0..3u64 {
            l.bash(i * gap, "git status --short", NOT_A_REPO, true);
            l.bash(i * gap + 4, between, "ok", false);
        }
        l.findings()
    };
    let r06 = |f: &[Finding]| {
        f.iter()
            .find(|f| f.rule_id == "R06")
            .map(|f| f.confidence_level)
    };
    use token_autopsy_analysis::diagnose::Level;

    // Seconds apart, only reads between: high confidence.
    assert_eq!(r06(&resent(10, "ls src")), Some(Level::High));

    // A command that may change files between: a retry can be reasonable.
    assert_eq!(r06(&resent(10, "git init > init.log")), None);

    // A minute or more apart: may be waiting for something; low only.
    assert_eq!(r06(&resent(90, "ls src")), Some(Level::Low));

    // Hours apart: separate work.
    assert_eq!(r06(&resent(4 * 3600, "ls src")), None);

    // Parallel copies of the failing command are not retries.
    let mut l = Log::default();
    for i in 0..2u64 {
        let ids: Vec<String> = (0..2)
            .map(|_| l.call(i * 20, "Bash", json!({"command": "git status --short"})))
            .collect();
        for id in &ids {
            l.result(i * 20 + 2, id, json!(NOT_A_REPO), true);
        }
        l.bash(i * 20 + 5, "ls src", "ok", false);
    }
    assert_eq!(r06(&l.findings()), None, "two rounds of a parallel pair");
}

/// R09 (2026-11-29 sample): an output the harness cut short only counts when
/// a large part was still shown and the original was much larger.
#[test]
fn r09_oversized_output_needs_a_large_shown_part() {
    use token_autopsy_analysis::diagnose::Level;
    let big = "x".repeat(40_000); // ~10k tokens shown
    let small = "x".repeat(3_000);
    let r09 = |cmd: &str, out: String| {
        let mut l = Log::default();
        l.bash(0, cmd, &out, false);
        l.findings()
            .into_iter()
            .find(|f| f.rule_id == "R09")
            .map(|f| f.confidence_level)
    };
    // A search that returned far more than could be shown.
    assert_eq!(
        r09(
            "rg -n x .",
            format!("Warning: truncated output (original token count: 380000)\n{big}")
        ),
        Some(Level::Medium)
    );
    // Cut to a small limit the agent set itself: the agent limited output.
    assert_eq!(
        r09(
            "rg -n x .",
            format!("Warning: truncated output (original token count: 3800)\n{small}")
        ),
        None
    );
    // Barely over the limit: not "much more than needed".
    assert_eq!(
        r09(
            "rg -n x .",
            format!("Warning: truncated output (original token count: 12000)\n{big}")
        ),
        None
    );
    // Claude Code keeps only a 2 KB preview in context.
    assert_eq!(
        r09(
            "cat big.log",
            format!(
                "<persisted-output>\nOutput too large (900.0KB). Full output saved to: f\n{}",
                "x".repeat(2_000)
            )
        ),
        None
    );
    // Whole files the agent chose to read: low, shown only on request.
    assert_eq!(
        r09(
            "cat a.sol; cat b.sol",
            format!("Warning: truncated output (original token count: 60000)\n{big}")
        ),
        Some(Level::Low)
    );
}

// Calls in the initial batch cannot reuse an answer that has not arrived yet.
fn repeat_trace(name: &str, input: Value, followups: u64) -> Vec<Finding> {
    let mut log = Log::default();
    let ids: Vec<_> = (0..3).map(|at| log.call(at, name, input.clone())).collect();
    // Completions deliberately arrive in a different order from dispatch.
    for (at, i) in [1, 2, 0].into_iter().enumerate() {
        log.result(4 + at as u64, &ids[i], json!("same"), false);
    }
    for n in 0..followups {
        log.step(10 + 5 * n, name, input.clone(), "same", false);
    }
    log.findings()
}

#[test]
fn parallel_reads_are_not_sequential_retries() {
    for n in 0..=1 {
        let f = repeat_trace("Read", json!({"file_path":"/w/lib.rs"}), n);
        assert!(!rules(&f).contains(&"R01"), "{f:?}");
    }
}

#[test]
fn parallel_commands_are_not_sequential_retries() {
    for n in 0..=1 {
        let f = repeat_trace("Bash", json!({"command":"git status"}), n);
        assert!(!rules(&f).contains(&"R02"), "{f:?}");
    }
}

#[test]
fn only_calls_after_the_first_result_contribute_to_repeat_impact() {
    for (rule, name, input) in [
        ("R01", "Read", json!({"file_path":"/w/lib.rs"})),
        ("R02", "Bash", json!({"command":"git status"})),
    ] {
        let findings = repeat_trace(name, input, 2);
        let f = findings.iter().find(|f| f.rule_id == rule).unwrap();
        assert_eq!(f.event_ids.len(), 6);
        assert_eq!(f.redundant_event_ids.len(), 4);
        assert_eq!(f.impact.estimated_context_tokens, Some(2));
        assert!(
            f.counterevidence
                .iter()
                .any(|e| e.contains("2 overlapping"))
        );
    }
}

#[test]
fn a_fast_second_call_can_supply_the_first_reusable_result() {
    let mut log = Log::default();
    let input = json!({"file_path":"/w/lib.rs"});
    let slow = log.call(0, "Read", input.clone());
    let fast = log.call(1, "Read", input.clone());
    log.result(2, &fast, json!("same"), false);
    log.step(3, "Read", input.clone(), "same", false);
    log.step(6, "Read", input, "same", false);
    log.result(9, &slow, json!("same"), false);
    let findings = log.findings();
    let f = findings.iter().find(|f| f.rule_id == "R01").unwrap();
    assert_eq!(f.time_window.0, Some(ts(1)));
    assert_eq!(f.redundant_event_ids.len(), 4);
}

#[test]
fn r06_separate_work_is_not_one_failure_storm() {
    for (times, compact, expected) in [
        ([0, 10, 20], false, true),
        ([0, 10, 20], true, false),
        ([0, 10, 7200], false, false),
        ([0, 900, 1800], false, true),
        ([0, 900, 1801], false, false),
    ] {
        let mut log = Log::default();
        for (i, at) in times.into_iter().enumerate() {
            if compact && i == 2 {
                log.lines.push(
                    json!({"type":"system","subtype":"compact_boundary",
                    "sessionId":"s","uuid":"compact","timestamp":ts(at-1)})
                    .to_string(),
                );
            }
            log.bash(
                at,
                "git status",
                "Exit code 128\nfatal: not a git repository",
                true,
            );
        }
        assert_eq!(
            rules(&log.findings()).contains(&"R06"),
            expected,
            "times={times:?} compact={compact}"
        );
    }
}

#[test]
fn r06_interleaved_failures_cannot_extend_the_window_indefinitely() {
    let mut log = Log::default();
    for at in [0, 1000, 2000] {
        log.bash(
            at,
            "git status",
            "Exit code 128\nfatal: not a git repository",
            true,
        );
        log.bash(at + 5, "ls src", "ok", false);
    }
    assert!(!rules(&log.findings()).contains(&"R06"));
}

#[test]
fn calls_without_a_recorded_result_have_no_reuse_evidence() {
    let mut log = Log::default();
    for at in [0, 5, 10] {
        log.call(at, "Read", json!({"file_path":"/w/lib.rs"}));
    }
    assert!(!rules(&log.findings()).contains(&"R01"));
}

#[test]
fn event_budget_limits_both_retry_forms_even_when_close_in_time() {
    for interleaved in [false, true] {
        let mut log = Log::default();
        for t in [0, 10, 20] {
            log.bash(
                t,
                "git status",
                "Exit code 128\nfatal: not a git repository",
                true,
            );
            if interleaved {
                log.bash(t + 4, "ls src", "ok", false);
            }
        }
        assert!(rules(&log.findings()).contains(&"R06"));
        let short = Config {
            window_events: 3,
            ..Config::default()
        };
        assert!(!rules(&log.findings_with(&short)).contains(&"R06"));
    }
}

#[test]
fn r06_expired_attempt_does_not_hide_a_new_burst() {
    for interleaved in [false, true] {
        let mut log = Log::default();
        for at in [0, 1795, 1805, 1815] {
            log.bash(
                at,
                "git status",
                "Exit code 128\nfatal: not a git repository",
                true,
            );
            if interleaved {
                log.bash(at + 3, "ls src", "ok", false);
            }
        }
        let findings = log.findings();
        let storms: Vec<_> = findings.iter().filter(|f| f.rule_id == "R06").collect();
        assert_eq!(storms.len(), 1, "interleaved={interleaved}");
        assert_eq!(storms[0].time_window, (Some(ts(1795)), Some(ts(1815))));
        assert_eq!(storms[0].redundant_event_ids.len(), 4);
    }
}

#[test]
fn r06_completed_windows_do_not_reuse_evidence() {
    let mut log = Log::default();
    for at in [0, 1790, 1800, 1810, 1820, 1830] {
        log.bash(
            at,
            "git status",
            "Exit code 128\nfatal: not a git repository",
            true,
        );
    }
    let findings = log.findings();
    let storms: Vec<_> = findings.iter().filter(|f| f.rule_id == "R06").collect();
    assert_eq!(storms.len(), 2);
    assert!(
        storms[0]
            .event_ids
            .iter()
            .all(|id| !storms[1].event_ids.contains(id))
    );
}
