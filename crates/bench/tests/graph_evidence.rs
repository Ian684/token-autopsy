//! P4-11: graph-backed evidence. Counts the findings whose confidence the
//! behaviour graph raised, and checks that no finding outside R03/R04, or
//! with counter-evidence, was touched.

use serde_json::json;
use token_autopsy_air::Provider;
use token_autopsy_analysis::diagnose::{Config, DiagEvent, Level, diagnose_session};
use token_autopsy_bench::run_all;
use token_autopsy_store::{Filter, Store};

#[test]
fn graph_evidence_only_raises_corroborated_r03_r04() {
    let with = run_all(&Config::default());
    let without = run_all(&Config {
        use_graph_evidence: false,
        ..Config::default()
    });
    let mut raised = Vec::new();
    for (a, b) in with.iter().zip(&without) {
        assert_eq!(a.findings.len(), b.findings.len(), "{}", a.scenario.name);
        let mut bs: Vec<_> = b
            .findings
            .iter()
            .map(|f| (f.finding_id.clone(), f.confidence_level))
            .collect();
        bs.sort();
        for f in &a.findings {
            let before = bs
                .iter()
                .find(|x| x.0 == f.finding_id)
                .expect("same findings")
                .1;
            if before != f.confidence_level {
                assert!(matches!(f.rule_id, "R03" | "R04"), "{}", f.rule_id);
                assert_eq!((before, f.confidence_level), (Level::Medium, Level::High));
                assert!(f.counterevidence.is_empty());
                assert!(f.confidence_basis.contains("state cycle"));
                raised.push(format!("{}:{}", a.scenario.name, f.rule_id));
            }
        }
    }
    // Report what the graph raised on the synthetic set (may be empty).
    println!("raised by graph evidence: {raised:?}");
}

/// Claude-format lines: a tool call and its result.
fn step(
    lines: &mut Vec<String>,
    n: &mut u32,
    name: &str,
    input: serde_json::Value,
    result: &str,
    err: bool,
) {
    *n += 1;
    let ts = |s: u32| format!("2026-11-01T10:{:02}:{:02}.000Z", s / 60, s % 60);
    let id = format!("tu{n}");
    lines.push(json!({"type":"assistant","sessionId":"g","uuid":format!("a{n}"),"isSidechain":false,"cwd":"/w","requestId":format!("r{n}"),"timestamp":ts(*n * 10),
        "message":{"id":format!("m{n}"),"type":"message","role":"assistant","model":"m","content":[{"type":"tool_use","id":id,"name":name,"input":input}],
        "usage":{"input_tokens":1,"cache_read_input_tokens":0,"cache_creation_input_tokens":0,"output_tokens":1}}}).to_string());
    lines.push(json!({"type":"user","sessionId":"g","uuid":format!("u{n}"),"isSidechain":false,"timestamp":ts(*n * 10 + 5),
        "message":{"role":"user","content":[{"type":"tool_result","tool_use_id":id,"content":result,"is_error":err}]}}).to_string());
}

fn findings(text: &str, cfg: &Config) -> Vec<token_autopsy_analysis::diagnose::Finding> {
    let dir = std::env::temp_dir().join(format!("token-autopsy-p411-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("g.jsonl");
    std::fs::write(&path, text).unwrap();
    let mut store = Store::open_in_memory().unwrap();
    store.ingest_file(Provider::ClaudeCode, &path).unwrap();
    let f = Filter {
        session_id: Some("g".into()),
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
    if std::env::var("P411_DEBUG").is_ok() {
        let g = token_autopsy_analysis::graph::build(&evs);
        eprintln!(
            "obs={} states={} cycles={:?}",
            g.summary.observations,
            g.summary.distinct_states,
            g.summary
                .cycles
                .iter()
                .map(|c| (c.states, c.evidence.clone()))
                .collect::<Vec<_>>()
        );
        for e in &evs {
            eprintln!(
                "{} {} {:?} {}",
                e.event_id, e.event_type, e.tool_call_id, e.payload
            );
        }
    }
    diagnose_session("g", &evs, &rows, cfg)
}

#[test]
fn a_single_undo_back_to_an_observed_state_is_confirmed_by_the_graph() {
    // test ok → edit x→y → test fails → undo y→x → test ok again: the
    // session returned to an observed state (same files, same outcome).
    let (mut l, mut n) = (Vec::new(), 0);
    step(
        &mut l,
        &mut n,
        "Bash",
        json!({"command":"cargo test"}),
        "test result: ok. 3 passed",
        false,
    );
    step(
        &mut l,
        &mut n,
        "Edit",
        json!({"file_path":"src/a.rs","old_string":"x","new_string":"y"}),
        "ok",
        false,
    );
    step(
        &mut l,
        &mut n,
        "Bash",
        json!({"command":"cargo test"}),
        "Exit code 101
error[E0425]: cannot find value `y`",
        true,
    );
    step(
        &mut l,
        &mut n,
        "Edit",
        json!({"file_path":"src/a.rs","old_string":"y","new_string":"x"}),
        "ok",
        false,
    );
    step(
        &mut l,
        &mut n,
        "Bash",
        json!({"command":"cargo test"}),
        "test result: ok. 3 passed",
        false,
    );
    let text = l.join(
        "
",
    ) + "
";
    let on = findings(&text, &Config::default());
    let off = findings(
        &text,
        &Config {
            use_graph_evidence: false,
            ..Config::default()
        },
    );
    let r04 = |v: &[token_autopsy_analysis::diagnose::Finding]| {
        v.iter()
            .find(|f| f.rule_id == "R04")
            .map(|f| f.confidence_level)
    };
    assert_eq!(
        r04(&off),
        Some(Level::Medium),
        "a single exact undo alone is medium"
    );
    assert_eq!(r04(&on), Some(Level::High), "the state cycle confirms it");
    let f = on.iter().find(|f| f.rule_id == "R04").unwrap();
    assert!(f.evidence.iter().any(|e| e.contains("state cycle")));

    // Without the return to an observed state (no test before the edit), no cycle: stays medium.
    let (mut l, mut n) = (Vec::new(), 0);
    step(
        &mut l,
        &mut n,
        "Edit",
        json!({"file_path":"src/a.rs","old_string":"x","new_string":"y"}),
        "ok",
        false,
    );
    step(
        &mut l,
        &mut n,
        "Edit",
        json!({"file_path":"src/a.rs","old_string":"y","new_string":"x"}),
        "ok",
        false,
    );
    let text = l.join(
        "
",
    ) + "
";
    assert_eq!(
        r04(&findings(&text, &Config::default())),
        Some(Level::Medium)
    );
}
