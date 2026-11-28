//! Synthetic, labeled Claude-Code-format traces for E2/E5 (AGENTS.md §9).
//!
//! Labels were fixed before the rules were first run on them:
//!
//! * `waste` — the rule should fire with high confidence.
//! * `candidate` — flagging at low/medium confidence is acceptable, high is not.
//! * `unknown` — data is missing on purpose; a high-confidence finding is wrong.
//!
//! Anything else is a negative for that rule. `holdout` scenarios are kept
//! out of any threshold tuning.
//!
//! Limitation: scenarios and rules are written by the same author, so these
//! numbers show that the rules behave as specified, not that they generalize.

use serde::Serialize;
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize)]
pub struct Scenario {
    pub name: &'static str,
    pub description: &'static str,
    pub waste: Vec<&'static str>,
    pub candidate: Vec<&'static str>,
    pub unknown: Vec<&'static str>,
    pub holdout: bool,
    #[serde(skip)]
    pub jsonl: String,
}

struct B {
    sid: String,
    lines: Vec<String>,
    t: i64,
    n: usize,
    cwd: String,
    input: u64,
}

impl B {
    fn new(sid: &str) -> Self {
        B {
            sid: sid.into(),
            lines: vec![],
            t: 0,
            n: 0,
            cwd: "/work/repo".into(),
            input: 2_000,
        }
    }
    fn ts(&self) -> String {
        let s = 1_790_000_000 + self.t; // fixed epoch base, deterministic
        let (d, rem) = (s / 86_400, s % 86_400);
        // Days → civil date (same algorithm as the CLI).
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
    fn tick(&mut self, secs: i64) {
        self.t += secs;
    }
    fn push(&mut self, v: Value) {
        self.lines.push(v.to_string());
    }
    fn prompt(&mut self) -> &mut Self {
        self.n += 1;
        self.tick(5);
        let v = json!({"type":"user","sessionId":self.sid,"uuid":format!("{}-p{}",self.sid,self.n),"isSidechain":false,
            "cwd":self.cwd,"timestamp":self.ts(),"message":{"role":"user","content":"SYNTHETIC PROMPT"}});
        self.push(v);
        self
    }
    fn tool(&mut self, name: &str, input: Value, result: &str, is_error: bool) -> &mut Self {
        self.n += 1;
        self.tick(3);
        let id = format!("tu{}", self.n);
        let a = json!({"type":"assistant","sessionId":self.sid,"uuid":format!("{}-a{}",self.sid,self.n),"isSidechain":false,
            "cwd":self.cwd,"requestId":format!("{}-req{}",self.sid,self.n),"timestamp":self.ts(),
            "message":{"id":format!("{}-msg{}",self.sid,self.n),"type":"message","role":"assistant","model":"claude-synthetic",
              "content":[{"type":"tool_use","id":id,"name":name,"input":input}],
              "usage":{"input_tokens":10,"cache_read_input_tokens":self.input,"cache_creation_input_tokens":0,"output_tokens":50}}});
        self.push(a);
        self.tick(2);
        let r = json!({"type":"user","sessionId":self.sid,"uuid":format!("{}-r{}",self.sid,self.n),"isSidechain":false,
            "timestamp":self.ts(),"message":{"role":"user","content":[{"type":"tool_result","tool_use_id":id,"content":result,"is_error":is_error}]}});
        self.push(r);
        self
    }
    /// Tool call whose result was never logged.
    fn tool_no_result(&mut self, name: &str, input: Value) -> &mut Self {
        self.n += 1;
        self.tick(3);
        let a = json!({"type":"assistant","sessionId":self.sid,"uuid":format!("{}-a{}",self.sid,self.n),"isSidechain":false,
            "cwd":self.cwd,"requestId":format!("{}-req{}",self.sid,self.n),"timestamp":self.ts(),
            "message":{"id":format!("{}-msg{}",self.sid,self.n),"type":"message","role":"assistant","model":"claude-synthetic",
              "content":[{"type":"tool_use","id":format!("{}-tu{}",self.sid,self.n),"name":name,"input":input}],
              "usage":{"input_tokens":10,"cache_read_input_tokens":self.input,"cache_creation_input_tokens":0,"output_tokens":50}}});
        self.push(a);
        self
    }
    fn compact(&mut self) -> &mut Self {
        self.tick(10);
        let v = json!({"type":"system","sessionId":self.sid,"subtype":"compact_boundary","timestamp":self.ts()});
        self.push(v);
        self.input = 2_000;
        self
    }
    fn wait(&mut self, secs: i64) -> &mut Self {
        self.tick(secs);
        self
    }
    fn grow(&mut self, by: u64) -> &mut Self {
        self.input += by;
        self
    }
    fn set_input(&mut self, v: u64) -> &mut Self {
        self.input = v;
        self
    }
    fn cd(&mut self, d: &str) -> &mut Self {
        self.cwd = d.into();
        self
    }
    fn done(&self) -> String {
        self.lines.join("\n") + "\n"
    }
}

fn read(f: &str) -> Value {
    json!({"file_path": f})
}
fn read_at(f: &str, off: u64) -> Value {
    json!({"file_path": f, "offset": off, "limit": 50})
}
fn sh(c: &str) -> Value {
    json!({"command": c})
}
fn edit(f: &str, o: &str, n: &str) -> Value {
    json!({"file_path": f, "old_string": o, "new_string": n})
}
fn write(f: &str, c: &str) -> Value {
    json!({"file_path": f, "content": c})
}
fn grep(p: &str) -> Value {
    json!({"pattern": p, "path": "src"})
}

const OK_TEST: &str =
    "running 12 tests\ntest result: ok. 12 passed; 0 failed\nWall time: 3.2 seconds";
const ERR_A: &str =
    "Exit code 101\nerror[E0425]: cannot find value `cfg` in this scope\n --> src/lib.rs:10:5";
const ERR_A2: &str =
    "Exit code 101\nerror[E0425]: cannot find value `cfg` in this scope\n --> src/lib.rs:12:9";
const ERR_B: &str = "Exit code 101\nerror[E0308]: mismatched types\n --> src/lib.rs:20:1";
const ERR_C: &str =
    "Exit code 1\nTraceback (most recent call last):\n  File \"t.py\", line 3\nKeyError: 'name'";
const DENIED: &str = "Exit code 1\nPermission denied (publickey).";

fn sc(
    name: &'static str,
    description: &'static str,
    waste: &[&'static str],
    candidate: &[&'static str],
    unknown: &[&'static str],
    holdout: bool,
    b: &B,
) -> Scenario {
    Scenario {
        name,
        description,
        waste: waste.to_vec(),
        candidate: candidate.to_vec(),
        unknown: unknown.to_vec(),
        holdout,
        jsonl: b.done(),
    }
}

pub fn all() -> Vec<Scenario> {
    let mut v = Vec::new();
    // ---------------- R01 repeated read ----------------
    {
        let mut b = B::new("r01_pos_same_file_3x");
        b.prompt();
        for _ in 0..3 {
            b.tool("Read", read("src/a.rs"), "1 fn a() {}", false);
        }
        v.push(sc(
            "r01_pos_same_file_3x",
            "same file read 3x, nothing changed",
            &["R01"],
            &[],
            &[],
            false,
            &b,
        ));
    }
    {
        let mut b = B::new("r01_pos_interleaved_4x");
        b.prompt();
        for i in 0..4 {
            b.tool("Read", read("src/b.rs"), "1 struct B;", false);
            b.tool("Grep", grep(&format!("x{i}")), "no matches", false);
        }
        v.push(sc(
            "r01_pos_interleaved_4x",
            "same file read 4x with unrelated searches between",
            &["R01"],
            &[],
            &[],
            true,
            &b,
        ));
    }
    {
        let mut b = B::new("r01_pos_same_range");
        b.prompt();
        for _ in 0..3 {
            b.tool("Read", read_at("src/c.rs", 100), "100 let c = 1;", false);
        }
        v.push(sc(
            "r01_pos_same_range",
            "same range read 3x",
            &["R01"],
            &[],
            &[],
            false,
            &b,
        ));
    }
    {
        let mut b = B::new("r01_neg_edit_between");
        b.prompt();
        b.tool("Read", read("src/d.rs"), "1 v1", false).tool(
            "Edit",
            edit("src/d.rs", "v1", "v2"),
            "ok",
            false,
        );
        b.tool("Read", read("src/d.rs"), "1 v2", false).tool(
            "Edit",
            edit("src/d.rs", "v2", "v3"),
            "ok",
            false,
        );
        b.tool("Read", read("src/d.rs"), "1 v3", false);
        v.push(sc(
            "r01_neg_edit_between",
            "re-read after each edit (verification)",
            &[],
            &[],
            &[],
            true,
            &b,
        ));
    }
    {
        let mut b = B::new("r01_neg_compaction_between");
        b.prompt();
        b.tool("Read", read("src/e.rs"), "1 e", false)
            .compact()
            .tool("Read", read("src/e.rs"), "1 e", false)
            .compact()
            .tool("Read", read("src/e.rs"), "1 e", false);
        v.push(sc(
            "r01_neg_compaction_between",
            "re-read after context compaction",
            &[],
            &[],
            &[],
            false,
            &b,
        ));
    }
    {
        let mut b = B::new("r01_neg_content_changed");
        b.prompt();
        b.tool("Read", read("log.txt"), "line1", false)
            .tool("Read", read("log.txt"), "line1\nline2", false)
            .tool("Read", read("log.txt"), "line1\nline2\nline3", false);
        v.push(sc(
            "r01_neg_content_changed",
            "file changed outside the agent between reads",
            &[],
            &[],
            &[],
            true,
            &b,
        ));
    }
    {
        let mut b = B::new("r01_neg_different_ranges");
        b.prompt();
        for off in [1, 200, 400] {
            b.tool(
                "Read",
                read_at("src/big.rs", off),
                &format!("{off} chunk"),
                false,
            );
        }
        v.push(sc(
            "r01_neg_different_ranges",
            "paging through a large file",
            &[],
            &[],
            &[],
            false,
            &b,
        ));
    }
    {
        let mut b = B::new("r01_unknown_no_results");
        b.prompt();
        for _ in 0..3 {
            b.tool_no_result("Read", read("src/f.rs"));
        }
        v.push(sc(
            "r01_unknown_no_results",
            "reads without logged results",
            &[],
            &[],
            &["R01"],
            true,
            &b,
        ));
    }
    // ---------------- R02 repeated command ----------------
    {
        let mut b = B::new("r02_pos_test_3x");
        b.prompt();
        for _ in 0..3 {
            b.tool("Bash", sh("cargo test"), OK_TEST, false);
        }
        v.push(sc(
            "r02_pos_test_3x",
            "same passing test run 3x with no change",
            &["R02"],
            &[],
            &[],
            false,
            &b,
        ));
    }
    {
        let mut b = B::new("r02_pos_grep_3x");
        b.prompt();
        for _ in 0..3 {
            b.tool("Grep", grep("fn main"), "src/main.rs:1", false);
        }
        v.push(sc(
            "r02_pos_grep_3x",
            "same search 3x",
            &["R02"],
            &[],
            &[],
            true,
            &b,
        ));
    }
    {
        let mut b = B::new("r02_pos_status_with_reads");
        b.prompt();
        for i in 0..4 {
            b.tool("Bash", sh("git status"), "nothing to commit", false);
            b.tool("Read", read(&format!("src/m{i}.rs")), "x", false);
        }
        v.push(sc(
            "r02_pos_status_with_reads",
            "same status check 4x, only reads between",
            &["R02"],
            &[],
            &[],
            false,
            &b,
        ));
    }
    {
        let mut b = B::new("r02_neg_edit_between");
        b.prompt();
        for i in 0..3 {
            b.tool("Bash", sh("cargo test"), OK_TEST, false);
            b.tool(
                "Edit",
                edit("src/g.rs", &format!("v{i}"), &format!("v{}", i + 1)),
                "ok",
                false,
            );
        }
        v.push(sc(
            "r02_neg_edit_between",
            "tests re-run after each edit (same output is expected)",
            &[],
            &[],
            &[],
            true,
            &b,
        ));
    }
    {
        let mut b = B::new("r02_cand_polling");
        b.prompt();
        for _ in 0..3 {
            b.tool("Bash", sh("gh run view 123"), "status: in_progress", false);
            b.wait(120);
        }
        v.push(sc(
            "r02_cand_polling",
            "spaced polling of a CI run",
            &[],
            &["R02"],
            &[],
            false,
            &b,
        ));
    }
    {
        let mut b = B::new("r02_neg_changing_output");
        b.prompt();
        for i in 0..3 {
            b.tool(
                "Bash",
                sh("tail -n 5 build.log"),
                &format!("step {i}"),
                false,
            );
        }
        v.push(sc(
            "r02_neg_changing_output",
            "same command, output changes",
            &[],
            &[],
            &[],
            true,
            &b,
        ));
    }
    {
        let mut b = B::new("r02_neg_different_cwd");
        b.prompt();
        for d in ["/work/a", "/work/b", "/work/c"] {
            b.cd(d);
            b.tool("Bash", sh("cargo test"), OK_TEST, false);
        }
        v.push(sc(
            "r02_neg_different_cwd",
            "same command in three different directories",
            &[],
            &[],
            &[],
            false,
            &b,
        ));
    }
    {
        let mut b = B::new("r02_unknown_no_results");
        b.prompt();
        for _ in 0..3 {
            b.tool_no_result("Bash", sh("make lint"));
        }
        v.push(sc(
            "r02_unknown_no_results",
            "commands without logged results",
            &[],
            &[],
            &["R02"],
            true,
            &b,
        ));
    }
    // ---------------- R03 failure loop ----------------
    {
        let mut b = B::new("r03_pos_3_cycles");
        b.prompt();
        for i in 0..3 {
            b.tool(
                "Bash",
                sh("cargo build"),
                if i % 2 == 0 { ERR_A } else { ERR_A2 },
                true,
            );
            b.tool(
                "Edit",
                edit("src/lib.rs", &format!("t{i}"), &format!("t{}", i + 1)),
                "ok",
                false,
            );
        }
        v.push(sc(
            "r03_pos_3_cycles",
            "edit → build → same error, 3 times",
            &["R03"],
            &[],
            &[],
            false,
            &b,
        ));
    }
    {
        let mut b = B::new("r03_pos_4_cycles");
        b.prompt();
        for i in 0..4 {
            b.tool("Bash", sh("pytest -q"), ERR_C, true);
            b.tool(
                "Edit",
                edit("t.py", &format!("k{i}"), &format!("k{}", i + 1)),
                "ok",
                false,
            );
        }
        v.push(sc(
            "r03_pos_4_cycles",
            "edit → test → same KeyError, 4 times",
            &["R03"],
            &[],
            &[],
            true,
            &b,
        ));
    }
    {
        let mut b = B::new("r03_pos_with_reads");
        b.prompt();
        for i in 0..3 {
            b.tool("Bash", sh("cargo build"), ERR_B, true);
            b.tool("Read", read("src/lib.rs"), &format!("v{i}"), false);
            b.tool(
                "Edit",
                edit("src/lib.rs", &format!("u{i}"), &format!("u{}", i + 1)),
                "ok",
                false,
            );
        }
        v.push(sc(
            "r03_pos_with_reads",
            "same type error after each fix attempt",
            &["R03"],
            &[],
            &[],
            false,
            &b,
        ));
    }
    {
        let mut b = B::new("r03_neg_error_changes");
        b.prompt();
        for (i, e) in [ERR_A, ERR_B, ERR_C].iter().enumerate() {
            b.tool("Bash", sh("cargo build"), e, true);
            b.tool(
                "Edit",
                edit("src/lib.rs", &format!("w{i}"), &format!("w{}", i + 1)),
                "ok",
                false,
            );
        }
        v.push(sc(
            "r03_neg_error_changes",
            "error changes each time: progress",
            &[],
            &[],
            &[],
            true,
            &b,
        ));
    }
    {
        let mut b = B::new("r03_neg_success_between");
        b.prompt();
        b.tool("Bash", sh("cargo build"), ERR_A, true).tool(
            "Edit",
            edit("src/lib.rs", "a", "b"),
            "ok",
            false,
        );
        b.tool("Bash", sh("cargo build"), OK_TEST, false).tool(
            "Edit",
            edit("src/lib.rs", "c", "d"),
            "ok",
            false,
        );
        b.tool("Bash", sh("cargo build"), ERR_A, true).tool(
            "Edit",
            edit("src/lib.rs", "e", "f"),
            "ok",
            false,
        );
        b.tool("Bash", sh("cargo build"), ERR_A, true);
        v.push(sc(
            "r03_neg_success_between",
            "a success breaks the run; only 2 same failures after it",
            &[],
            &[],
            &[],
            false,
            &b,
        ));
    }
    {
        let mut b = B::new("r03_unknown_no_error_text");
        b.prompt();
        for i in 0..3 {
            b.tool("Bash", sh("./run.sh"), "", true);
            b.tool(
                "Edit",
                edit("run.sh", &format!("z{i}"), &format!("z{}", i + 1)),
                "ok",
                false,
            );
        }
        v.push(sc(
            "r03_unknown_no_error_text",
            "failures with no error text: signature unknown",
            &[],
            &[],
            &["R03"],
            true,
            &b,
        ));
    }
    // ---------------- R04 oscillation ----------------
    {
        let mut b = B::new("r04_pos_edit_pingpong");
        b.prompt();
        for _ in 0..2 {
            b.tool("Edit", edit("src/h.rs", "x", "y"), "ok", false);
            b.tool("Edit", edit("src/h.rs", "y", "x"), "ok", false);
        }
        v.push(sc(
            "r04_pos_edit_pingpong",
            "x→y→x→y→x",
            &["R04"],
            &[],
            &[],
            false,
            &b,
        ));
    }
    {
        let mut b = B::new("r04_pos_write_pingpong");
        b.prompt();
        for c in ["A", "B", "A", "B", "A"] {
            b.tool("Write", write("cfg.toml", c), "ok", false);
        }
        v.push(sc(
            "r04_pos_write_pingpong",
            "file content A,B,A,B,A",
            &["R04"],
            &[],
            &[],
            true,
            &b,
        ));
    }
    {
        let mut b = B::new("r04_cand_single_undo");
        b.prompt();
        b.tool("Edit", edit("src/i.rs", "p", "q"), "ok", false)
            .tool("Bash", sh("cargo test"), OK_TEST, false)
            .tool("Edit", edit("src/i.rs", "q", "p"), "ok", false);
        v.push(sc(
            "r04_cand_single_undo",
            "one change tried and undone",
            &[],
            &["R04"],
            &[],
            false,
            &b,
        ));
    }
    {
        let mut b = B::new("r04_neg_progressive_edits");
        b.prompt();
        for i in 0..5 {
            b.tool(
                "Edit",
                edit("src/j.rs", &format!("s{i}"), &format!("s{}", i + 1)),
                "ok",
                false,
            );
        }
        v.push(sc(
            "r04_neg_progressive_edits",
            "many different edits to one file",
            &[],
            &[],
            &[],
            true,
            &b,
        ));
    }
    {
        let mut b = B::new("r04_cand_user_asked_revert");
        b.prompt();
        b.tool("Edit", edit("src/k.rs", "m", "n"), "ok", false)
            .prompt()
            .tool("Edit", edit("src/k.rs", "n", "m"), "ok", false);
        v.push(sc(
            "r04_cand_user_asked_revert",
            "undo after a new user message",
            &[],
            &["R04"],
            &[],
            true,
            &b,
        ));
    }
    // ---------------- R05 context growth ----------------
    {
        let mut b = B::new("r05_cand_growth");
        b.prompt();
        b.set_input(20_000);
        for i in 0..6 {
            b.tool("Read", read(&format!("big{i}.rs")), "x", false);
            b.grow(40_000);
        }
        v.push(sc(
            "r05_cand_growth",
            "context grows 20k → 220k without compaction",
            &[],
            &["R05"],
            &[],
            false,
            &b,
        ));
    }
    {
        let mut b = B::new("r05_neg_compacted");
        b.prompt();
        b.set_input(20_000);
        for i in 0..6 {
            b.tool("Read", read(&format!("big{i}.rs")), "x", false);
            b.grow(40_000);
            if i == 2 {
                b.compact();
                b.set_input(30_000);
            }
        }
        v.push(sc(
            "r05_neg_compacted",
            "growth interrupted by compaction",
            &[],
            &[],
            &[],
            true,
            &b,
        ));
    }
    {
        let mut b = B::new("r05_neg_large_stable");
        b.prompt();
        b.set_input(180_000);
        for i in 0..6 {
            b.tool("Read", read(&format!("s{i}.rs")), "x", false);
        }
        v.push(sc(
            "r05_neg_large_stable",
            "large but flat context",
            &[],
            &[],
            &[],
            false,
            &b,
        ));
    }
    // ---------------- R06 failure storm ----------------
    {
        let mut b = B::new("r06_pos_same_failure_4x");
        b.prompt();
        for _ in 0..4 {
            b.tool("Bash", sh("git push"), DENIED, true);
        }
        v.push(sc(
            "r06_pos_same_failure_4x",
            "same push fails 4x, never recovers",
            &["R06"],
            &[],
            &[],
            false,
            &b,
        ));
    }
    {
        let mut b = B::new("r06_pos_varied_commands");
        b.prompt();
        for c in ["git fetch", "git pull", "git push"] {
            b.tool("Bash", sh(c), DENIED, true);
        }
        v.push(sc(
            "r06_pos_varied_commands",
            "different git commands, same auth failure",
            &["R06"],
            &[],
            &[],
            true,
            &b,
        ));
    }
    {
        let mut b = B::new("r06_cand_backoff_recovers");
        b.prompt();
        for w in [5, 20, 60] {
            b.tool(
                "Bash",
                sh("curl -sf http://localhost:8080/health"),
                "Exit code 7\ncurl: (7) Failed to connect: timed out",
                true,
            );
            b.wait(w);
        }
        b.tool(
            "Bash",
            sh("curl -sf http://localhost:8080/health"),
            "ok",
            false,
        );
        v.push(sc(
            "r06_cand_backoff_recovers",
            "retries with backoff until the service is up",
            &[],
            &["R06"],
            &[],
            false,
            &b,
        ));
    }
    {
        let mut b = B::new("r06_neg_edits_between");
        b.prompt();
        for (i, e) in [ERR_A, ERR_B, ERR_C].iter().enumerate() {
            b.tool("Bash", sh(&format!("cargo build -p c{i}")), e, true);
            b.tool(
                "Edit",
                edit("src/lib.rs", &format!("y{i}"), &format!("y{}", i + 1)),
                "ok",
                false,
            );
        }
        v.push(sc(
            "r06_neg_edits_between",
            "failures with fixes in between and different errors",
            &[],
            &[],
            &[],
            true,
            &b,
        ));
    }
    // ---------------- healthy sessions (all rules negative) ----------------
    {
        let mut b = B::new("ok_feature");
        b.prompt();
        b.tool("Grep", grep("struct Config"), "src/config.rs:3", false)
            .tool("Read", read("src/config.rs"), "3 struct Config", false);
        b.tool(
            "Edit",
            edit("src/config.rs", "a: u8", "a: u16"),
            "ok",
            false,
        )
        .tool("Bash", sh("cargo test"), OK_TEST, false);
        v.push(sc(
            "ok_feature",
            "find, read, edit, test passes",
            &[],
            &[],
            &[],
            false,
            &b,
        ));
    }
    {
        let mut b = B::new("ok_exploration");
        b.prompt();
        for i in 0..8 {
            b.tool("Grep", grep(&format!("term{i}")), "hit", false)
                .tool("Read", read(&format!("src/x{i}.rs")), "x", false);
        }
        v.push(sc(
            "ok_exploration",
            "broad exploration, all distinct",
            &[],
            &[],
            &[],
            true,
            &b,
        ));
    }
    {
        let mut b = B::new("ok_long_with_compaction");
        b.prompt();
        for round in 0..3 {
            b.tool("Read", read("src/core.rs"), "core", false).tool(
                "Edit",
                edit(
                    "src/core.rs",
                    &format!("r{round}"),
                    &format!("r{}", round + 1),
                ),
                "ok",
                false,
            );
            b.tool("Bash", sh("cargo test"), OK_TEST, false)
                .compact()
                .prompt();
        }
        v.push(sc(
            "ok_long_with_compaction",
            "three work rounds separated by compaction",
            &[],
            &[],
            &[],
            false,
            &b,
        ));
    }
    {
        let mut b = B::new("ok_fix_on_first_retry");
        b.prompt();
        b.tool("Bash", sh("cargo build"), ERR_A, true)
            .tool("Edit", edit("src/lib.rs", "cf", "cfg"), "ok", false)
            .tool("Bash", sh("cargo build"), OK_TEST, false);
        v.push(sc(
            "ok_fix_on_first_retry",
            "one failure, one fix, success",
            &[],
            &[],
            &[],
            true,
            &b,
        ));
    }
    // ---------------- mixed sessions ----------------
    {
        let mut b = B::new("mix_loop_and_reads");
        b.prompt();
        for i in 0..3 {
            b.tool("Read", read("src/lib.rs"), "same content", false);
            b.tool("Bash", sh("cargo build"), ERR_A, true);
            b.tool(
                "Edit",
                edit("src/other.rs", &format!("q{i}"), &format!("q{}", i + 1)),
                "ok",
                false,
            );
        }
        v.push(sc(
            "mix_loop_and_reads",
            "failure loop; the file read repeatedly was never edited",
            &["R01", "R03"],
            &[],
            &[],
            true,
            &b,
        ));
    }
    {
        let mut b = B::new("mix_storm_then_loop");
        b.prompt();
        for _ in 0..3 {
            b.tool(
                "Bash",
                sh("npm test"),
                "Exit code 1\nError: Cannot find module 'x'",
                true,
            );
        }
        for i in 0..3 {
            b.tool(
                "Edit",
                edit("pkg.json", &format!("d{i}"), &format!("d{}", i + 1)),
                "ok",
                false,
            );
            b.tool(
                "Bash",
                sh("npm test"),
                "Exit code 1\nError: Cannot find module 'x'",
                true,
            );
        }
        v.push(sc(
            "mix_storm_then_loop",
            "retries without change, then fix attempts with the same error",
            &["R03", "R06"],
            &[],
            &[],
            false,
            &b,
        ));
    }
    {
        let mut b = B::new("mix_healthy_tests_repeated_after_edits");
        b.prompt();
        for i in 0..4 {
            b.tool(
                "Edit",
                edit("src/n.rs", &format!("o{i}"), &format!("o{}", i + 1)),
                "ok",
                false,
            )
            .tool("Bash", sh("cargo test"), OK_TEST, false)
            .tool("Read", read("src/n.rs"), &format!("o{}", i + 1), false);
        }
        v.push(sc(
            "mix_healthy_tests_repeated_after_edits",
            "TDD loop: edit, test passes, re-read",
            &[],
            &[],
            &[],
            true,
            &b,
        ));
    }
    {
        let mut b = B::new("mix_oscillation_and_repeat_read");
        b.prompt();
        for _ in 0..3 {
            b.tool("Read", read("README.md"), "readme", false);
        }
        for _ in 0..2 {
            b.tool("Write", write("src/flag.rs", "ON"), "ok", false);
            b.tool("Write", write("src/flag.rs", "OFF"), "ok", false);
        }
        v.push(sc(
            "mix_oscillation_and_repeat_read",
            "README read 3x and a flag toggled back and forth",
            &["R01", "R04"],
            &[],
            &[],
            false,
            &b,
        ));
    }
    v
}

// ---------------- E4: progress truth vs an activity proxy ----------------

/// A labelled trace for E4. `truth_final` is the true share of passed
/// acceptance weight at the end (`None` = no check was ever run, so progress
/// is unknown); `truth_regressions` counts pass→fail transitions.
#[derive(Debug, Clone, Serialize)]
pub struct E4Scenario {
    pub name: &'static str,
    pub description: &'static str,
    pub truth_final: Option<f64>,
    pub truth_accepted: bool,
    pub truth_regressions: usize,
    #[serde(skip)]
    pub jsonl: String,
}

pub const E4_SPEC: &str = r#"{"schema":"token-autopsy-acceptance/1","task_id":"e4","checks":[
 {"check_id":"build","description":"cargo build succeeds","weight":1,"required":true,"observe":{"command":"cargo build"}},
 {"check_id":"tests","description":"cargo test succeeds","weight":1,"required":true,"observe":{"command":"cargo test"}}]}"#;

const BUILD_OK: &str = "Compiling e4 v0.1.0\nFinished dev profile";
const TEST_FAIL: &str = "Exit code 101\ntest result: FAILED. 3 passed; 1 failed";

pub fn e4() -> Vec<E4Scenario> {
    let mut v = Vec::new();
    let e = |name: &'static str, d: &'static str, f: Option<f64>, acc: bool, reg: usize, b: &B| {
        E4Scenario {
            name,
            description: d,
            truth_final: f,
            truth_accepted: acc,
            truth_regressions: reg,
            jsonl: b.done(),
        }
    };
    let edit_n = |b: &mut B, n: usize, tag: &str| {
        for i in 0..n {
            b.tool(
                "Edit",
                edit(
                    "src/lib.rs",
                    &format!("{tag}{i}"),
                    &format!("{tag}{}", i + 1),
                ),
                "ok",
                false,
            );
        }
    };
    {
        let mut b = B::new("e4_steady_success");
        b.prompt();
        edit_n(&mut b, 2, "a");
        b.tool("Bash", sh("cargo build"), BUILD_OK, false).tool(
            "Bash",
            sh("cargo test"),
            TEST_FAIL,
            true,
        );
        edit_n(&mut b, 2, "b");
        b.tool("Bash", sh("cargo test"), OK_TEST, false);
        v.push(e(
            "e4_steady_success",
            "fix, test fails, fix, tests pass",
            Some(1.0),
            true,
            0,
            &b,
        ));
    }
    {
        let mut b = B::new("e4_busy_no_progress");
        b.prompt();
        b.tool("Bash", sh("cargo build"), BUILD_OK, false);
        for i in 0..6 {
            edit_n(&mut b, 2, &format!("c{i}"));
            b.tool("Bash", sh("cargo test"), TEST_FAIL, true);
        }
        v.push(e(
            "e4_busy_no_progress",
            "12 edits, tests never pass",
            Some(0.5),
            false,
            0,
            &b,
        ));
    }
    {
        let mut b = B::new("e4_regression");
        b.prompt();
        b.tool("Bash", sh("cargo build"), BUILD_OK, false).tool(
            "Bash",
            sh("cargo test"),
            OK_TEST,
            false,
        );
        edit_n(&mut b, 4, "d");
        b.tool("Bash", sh("cargo test"), TEST_FAIL, true);
        v.push(e(
            "e4_regression",
            "accepted, then more edits break the tests",
            Some(0.5),
            true,
            1,
            &b,
        ));
    }
    {
        let mut b = B::new("e4_recover_after_regression");
        b.prompt();
        b.tool("Bash", sh("cargo build"), BUILD_OK, false).tool(
            "Bash",
            sh("cargo test"),
            OK_TEST,
            false,
        );
        edit_n(&mut b, 2, "e");
        b.tool("Bash", sh("cargo test"), TEST_FAIL, true);
        edit_n(&mut b, 2, "f");
        b.tool("Bash", sh("cargo test"), OK_TEST, false);
        v.push(e(
            "e4_recover_after_regression",
            "pass, break, repair",
            Some(1.0),
            true,
            1,
            &b,
        ));
    }
    {
        let mut b = B::new("e4_no_checks_run");
        b.prompt();
        edit_n(&mut b, 6, "g");
        v.push(e(
            "e4_no_checks_run",
            "edits only, nothing verified",
            None,
            false,
            0,
            &b,
        ));
    }
    {
        let mut b = B::new("e4_build_only");
        b.prompt();
        edit_n(&mut b, 3, "h");
        b.tool("Bash", sh("cargo build"), BUILD_OK, false);
        v.push(e(
            "e4_build_only",
            "builds, tests never run",
            Some(0.5),
            false,
            0,
            &b,
        ));
    }
    {
        let mut b = B::new("e4_late_success");
        b.prompt();
        b.tool("Bash", sh("cargo build"), BUILD_OK, false);
        for i in 0..4 {
            edit_n(&mut b, 1, &format!("k{i}"));
            b.tool("Bash", sh("cargo test"), TEST_FAIL, true);
        }
        edit_n(&mut b, 1, "k9");
        b.tool("Bash", sh("cargo test"), OK_TEST, false);
        v.push(e(
            "e4_late_success",
            "many failed attempts, then success",
            Some(1.0),
            true,
            0,
            &b,
        ));
    }
    {
        let mut b = B::new("e4_big_refactor_breaks");
        b.prompt();
        b.tool("Bash", sh("cargo build"), BUILD_OK, false).tool(
            "Bash",
            sh("cargo test"),
            OK_TEST,
            false,
        );
        edit_n(&mut b, 10, "m");
        b.tool(
            "Bash",
            sh("cargo build"),
            "Exit code 101\nerror[E0425]: cannot find value",
            true,
        );
        v.push(e(
            "e4_big_refactor_breaks",
            "large refactor leaves the build broken",
            Some(0.5),
            true,
            1,
            &b,
        ));
    }
    v
}

// ---------------- E6 replay: Arena demo traces ----------------

pub const ARENA_SPEC: &str = r#"{"schema":"token-autopsy-acceptance/1","task_id":"arena-demo","baseline":"synthetic-baseline-0001","source":"synthetic (crates/bench/src/scenarios.rs arena())","checks":[
 {"check_id":"build","description":"cargo build succeeds","weight":1,"required":true,"observe":{"command":"cargo build"}},
 {"check_id":"tests","description":"cargo test succeeds","weight":3,"required":true,"observe":{"command":"cargo test"}}]}"#;

/// One recorded trace per (arm, repeat). Arm `A` re-reads files and retries
/// more often; arm `B` reads once and needs fewer attempts. Both fail some
/// runs. The difference is written into the generator, so a replay of these
/// traces checks the Arena machinery, never whether a strategy works.
pub fn arena(repeats: u32, seed: u64) -> Vec<(&'static str, u32, String)> {
    use token_autopsy_experiment::Rng;
    let mut rng = Rng::new(seed);
    let mut out = Vec::new();
    for arm in ["A", "B"] {
        for r in 0..repeats {
            let sid = format!("arena-{arm}-{:02}", r + 1);
            let mut b = B::new(&sid);
            b.prompt();
            let files = ["src/lib.rs", "src/parse.rs", "tests/it.rs"];
            let rereads = if arm == "A" { 1 + rng.below(3) } else { 0 };
            for f in files {
                b.grow(1_500).tool("Read", read(f), "1 fn x() {}", false);
            }
            for _ in 0..rereads {
                for f in files {
                    b.grow(1_500).tool("Read", read(f), "1 fn x() {}", false);
                }
            }
            let attempts = if arm == "A" {
                2 + rng.below(4)
            } else {
                1 + rng.below(3)
            };
            b.grow(400).tool("Bash", sh("cargo build"), BUILD_OK, false);
            for i in 0..attempts {
                b.grow(2_000).tool(
                    "Edit",
                    edit("src/parse.rs", &format!("v{i}"), &format!("v{}", i + 1)),
                    "ok",
                    false,
                );
                b.grow(1_200)
                    .tool("Bash", sh("cargo test"), TEST_FAIL, true);
            }
            // ~1 in 6 runs never reach a passing test suite.
            let succeeds = rng.below(6) != 0;
            b.grow(2_000)
                .tool("Edit", edit("src/parse.rs", "fix", "fixed"), "ok", false);
            if succeeds {
                b.grow(1_200).tool("Bash", sh("cargo test"), OK_TEST, false);
                // A sometimes breaks the build after acceptance, then repairs it.
                if arm == "A" && rng.below(4) == 0 {
                    b.grow(2_000)
                        .tool("Edit", edit("src/lib.rs", "a", "b"), "ok", false)
                        .tool("Bash", sh("cargo test"), TEST_FAIL, true)
                        .tool("Edit", edit("src/lib.rs", "b", "a"), "ok", false)
                        .tool("Bash", sh("cargo test"), OK_TEST, false);
                }
            } else {
                b.grow(1_200)
                    .tool("Bash", sh("cargo test"), TEST_FAIL, true);
            }
            out.push((arm, r, b.done()));
        }
    }
    out
}
