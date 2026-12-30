//! End-to-end CLI tests against the real binary and a temporary database.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_token-autopsy"))
}

fn tmpdir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("token-autopsy-cli-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/synthetic")
}

fn run(args: &[&str]) -> Output {
    bin().args(args).output().unwrap()
}

fn stdout_json(o: &Output) -> serde_json::Value {
    assert!(
        o.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    serde_json::from_slice(&o.stdout).unwrap()
}

#[test]
fn bad_arguments_exit_2() {
    assert_eq!(run(&["no-such-command"]).status.code(), Some(2));
    assert_eq!(run(&["scan", "--agent", "nope"]).status.code(), Some(2));
}

#[test]
fn demo_json_is_labeled_and_matches_golden_totals() {
    let v = stdout_json(&run(&["demo", "--json"]));
    assert_eq!(v["data"], "DEMO");
    assert_eq!(v["usage"]["requests"], 9 + 19);
    assert_eq!(v["usage"]["total"]["known"], 3850 + 110 + 15885 + 19 * 2060);
    assert_eq!(v["usage"]["total"]["unknown_count"], 2);
}

#[test]
fn scan_requires_permission_then_is_idempotent() {
    let dir = tmpdir("scan");
    let db = dir.join("t.db");
    let db_s = db.to_str().unwrap();
    let logs = dir.join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    for f in ["normal.jsonl", "edge.jsonl"] {
        std::fs::copy(fixtures().join("claude").join(f), logs.join(f)).unwrap();
    }
    let logs_s = logs.to_str().unwrap();

    let denied = run(&["--db", db_s, "scan", "--agent", "claude", "--path", logs_s]);
    assert_eq!(denied.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&denied.stderr).contains("--allow"));

    let first = stdout_json(&run(&[
        "--db", db_s, "scan", "--agent", "claude", "--path", logs_s, "--allow", "--json",
    ]));
    assert_eq!(first["files"], 2);
    assert_eq!(first["report"]["usage_inserted"], 4);

    // Already authorized: no --allow needed, nothing new is counted.
    let again = stdout_json(&run(&[
        "--db", db_s, "scan", "--agent", "claude", "--path", logs_s, "--json",
    ]));
    assert_eq!(again["report"]["usage_inserted"], 0);

    let usage = stdout_json(&run(&[
        "--db", db_s, "usage", "--agent", "claude", "--json",
    ]));
    assert_eq!(usage["usage"]["total"]["known"], 15885);
    assert_eq!(usage["usage"]["total"]["unknown_count"], 1);

    // CLI sessions and usage agree per session.
    let sessions = stdout_json(&run(&["--db", db_s, "sessions", "--json"]));
    let s = sessions["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["session_id"] == "syn-claude-0001")
        .unwrap();
    let per = stdout_json(&run(&[
        "--db",
        db_s,
        "usage",
        "--session",
        "syn-claude-0001",
        "--json",
    ]));
    assert_eq!(s["usage"], per["usage"]);

    let doctor = stdout_json(&run(&["--db", db_s, "doctor", "--json"]));
    assert_eq!(doctor["sources"], 2);
    assert_eq!(doctor["import_diagnostics"]["corrupt_lines"], 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn flamegraph_demo_is_conserved_in_every_format() {
    let j = stdout_json(&run(&["flamegraph", "--demo", "--format", "json"]));
    assert_eq!(j["data"], "DEMO");
    assert_eq!(j["reconciliation"]["conserved"], true);
    assert_eq!(
        j["reconciliation"]["tree_known"],
        3850 + 110 + 15885 + 19 * 2060
    );
    assert_eq!(j["reconciliation"]["tree_unknown_requests"], 2);
    // codex_edge (110 known) and claude_edge (unknown) have no turn boundary.
    assert_eq!(j["reconciliation"]["unattributed_known"], 110);

    let svg = run(&["flamegraph", "--demo"]);
    assert!(svg.status.success());
    let svg = String::from_utf8(svg.stdout).unwrap();
    assert!(svg.starts_with("<svg") && svg.contains("DEMO"));
    assert!(!svg.to_lowercase().contains("<script"));
    assert!(svg.contains("Conservation check: passed"));

    let text = run(&[
        "flamegraph",
        "--demo",
        "--format",
        "text",
        "--metric",
        "output",
    ]);
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(text.contains("conserved                yes"));
    assert!(text.contains("subagent agent-1"));
}

#[test]
fn flamegraph_session_drilldown_matches_usage() {
    let dir = tmpdir("flame");
    let db = dir.join("t.db");
    let db_s = db.to_str().unwrap();
    let logs = dir.join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::copy(fixtures().join("claude/normal.jsonl"), logs.join("n.jsonl")).unwrap();
    let logs_s = logs.to_str().unwrap();
    stdout_json(&run(&[
        "--db", db_s, "scan", "--agent", "claude", "--path", logs_s, "--allow", "--json",
    ]));
    for (metric, field) in [
        ("total", "total"),
        ("cache-read", "input_cache_read"),
        ("output", "output_total"),
    ] {
        let f = stdout_json(&run(&[
            "--db",
            db_s,
            "flamegraph",
            "--session",
            "syn-claude-0001",
            "--format",
            "json",
            "--metric",
            metric,
        ]));
        let u = stdout_json(&run(&[
            "--db",
            db_s,
            "usage",
            "--session",
            "syn-claude-0001",
            "--json",
        ]));
        assert_eq!(
            f["reconciliation"]["tree_known"], u["usage"][field]["known"],
            "{metric}"
        );
        assert_eq!(f["data"], "local");
    }
    let out = dir.join("f.svg");
    let o = run(&[
        "--db",
        db_s,
        "flamegraph",
        "--session",
        "syn-claude-0001",
        "--out",
        out.to_str().unwrap(),
    ]);
    assert!(o.status.success());
    assert!(std::fs::read_to_string(&out).unwrap().contains("15,885"));
    let missing = run(&["--db", db_s, "flamegraph", "--session", "nope"]);
    assert_eq!(missing.status.code(), Some(1));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn report_is_redacted_offline_and_consistent_with_usage() {
    let dir = tmpdir("report");
    let db = dir.join("t.db");
    let db_s = db.to_str().unwrap();
    let logs = dir.join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    for f in ["normal.jsonl", "edge.jsonl"] {
        std::fs::copy(fixtures().join("claude").join(f), logs.join(f)).unwrap();
    }
    stdout_json(&run(&[
        "--db",
        db_s,
        "scan",
        "--agent",
        "claude",
        "--path",
        logs.to_str().unwrap(),
        "--allow",
        "--json",
    ]));
    let out = dir.join("r.html");
    let o = run(&["--db", db_s, "report", "--out", out.to_str().unwrap()]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let html = std::fs::read_to_string(&out).unwrap();
    // Needles must be specific: generic words like "logs" also occur in the
    // report's own limitation text.
    let real_dir = logs.to_str().unwrap().to_owned();
    for leak in [
        "syn-claude-0001",
        "syn-claude-0002",
        "msg_A",
        "agent-1\"",
        "prompt:u1",
        "normal.jsonl",
        real_dir.as_str(),
        &real_dir.replace('\\', "\\\\"),
    ] {
        assert!(!html.contains(leak), "report leaks {leak}");
    }
    assert!(!html.to_lowercase().contains("<script"));
    assert!(!html.contains("https://"), "no external resources");
    assert!(html.contains("Conservation check: <b>passed</b>"));

    let j = stdout_json(&run(&["--db", db_s, "report", "--format", "json"]));
    let u = stdout_json(&run(&["--db", db_s, "usage", "--json"]));
    assert_eq!(j["usage"], u["usage"], "report and usage command agree");
    assert_eq!(j["redacted"], true);
    // Synthetic model names have no price: N/A, never a guessed number.
    assert_eq!(j["cost"]["priced_requests"], 0);
    assert_eq!(j["cost"]["coverage"], "none");
    assert!(
        !html.contains("$0.000000"),
        "unpriced cost must not render as $0"
    );
    assert_eq!(j["cost"]["unpriced_reasons"]["no_price_for_model"], 4);

    let raw = stdout_json(&run(&[
        "--db",
        db_s,
        "report",
        "--format",
        "json",
        "--no-redact",
    ]));
    assert!(raw.to_string().contains("syn-claude-0001"));
    let empty = run(&["--db", db_s, "report", "--since", "2030-01-01"]);
    assert_eq!(empty.status.code(), Some(1));
    assert_eq!(
        run(&["--db", db_s, "report", "--since", "2026-13-01"])
            .status
            .code(),
        Some(2)
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn usage_cost_with_user_price_table_and_date_filter() {
    let dir = tmpdir("cost");
    let db = dir.join("t.db");
    let db_s = db.to_str().unwrap();
    let logs = dir.join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::copy(fixtures().join("claude/normal.jsonl"), logs.join("n.jsonl")).unwrap();
    stdout_json(&run(&[
        "--db",
        db_s,
        "scan",
        "--agent",
        "claude",
        "--path",
        logs.to_str().unwrap(),
        "--allow",
        "--json",
    ]));
    let prices = dir.join("p.json");
    std::fs::write(
        &prices,
        r#"{"schema":"token-autopsy-prices/1","currency":"USD","unit":"per_million_tokens","source":"test","verified_on":"2026-11-27",
            "models":[{"model":"claude-synthetic","input":"1","output":"2","cache_read":"0.1","cache_write_5m":"1.25","cache_write_1h":"2"},
                      {"model":"claude-synthetic-small","input":"1","output":"2","cache_read":"0.1","cache_write_5m":"1.25","cache_write_1h":"2"}],
            "geo_multipliers":{},"priced_speeds":[]}"#,
    )
    .unwrap();
    let j = stdout_json(&run(&[
        "--db",
        db_s,
        "usage",
        "--json",
        "--prices",
        prices.to_str().unwrap(),
    ]));
    // msg_A: 10×1 + 5000×0.1 + 2000×1.25 + 400×2 = 3810
    // msg_B: 20×1 + 7000×0.1 +  300×1.25 +  90×2 = 1275
    // msg_C (no cache_creation split, write 0): 5×1 + 1000×0.1 + 60×2 = 225   → 5310 µUSD
    assert_eq!(j["cost"]["usd"], "0.005310");
    assert_eq!(j["cost"]["priced_requests"], 3);
    let rows = &j["cost"]["model_breakdown"];
    assert_eq!(rows[0]["requests"], 2);
    assert_eq!(rows[0]["usd"]["total"], "0.005085");
    assert_eq!(rows[1]["usd"]["total"], "0.000225");
    let report = stdout_json(&run(&[
        "--db",
        db_s,
        "report",
        "--format",
        "json",
        "--prices",
        prices.to_str().unwrap(),
    ]));
    assert_eq!(&report["cost"]["model_breakdown"], rows);
    let text = run(&["--db", db_s, "usage", "--prices", prices.to_str().unwrap()]);
    assert!(String::from_utf8_lossy(&text.stdout).contains("2/2 priced"));
    let none = stdout_json(&run(&[
        "--db",
        db_s,
        "usage",
        "--json",
        "--until",
        "2026-11-02",
    ]));
    assert_eq!(none["usage"]["requests"], 0);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn diagnose_demo_finds_labeled_waste_and_marks_are_local() {
    let j = stdout_json(&run(&["diagnose", "--demo", "--json"]));
    assert_eq!(j["data"], "DEMO");
    let mut rules: Vec<String> = j["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["confidence_level"] == "high")
        .map(|f| {
            format!(
                "{}:{}",
                f["session_id"].as_str().unwrap(),
                f["rule_id"].as_str().unwrap()
            )
        })
        .collect();
    rules.sort();
    assert_eq!(
        rules,
        vec![
            "mix_oscillation_and_repeat_read:R01",
            "mix_oscillation_and_repeat_read:R04",
            "mix_storm_then_loop:R03",
            "mix_storm_then_loop:R06",
            "r02_pos_test_3x:R02",
        ]
    );
    // Every finding has evidence and an explicit confidence basis.
    for f in j["findings"].as_array().unwrap() {
        assert!(!f["evidence"].as_array().unwrap().is_empty());
        assert!(!f["confidence_basis"].as_str().unwrap().is_empty());
        assert_eq!(f["impact"]["estimated"], true);
    }
    // Labels are stored in the local database only.
    let dir = tmpdir("mark");
    let db = dir.join("t.db");
    let db_s = db.to_str().unwrap();
    let logs = dir.join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::copy(fixtures().join("claude/waste.jsonl"), logs.join("w.jsonl")).unwrap();
    stdout_json(&run(&[
        "--db",
        db_s,
        "scan",
        "--agent",
        "claude",
        "--path",
        logs.to_str().unwrap(),
        "--allow",
        "--json",
    ]));
    let d = stdout_json(&run(&["--db", db_s, "diagnose", "--json", "--rule", "R02"]));
    let id = d["findings"][0]["finding_id"].as_str().unwrap().to_owned();
    let m = run(&[
        "--db",
        db_s,
        "diagnose",
        "--json",
        "--mark",
        &format!("{id}=reject"),
    ]);
    assert!(m.status.success());
    let d = stdout_json(&run(&["--db", db_s, "diagnose", "--json", "--rule", "R02"]));
    assert_eq!(d["findings"][0]["feedback"], "reject");
    assert_eq!(
        run(&["--db", db_s, "diagnose", "--mark", "nope=accept"])
            .status
            .code(),
        Some(1)
    );
    assert_eq!(
        run(&["--db", db_s, "diagnose", "--mark", &format!("{id}=maybe")])
            .status
            .code(),
        Some(1)
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn labelling_workflow_explain_sample_report_and_agreement() {
    let dir = tmpdir("labelling");
    let logs = dir.join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::copy(fixtures().join("claude/waste.jsonl"), logs.join("w.jsonl")).unwrap();
    let logs_s = logs.to_str().unwrap().to_owned();
    let (a, b) = (dir.join("a.db"), dir.join("b.db"));
    let (a_s, b_s) = (
        a.to_str().unwrap().to_owned(),
        b.to_str().unwrap().to_owned(),
    );
    for db in [&a_s, &b_s] {
        stdout_json(&run(&[
            "--db", db, "scan", "--agent", "claude", "--path", &logs_s, "--allow", "--json",
        ]));
    }

    // Same seed → same sample, in both databases (IDs do not depend on the salt).
    let s1 = stdout_json(&run(&[
        "--db",
        &a_s,
        "diagnose",
        "--json",
        "--min-confidence",
        "low",
        "--sample",
        "3",
        "--seed",
        "7",
        "--blind",
    ]));
    let s2 = stdout_json(&run(&[
        "--db",
        &b_s,
        "diagnose",
        "--json",
        "--min-confidence",
        "low",
        "--sample",
        "3",
        "--seed",
        "7",
        "--blind",
    ]));
    let ids = |v: &serde_json::Value| -> Vec<String> {
        v["findings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["finding_id"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(ids(&s1), ids(&s2));
    assert_eq!(ids(&s1).len(), 3);
    assert!(
        s1["findings"][0].get("confidence_level").is_none(),
        "blind hides confidence"
    );
    // Stratified: three different (rule, confidence) strata.
    let all = stdout_json(&run(&[
        "--db",
        &a_s,
        "diagnose",
        "--json",
        "--min-confidence",
        "low",
    ]));
    let rule_of = |id: &str| -> String {
        all["findings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["finding_id"] == id)
            .unwrap()["rule_id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let mut rules: Vec<String> = ids(&s1).iter().map(|i| rule_of(i)).collect();
    rules.dedup();
    assert_eq!(rules.len(), 3);

    // --explain shows original lines (read live) including events in between.
    let id = ids(&s1)[0].clone();
    let e = stdout_json(&run(&[
        "--db",
        &a_s,
        "diagnose",
        "--json",
        "--explain",
        &id,
        "--blind",
    ]));
    let roles: Vec<&str> = e["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["role"].as_str().unwrap())
        .collect();
    assert!(roles.contains(&"first") && roles.contains(&"counted"));
    assert!(
        e["events"][0]["shown"]
            .as_str()
            .unwrap()
            .starts_with("call ")
    );
    assert!(e["finding"].get("confidence_basis").is_none());
    // The shown content is never written to the database.
    let raw = std::fs::read(&a).unwrap();
    assert!(!String::from_utf8_lossy(&raw).contains("Cannot find module"));

    // Labels → precision; second annotator → agreement.
    for (i, id) in ids(&s1).iter().enumerate() {
        run(&["--db", &a_s, "diagnose", "--mark", &format!("{id}=accept")]);
        let other = if i == 0 { "reject" } else { "accept" };
        run(&["--db", &b_s, "diagnose", "--mark", &format!("{id}={other}")]);
    }
    let r = stdout_json(&run(&[
        "--db",
        &a_s,
        "diagnose",
        "--json",
        "--labels-report",
        "--compare-db",
        &b_s,
    ]));
    let judged: u64 = r["cells"]
        .as_object()
        .unwrap()
        .values()
        .map(|c| c["accept"].as_u64().unwrap() + c["reject"].as_u64().unwrap())
        .sum();
    assert_eq!(judged, 3);
    assert_eq!(r["agreement"]["paired_findings"], 3);
    let agree = r["agreement"]["raw_agreement"].as_f64().unwrap();
    assert!((agree - 2.0 / 3.0).abs() < 1e-9);
    // A sample of unlabeled findings no longer returns the labelled ones.
    let s3 = stdout_json(&run(&[
        "--db",
        &a_s,
        "diagnose",
        "--json",
        "--min-confidence",
        "low",
        "--sample",
        "3",
        "--seed",
        "7",
    ]));
    assert!(ids(&s3).iter().all(|i| !ids(&s1).contains(i)));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn graph_command_formats_and_cycles() {
    let j = stdout_json(&run(&[
        "graph",
        "--demo",
        "--session",
        "mix_oscillation_and_repeat_read",
        "--format",
        "json",
    ]));
    assert_eq!(j["data"], "DEMO");
    assert_eq!(
        j["summary"]["cycles"].as_array().unwrap().len(),
        1,
        "the ON/OFF toggle is a state cycle"
    );
    assert!(
        j["edges"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| !e["evidence"].as_array().unwrap().is_empty())
    );
    let dot = run(&[
        "graph",
        "--demo",
        "--session",
        "mix_storm_then_loop",
        "--format",
        "dot",
    ]);
    assert!(dot.status.success());
    let dot = String::from_utf8(dot.stdout).unwrap();
    assert!(dot.starts_with("digraph behavior {") && dot.contains("error\\n"));
    assert!(
        !dot.contains("npm test") && !dot.contains("pkg.json"),
        "no raw content in DOT"
    );
    let summary = run(&["graph", "--demo"]);
    let text = String::from_utf8(summary.stdout).unwrap();
    assert!(text.contains("mix_oscillation_and_repeat_read") && text.contains("cycles"));
    assert_eq!(
        run(&["graph", "--demo", "--format", "dot"]).status.code(),
        Some(1),
        "dot needs --session"
    );
}

#[test]
fn progress_spec_runner_manual_and_observed() {
    let dir = tmpdir("progress");
    let db = dir.join("p.db");
    let db_s = db.to_str().unwrap().to_owned();
    let logs = dir.join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::copy(fixtures().join("claude/waste.jsonl"), logs.join("w.jsonl")).unwrap();
    stdout_json(&run(&[
        "--db",
        &db_s,
        "scan",
        "--agent",
        "claude",
        "--path",
        logs.to_str().unwrap(),
        "--allow",
        "--json",
    ]));

    let exe = env!("CARGO_BIN_EXE_token-autopsy");
    let idle_db = dir.join("idle.db");
    let spec = serde_json::json!({
        "schema": "token-autopsy-acceptance/1",
        "task_id": "demo-task",
        "checks": [
            {"check_id": "npm", "description": "npm test passes", "weight": 2, "required": true, "observe": {"command": "npm  test"}},
            {"check_id": "cli", "description": "binary starts", "weight": 1, "runner": {"argv": [exe, "--version"]}},
            {"check_id": "bad", "description": "unknown command fails", "weight": 1, "runner": {"argv": [exe, "no-such-command"]}},
            {"check_id": "slow", "description": "times out", "weight": 1,
             "runner": {"argv": [exe, "--db", idle_db.to_str().unwrap(), "dashboard", "--port", "0"], "timeout_s": 1}},
            {"check_id": "review", "description": "a human approved it", "weight": 1}
        ]
    });
    let file = dir.join("spec.json");
    std::fs::write(&file, spec.to_string()).unwrap();
    let add = run(&[
        "--db",
        &db_s,
        "progress",
        "add-spec",
        file.to_str().unwrap(),
    ]);
    assert!(add.status.success());
    let out = String::from_utf8_lossy(&add.stdout).to_string();
    let id = out
        .split_whitespace()
        .find(|w| w.starts_with("demo-task@"))
        .unwrap()
        .to_owned();
    // Same content again: no new version.
    let again = String::from_utf8_lossy(
        &run(&[
            "--db",
            &db_s,
            "progress",
            "add-spec",
            file.to_str().unwrap(),
        ])
        .stdout,
    )
    .to_string();
    assert!(again.contains("already stored"));

    // Without --yes nothing runs.
    let dry = run(&[
        "--db",
        &db_s,
        "progress",
        "run",
        &id,
        "--repo",
        dir.to_str().unwrap(),
    ]);
    assert_eq!(dry.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&dry.stderr).contains("--yes"));
    let r = stdout_json(&run(&["--db", &db_s, "progress", "show", &id, "--json"]));
    assert_eq!(r["runner"]["points"].as_array().unwrap().len(), 0);

    let ran = stdout_json(&run(&[
        "--db",
        &db_s,
        "progress",
        "run",
        &id,
        "--repo",
        dir.to_str().unwrap(),
        "--yes",
        "--json",
    ]));
    let by: std::collections::HashMap<String, serde_json::Value> = ran["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| {
            (
                x["check_id"].as_str().unwrap().to_owned(),
                x["passed"].clone(),
            )
        })
        .collect();
    assert_eq!(by["cli"], true);
    assert_eq!(by["bad"], false);
    assert_eq!(
        by["slow"],
        serde_json::Value::Null,
        "timeout → unknown, never a guess"
    );

    assert!(
        run(&["--db", &db_s, "progress", "mark", &id, "review", "pass"])
            .status
            .success()
    );
    assert_eq!(
        run(&["--db", &db_s, "progress", "mark", &id, "nope", "pass"])
            .status
            .code(),
        Some(1)
    );

    let r = stdout_json(&run(&[
        "--db",
        &db_s,
        "progress",
        "show",
        &id,
        "--session",
        "mix_storm_then_loop",
        "--json",
    ]));
    // Observed: the agent ran `npm test` 6 times, always failing.
    let obs = &r["observed"]["series"];
    assert_eq!(obs["points"].as_array().unwrap().len(), 6);
    assert_eq!(obs["final_lower"], 0.0);
    assert!((obs["final_upper"].as_f64().unwrap() - 4.0 / 6.0).abs() < 1e-9);
    assert!(obs["accepted_at"].is_null());
    assert!(
        r["observed"]["tokens"]["tokens_to_acceptance"].is_null(),
        "not accepted: no tokens-to-acceptance"
    );
    // Never passed, never accepted: times are unknown (null), not 0.
    let tv = &r["observed"]["time"];
    assert!(tv["time_to_first_pass_ms"].is_null() && tv["time_to_acceptance_ms"].is_null());
    assert_eq!(tv["unrecovered_regressions"], 0);
    // Runner: cli pass (1) + bad fail + slow unknown; npm/review never run by the runner.
    let run_s = &r["runner"];
    assert!((run_s["final_lower"].as_f64().unwrap() - 1.0 / 6.0).abs() < 1e-9);
    assert!((run_s["final_upper"].as_f64().unwrap() - 5.0 / 6.0).abs() < 1e-9);
    // Manual results are a separate stream.
    assert_eq!(r["manual"]["points"].as_array().unwrap().len(), 1);
    assert_eq!(
        run(&["--db", &db_s, "progress", "show", "nope@000"])
            .status
            .code(),
        Some(1)
    );
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn prompt_audit_is_read_only_and_finds_issues() {
    let dir = tmpdir("prompt");
    let f = dir.join("AGENTS.md");
    let body = "# Rules\n- Always run the full test suite before you commit.\n- Prefer small, focused pull requests over big ones.\n- Always run the full test suite before you commit.\n- Always push directly to the main branch once reviewed.\n- Never push directly to the main branch once reviewed.\n";
    std::fs::write(&f, body).unwrap();
    let j = stdout_json(&run(&["prompt", "audit", f.to_str().unwrap(), "--json"]));
    let kinds: Vec<&str> = j["audit"]["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["kind"].as_str().unwrap())
        .collect();
    assert!(
        kinds.contains(&"exact_duplicate") && kinds.contains(&"conflict_candidate"),
        "{kinds:?}"
    );
    assert_eq!(j["audit"]["removable_lines"], serde_json::json!([4]));
    let preview =
        String::from_utf8(run(&["prompt", "audit", f.to_str().unwrap(), "--preview"]).stdout)
            .unwrap();
    assert_eq!(preview.lines().count(), 5);
    assert_eq!(
        std::fs::read_to_string(&f).unwrap(),
        body,
        "the file is never modified"
    );
    assert_eq!(
        run(&["prompt", "audit", dir.join("missing.md").to_str().unwrap()])
            .status
            .code(),
        Some(1)
    );
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn missing_folder_fails_with_1() {
    let dir = tmpdir("missing");
    let db = dir.join("t.db");
    let o = run(&[
        "--db",
        db.to_str().unwrap(),
        "scan",
        "--agent",
        "codex",
        "--path",
        dir.join("nope").to_str().unwrap(),
    ]);
    assert_eq!(o.status.code(), Some(1));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn benchmark_plan_run_compare() {
    let dir = tmpdir("bench");
    let db = dir.join("t.db");
    let db_s = db.to_str().unwrap();
    let m = fixtures().join("arena/manifest.json");
    let m_s = m.to_str().unwrap();
    // Plan needs no database and changes nothing.
    let plan = stdout_json(&run(&["benchmark", "plan", m_s, "--json"]));
    assert_eq!(plan["schedule"].as_array().unwrap().len(), 24);
    assert_eq!(plan["runners"]["live"], "not available in this version");
    // Only the replay runner exists.
    assert_eq!(
        run(&["--db", db_s, "benchmark", "run", m_s, "--runner", "live"])
            .status
            .code(),
        Some(2)
    );
    let r = stdout_json(&run(&["--db", db_s, "benchmark", "run", m_s, "--json"]));
    let batch = r["batch_id"].as_str().unwrap().to_owned();
    assert_eq!(r["runs"].as_array().unwrap().len(), 24);
    assert_eq!(r["comparison"]["verdict"], "observed_trend");
    let runs = stdout_json(&run(&["--db", db_s, "benchmark", "runs", "--json"]));
    assert_eq!(runs[0]["batch_id"], batch.as_str());
    let c = stdout_json(&run(&[
        "--db",
        db_s,
        "benchmark",
        "compare",
        &format!("{batch}:A"),
        &format!("{batch}:B"),
        "--json",
    ]));
    assert_eq!(
        c["median_tokens_delta"],
        r["comparison"]["median_tokens_delta"]
    );
    // The bundled demo gives the same numbers as the fixture.
    let d = stdout_json(&run(&["benchmark", "demo", "--json"]));
    assert_eq!(d["data"], "DEMO");
    assert_eq!(
        d["comparison"]["median_tokens_delta"],
        r["comparison"]["median_tokens_delta"]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn optimize_plan_apply_rollback_and_experiment() {
    let dir = tmpdir("opt");
    let file = dir.join("AGENTS.md");
    let original = "# Rules\n- Keep commits small and focused.\n- Never commit secrets or credentials.\n- Keep commits small and focused.\n- Never commit secrets or credentials.\n";
    std::fs::write(&file, original).unwrap();
    let f = file.to_str().unwrap();
    // Plan on demo findings: rule templates plus duplicate removal; nothing changes.
    let plan = stdout_json(&run(&["optimize", "plan", "--file", f, "--demo", "--json"]));
    assert_eq!(plan["data"], "DEMO");
    let cands = plan["candidates"].as_array().unwrap();
    let ids: Vec<&str> = cands
        .iter()
        .map(|c| c["patch_id"].as_str().unwrap())
        .collect();
    assert!(
        ids.iter()
            .any(|i| i.starts_with("remove_exact_duplicates-")),
        "{ids:?}"
    );
    assert!(
        ids.iter().any(|i| i.starts_with("read_once-")),
        "demo has R01 findings: {ids:?}"
    );
    assert!(
        plan["combinations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["pareto"] == true)
    );
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        original,
        "plan is read-only"
    );
    let dedup = ids
        .iter()
        .find(|i| i.starts_with("remove_exact_duplicates-"))
        .unwrap()
        .to_string();
    let read_once = ids
        .iter()
        .find(|i| i.starts_with("read_once-"))
        .unwrap()
        .to_string();

    // Apply two patches to a copy.
    let copy = dir.join("AGENTS.proposed.md");
    let o = run(&[
        "optimize",
        "apply",
        "--file",
        f,
        "--demo",
        "--patch",
        &dedup,
        "--patch",
        &read_once,
        "--out",
        copy.to_str().unwrap(),
    ]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let new = std::fs::read_to_string(&copy).unwrap();
    assert_eq!(new.matches("Keep commits small").count(), 1);
    assert_eq!(
        new.matches("Never commit secrets").count(),
        2,
        "protected duplicate kept"
    );
    assert!(new.contains("Efficiency (proposed by Token Autopsy)"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), original);

    // In place, then rollback; rollback refuses after a foreign edit.
    let o = run(&[
        "optimize",
        "apply",
        "--file",
        f,
        "--demo",
        "--patch",
        &dedup,
        "--in-place",
    ]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_ne!(std::fs::read_to_string(&file).unwrap(), original);
    let o = run(&["optimize", "rollback", "--file", f]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), original);
    let o = run(&[
        "optimize",
        "apply",
        "--file",
        f,
        "--demo",
        "--patch",
        &dedup,
        "--in-place",
    ]);
    assert!(o.status.success());
    std::fs::write(&file, "# edited by the user\n").unwrap();
    let o = run(&["optimize", "rollback", "--file", f]);
    assert!(!o.status.success(), "must not overwrite the user's edit");
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "# edited by the user\n"
    );

    // A stale patch ID is refused.
    let o = run(&[
        "optimize",
        "apply",
        "--file",
        f,
        "--demo",
        "--patch",
        &dedup,
        "--out",
        dir.join("x.md").to_str().unwrap(),
    ]);
    assert!(!o.status.success());

    // Experiment folder for a patch, validated as a manifest.
    std::fs::write(&file, original).unwrap();
    let out = dir.join("exp");
    let o = run(&[
        "optimize",
        "experiment",
        "--file",
        f,
        "--demo",
        "--patch",
        &dedup,
        "--spec",
        fixtures().join("demo-spec.json").to_str().unwrap(),
        "--baseline",
        "abc123",
        "--out-dir",
        out.to_str().unwrap(),
    ]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let plan = stdout_json(&run(&[
        "benchmark",
        "plan",
        out.join("manifest.json").to_str().unwrap(),
        "--json",
    ]));
    assert_eq!(plan["schedule"].as_array().unwrap().len(), 20);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn benchmark_pareto_marks_the_better_arm() {
    let dir = tmpdir("pareto");
    let db = dir.join("t.db");
    let db_s = db.to_str().unwrap();
    let m = fixtures().join("arena/manifest.json");
    assert!(
        run(&[
            "--db",
            db_s,
            "benchmark",
            "run",
            m.to_str().unwrap(),
            "--json"
        ])
        .status
        .success()
    );
    let pts = stdout_json(&run(&["--db", db_s, "benchmark", "pareto", "--json"]));
    let star: Vec<&str> = pts
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["pareto"] == true)
        .map(|p| p["arm_id"].as_str().unwrap())
        .collect();
    assert_eq!(
        star,
        ["B"],
        "B has higher success and fewer tokens in the synthetic traces"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn watch_needs_scan_then_imports_new_lines() {
    let dir = tmpdir("watch");
    let db = dir.join("t.db");
    let db_s = db.to_str().unwrap();
    let logs = dir.join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    let logs_s = logs.to_str().unwrap();

    // Nothing allowed yet: watch refuses and reads nothing.
    let o = run(&["--db", db_s, "watch", "--polls", "1"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("scan"));

    std::fs::copy(fixtures().join("claude/normal.jsonl"), logs.join("a.jsonl")).unwrap();
    stdout_json(&run(&[
        "--db", db_s, "scan", "--agent", "claude", "--path", logs_s, "--allow", "--json",
    ]));
    // Already imported: a poll reports nothing.
    let quiet = run(&[
        "--db",
        db_s,
        "watch",
        "--json",
        "--polls",
        "1",
        "--interval",
        "0.2",
    ]);
    assert!(quiet.status.success());
    assert!(
        quiet.stdout.is_empty(),
        "{}",
        String::from_utf8_lossy(&quiet.stdout)
    );

    // A new session log appears: one change line, then the totals include it.
    std::fs::copy(fixtures().join("claude/edge.jsonl"), logs.join("b.jsonl")).unwrap();
    let o = run(&[
        "--db",
        db_s,
        "watch",
        "--json",
        "--polls",
        "1",
        "--interval",
        "0.2",
    ]);
    let line: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert!(line["new_requests"].as_u64().unwrap() > 0);
    assert!(!line["sessions"].as_array().unwrap().is_empty());
    let usage = stdout_json(&run(&[
        "--db", db_s, "usage", "--agent", "claude", "--json",
    ]));
    assert_eq!(usage["usage"]["total"]["known"], 15885);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn wrapped_card_formats_and_csv_report() {
    let dir = tmpdir("wrapped");
    let j = stdout_json(&run(&[
        "wrapped", "--demo", "--period", "all", "--format", "json",
    ]));
    assert_eq!(j["data"], "DEMO");
    let demo = stdout_json(&run(&["demo", "--json"]));
    assert_eq!(
        j["usage"]["total"], demo["usage"]["total"],
        "same totals as demo"
    );
    let diag = stdout_json(&run(&[
        "diagnose",
        "--demo",
        "--json",
        "--min-confidence",
        "low",
    ]));
    assert_eq!(j["findings"], diag["findings"].as_array().unwrap().len());

    let png = dir.join("w.png");
    let o = run(&[
        "wrapped",
        "--demo",
        "--format",
        "png",
        "--out",
        png.to_str().unwrap(),
    ]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let b = std::fs::read(&png).unwrap();
    assert_eq!(&b[..8], b"\x89PNG\r\n\x1a\n");
    assert!(b.len() < 200_000, "compressed card, got {} bytes", b.len());
    // PNG to stdout is refused.
    assert_eq!(
        run(&["wrapped", "--demo", "--format", "png"]).status.code(),
        Some(1)
    );
    assert_eq!(run(&["wrapped", "--period", "year"]).status.code(), Some(2));

    let text = run(&["wrapped", "--demo"]);
    assert!(String::from_utf8_lossy(&text.stdout).contains("[DEMO data]"));

    let csv = run(&["report", "--demo", "--format", "csv"]);
    let csv = String::from_utf8(csv.stdout).unwrap();
    assert!(csv.contains("\r\n") && csv.lines().nth(1).unwrap().starts_with("session,provider"));
    let sum: u64 = csv
        .lines()
        .skip(2)
        .map(|l| l.split(',').nth(3).unwrap().parse::<u64>().unwrap())
        .sum();
    assert_eq!(sum, demo["usage"]["total"]["known"].as_u64().unwrap());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn data_purge_previews_then_deletes_and_rebuild_restores() {
    let dir = tmpdir("data");
    let db = dir.join("t.db");
    let db_s = db.to_str().unwrap();
    let logs = dir.join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::copy(fixtures().join("claude/normal.jsonl"), logs.join("a.jsonl")).unwrap();
    stdout_json(&run(&[
        "--db",
        db_s,
        "scan",
        "--agent",
        "claude",
        "--path",
        logs.to_str().unwrap(),
        "--allow",
        "--json",
    ]));
    let known = |db: &str| {
        stdout_json(&run(&["--db", db, "usage", "--json"]))["usage"]["total"]["known"].clone()
    };
    let before = known(db_s);

    let preview = stdout_json(&run(&[
        "--db", db_s, "data", "purge", "--agent", "claude", "--json",
    ]));
    assert!(preview["plan"]["counts"]["usage"].as_u64().unwrap() > 0);
    assert_eq!(preview["deleted"], serde_json::Value::Null);
    assert_eq!(known(db_s), before, "preview deletes nothing");
    assert_eq!(
        run(&["--db", db_s, "data", "purge", "--json"])
            .status
            .code(),
        Some(1),
        "a scope is required"
    );

    let done = stdout_json(&run(&[
        "--db", db_s, "data", "purge", "--agent", "claude", "--yes", "--json",
    ]));
    assert_eq!(done["deleted"]["usage"], preview["plan"]["counts"]["usage"]);
    assert_eq!(known(db_s), 0);
    assert!(logs.join("a.jsonl").is_file());

    // The cursor was forgotten, so a rebuild (or scan) brings it all back.
    let r = stdout_json(&run(&["--db", db_s, "data", "rebuild", "--json"]));
    assert_eq!(r["rebuilt"], false);
    let r = stdout_json(&run(&["--db", db_s, "data", "rebuild", "--yes", "--json"]));
    assert_eq!(r["rebuilt"], true);
    assert_eq!(known(db_s), before);

    let ret = stdout_json(&run(&[
        "--db",
        db_s,
        "data",
        "retention",
        "--days",
        "36500",
        "--json",
    ]));
    assert_eq!(ret["retention_days"], 36500);
    assert_eq!(known(db_s), before, "fixture rows are within 100 years");
    let ret = stdout_json(&run(&[
        "--db",
        db_s,
        "data",
        "retention",
        "--off",
        "--json",
    ]));
    assert_eq!(ret["retention_days"], serde_json::Value::Null);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn scan_air_jsonl_from_any_producer() {
    let dir = tmpdir("air");
    let db = dir.join("t.db");
    let db_s = db.to_str().unwrap();
    let logs = dir.join("air");
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::copy(fixtures().join("air/normal.jsonl"), logs.join("x.jsonl")).unwrap();
    // No default folder for AIR.
    assert_eq!(
        run(&["--db", db_s, "scan", "--agent", "air"]).status.code(),
        Some(1)
    );
    let r = stdout_json(&run(&[
        "--db",
        db_s,
        "scan",
        "--agent",
        "air",
        "--path",
        logs.to_str().unwrap(),
        "--allow",
        "--json",
    ]));
    assert_eq!(r["report"]["usage_inserted"], 3);
    let u = stdout_json(&run(&["--db", db_s, "usage", "--agent", "air", "--json"]));
    assert_eq!(u["usage"]["total"]["known"], 1085);
    assert_eq!(u["usage"]["total"]["unknown_count"], 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn usage_by_category_conserves_the_total() {
    let dir = tmpdir("category");
    let db = dir.join("t.db");
    let db_s = db.to_str().unwrap();
    let logs = dir.join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::copy(fixtures().join("claude/waste.jsonl"), logs.join("w.jsonl")).unwrap();
    stdout_json(&run(&[
        "--db",
        db_s,
        "scan",
        "--agent",
        "claude",
        "--path",
        logs.to_str().unwrap(),
        "--allow",
        "--json",
    ]));
    let v = stdout_json(&run(&["--db", db_s, "usage", "--by-category", "--json"]));
    let cats = v["categories"]["categories"].as_object().unwrap();
    assert_eq!(cats.len(), 7);
    let req: u64 = cats.values().map(|c| c["requests"].as_u64().unwrap()).sum();
    let known: u64 = cats
        .values()
        .map(|c| c["tokens"]["known"].as_u64().unwrap())
        .sum();
    assert_eq!(req, v["usage"]["requests"].as_u64().unwrap());
    assert_eq!(known, v["usage"]["total"]["known"].as_u64().unwrap());
    // The waste scenarios contain failing tests followed by edits and repeated reads.
    assert!(cats["recovery"]["requests"].as_u64().unwrap() > 0, "{v}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn tasks_link_sessions_and_group_the_flame_graph() {
    let dir = tmpdir("tasks");
    let db = dir.join("t.db");
    let db_s = db.to_str().unwrap();
    let logs = dir.join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::copy(fixtures().join("claude/normal.jsonl"), logs.join("a.jsonl")).unwrap();
    stdout_json(&run(&[
        "--db",
        db_s,
        "scan",
        "--agent",
        "claude",
        "--path",
        logs.to_str().unwrap(),
        "--allow",
        "--json",
    ]));
    // Unknown sessions are refused.
    assert_eq!(
        run(&[
            "--db",
            db_s,
            "task",
            "link",
            "fix-login",
            "--session",
            "nope"
        ])
        .status
        .code(),
        Some(1)
    );
    assert!(
        run(&[
            "--db",
            db_s,
            "task",
            "link",
            "fix-login",
            "--session",
            "syn-claude-0001"
        ])
        .status
        .success()
    );
    let l = stdout_json(&run(&["--db", db_s, "task", "list", "--json"]));
    assert_eq!(l["links"][0]["task_id"], "fix-login");
    assert!(
        run(&[
            "--db",
            db_s,
            "task",
            "unlink",
            "fix-login",
            "--session",
            "syn-claude-0001"
        ])
        .status
        .success()
    );
    let l = stdout_json(&run(&["--db", db_s, "task", "list", "--json"]));
    assert!(l["links"].as_array().unwrap().is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn recall_pass_samples_sessions_without_findings_and_reports_a_miss_rate() {
    let dir = tmpdir("recall");
    let db = dir.join("t.db");
    let db_s = db.to_str().unwrap();
    let logs = dir.join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    for f in ["normal.jsonl", "waste.jsonl"] {
        std::fs::copy(fixtures().join("claude").join(f), logs.join(f)).unwrap();
    }
    stdout_json(&run(&[
        "--db",
        db_s,
        "scan",
        "--agent",
        "claude",
        "--path",
        logs.to_str().unwrap(),
        "--allow",
        "--json",
    ]));
    let a = stdout_json(&run(&[
        "--db",
        db_s,
        "diagnose",
        "--recall-sample",
        "5",
        "--seed",
        "7",
        "--json",
    ]));
    let b = stdout_json(&run(&[
        "--db",
        db_s,
        "diagnose",
        "--recall-sample",
        "5",
        "--seed",
        "7",
        "--json",
    ]));
    assert_eq!(a, b, "same seed, same sample");
    let ids: Vec<String> = a["sessions_without_findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["session_id"].as_str().unwrap().to_owned())
        .collect();
    // The waste scenarios have findings, so they are never sampled.
    assert!(
        ids.iter()
            .all(|s| !s.starts_with("mix_") && !s.starts_with("r02_")),
        "{ids:?}"
    );
    // Sessions with fewer than 5 tool calls cannot show repeat waste, so
    // they are left out and counted.
    assert!(!ids.contains(&"syn-claude-0001".to_owned()), "{ids:?}");
    assert_eq!(a["min_tool_calls"], 5);
    assert!(a["excluded_too_few_tool_calls"].as_u64().unwrap() >= 1);
    assert!(
        run(&["--db", db_s, "diagnose", "--review", "syn-claude-0001=R01"])
            .status
            .success()
    );
    assert_eq!(
        run(&["--db", db_s, "diagnose", "--review", "syn-claude-0001=R99"])
            .status
            .code(),
        Some(1)
    );
    let r = stdout_json(&run(&[
        "--db",
        db_s,
        "diagnose",
        "--labels-report",
        "--json",
    ]));
    assert_eq!(r["recall_pass"]["reviewed_sessions"], 1);
    assert_eq!(r["recall_pass"]["sessions_with_missed_waste"], 1);
    assert_eq!(r["recall_pass"]["missed_by_rule"]["R01"], 1);
    // Reviewed sessions leave the sample.
    let c = stdout_json(&run(&[
        "--db",
        db_s,
        "diagnose",
        "--recall-sample",
        "5",
        "--json",
    ]));
    assert!(
        c["sessions_without_findings"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["session_id"] != "syn-claude-0001")
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn scan_and_watch_named_adapters_gemini_opencode_aider() {
    let dir = tmpdir("named-adapters");
    let db = dir.join("t.db");
    let db_s = db.to_str().unwrap();

    // OpenCode: scan + exact usage total (1420 + 1280 = 2700)
    let oc_dir = dir.join("opencode");
    std::fs::create_dir_all(&oc_dir).unwrap();
    std::fs::copy(
        fixtures().join("opencode/normal.jsonl"),
        oc_dir.join("normal.jsonl"),
    )
    .unwrap();
    let rep = stdout_json(&run(&[
        "--db",
        db_s,
        "scan",
        "--agent",
        "opencode",
        "--path",
        oc_dir.to_str().unwrap(),
        "--allow",
        "--json",
    ]));
    assert_eq!(rep["report"]["usage_inserted"], 2);

    // Aider: scan + exact usage total (900 + 800 = 1700)
    let ai_dir = dir.join("aider");
    std::fs::create_dir_all(&ai_dir).unwrap();
    std::fs::copy(
        fixtures().join("aider/normal.jsonl"),
        ai_dir.join("normal.jsonl"),
    )
    .unwrap();
    let rep = stdout_json(&run(&[
        "--db",
        db_s,
        "scan",
        "--agent",
        "aider",
        "--path",
        ai_dir.to_str().unwrap(),
        "--allow",
        "--json",
    ]));
    assert_eq!(rep["report"]["usage_inserted"], 2);

    // Gemini: scan an empty folder first to authorize it, then copy a file and
    // verify `watch --agent gemini --guard --max-tokens --fail-on-alert` routes
    // through GeminiCliAdapter (not AirAdapter) and exits non-zero on alert.
    let g_dir = dir.join("gemini");
    std::fs::create_dir_all(&g_dir).unwrap();
    let init = stdout_json(&run(&[
        "--db",
        db_s,
        "scan",
        "--agent",
        "gemini",
        "--path",
        g_dir.to_str().unwrap(),
        "--allow",
        "--json",
    ]));
    assert_eq!(init["files"], 0);

    std::fs::copy(
        fixtures().join("gemini/normal.jsonl"),
        g_dir.join("normal.jsonl"),
    )
    .unwrap();
    let w = run(&[
        "--db",
        db_s,
        "watch",
        "--agent",
        "gemini",
        "--guard",
        "--max-tokens",
        "1000",
        "--fail-on-alert",
        "--json",
        "--polls",
        "1",
        "--interval",
        "0.2",
    ]);
    assert_eq!(
        w.status.code(),
        Some(1),
        "expected --fail-on-alert exit 1, stdout={}, stderr={}",
        String::from_utf8_lossy(&w.stdout),
        String::from_utf8_lossy(&w.stderr)
    );
    let line: serde_json::Value = serde_json::from_slice(&w.stdout).unwrap();
    assert_eq!(line["new_requests"], 2);
    assert!(
        line["alerts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["rule_id"] == "BUDGET_TOKENS"),
        "expected BUDGET_TOKENS alert: {line}"
    );
    let g_usage = stdout_json(&run(&[
        "--db",
        db_s,
        "usage",
        "--session",
        "syn-gemini-0001",
        "--json",
    ]));
    assert_eq!(g_usage["usage"]["input_uncached"]["known"], 1400);
    assert_eq!(g_usage["usage"]["input_cache_read"]["known"], 800);
    assert_eq!(g_usage["usage"]["output_total"]["known"], 250);
    assert_eq!(g_usage["usage"]["reasoning_subset"]["known"], 60);

    let oc_usage = stdout_json(&run(&[
        "--db",
        db_s,
        "usage",
        "--session",
        "syn-opencode-0001",
        "--json",
    ]));
    assert_eq!(oc_usage["usage"]["total"]["known"], 2700);

    let ai_usage = stdout_json(&run(&[
        "--db",
        db_s,
        "usage",
        "--session",
        "syn-aider-0001",
        "--json",
    ]));
    assert_eq!(ai_usage["usage"]["total"]["known"], 1700);

    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn optimize_plan_writes_out_diff() {
    let dir = tmpdir("opt-diff");
    let agents_md = dir.join("AGENTS.md");
    std::fs::write(&agents_md, "# Rules\nAlways run tests before finishing.\n").unwrap();
    let diff_path = dir.join("patch.diff");
    let out = run(&[
        "optimize",
        "plan",
        "--file",
        agents_md.to_str().unwrap(),
        "--demo",
        "--out-diff",
        diff_path.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(diff_path.exists());
    let diff = std::fs::read_to_string(&diff_path).unwrap();
    assert!(!diff.is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}
