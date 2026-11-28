//! `cargo run -p agentdoctor-bench --release -- [--write]`
//! Prints E2/E5 results; with --write also stores JSON in benchmarks/results.

use agentdoctor_analysis::diagnose::Config;
use agentdoctor_bench::{Mode, RULES, errors, run_all, scenarios, score, unknown_violations};
use serde_json::json;

fn pct(x: Option<f64>) -> String {
    x.map_or("n/a".into(), |v| format!("{:.2}", v))
}

/// Scenarios bundled into `agentdoctor demo` so the demo shows real findings.
pub const DEMO_SCENARIOS: [&str; 3] = [
    "mix_storm_then_loop",
    "mix_oscillation_and_repeat_read",
    "r02_pos_test_3x",
];

fn main() {
    if std::env::args().any(|a| a == "--export-arena") {
        export_arena();
        return;
    }
    if std::env::args().any(|a| a == "--export-demo") {
        let body: String = scenarios::all()
            .into_iter()
            .filter(|s| DEMO_SCENARIOS.contains(&s.name))
            .map(|s| s.jsonl)
            .collect();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/synthetic/claude/waste.jsonl");
        std::fs::write(&path, body).expect("write demo fixture");
        println!("wrote {}", path.display());
        return;
    }
    let write = std::env::args().any(|a| a == "--write");
    let base = Config::default();
    let runs = run_all(&base);
    let all = scenarios::all();
    let holdout = all.iter().filter(|s| s.holdout).count();
    println!(
        "E2 synthetic detection — {} scenarios ({} holdout)\n",
        all.len(),
        holdout
    );

    let mut table = Vec::new();
    for (label, mode) in [
        ("state-aware, high confidence", Mode::High),
        ("state-aware, any confidence", Mode::Any),
        ("naive count baseline", Mode::Naive),
    ] {
        for (split, h) in [("all", None), ("holdout", Some(true))] {
            let m = score(&runs, mode, h);
            println!(
                "{label:<30} {split:<8} P={} R={} F1={}  (tp={} fp={} fn={})",
                pct(m.overall.precision()),
                pct(m.overall.recall()),
                pct(m.overall.f1()),
                m.overall.tp,
                m.overall.fp,
                m.overall.fn_
            );
            table.push(json!({"method": label, "split": split, "metrics": m}));
        }
    }
    println!("\nPer rule (all scenarios):");
    for rule in RULES {
        let h = score(&runs, Mode::High, None).per_rule[rule];
        let n = score(&runs, Mode::Naive, None).per_rule[rule];
        println!(
            "  {rule}  high: P={} R={}   naive: P={} R={}",
            pct(h.precision()),
            pct(h.recall()),
            pct(n.precision()),
            pct(n.recall())
        );
    }
    let errs_high = errors(&runs, Mode::High);
    let errs_naive = errors(&runs, Mode::Naive);
    println!("\nState-aware (high) errors: {errs_high:?}");
    println!("Naive errors: {}", errs_naive.len());
    let unk = unknown_violations(&runs);
    println!("High-confidence findings on deliberately incomplete data: {unk:?}");

    // E5 ablation.
    println!("\nE5 ablation (high confidence, all scenarios):");
    let mut ablation = Vec::new();
    for (name, cfg) in [
        ("full", base.clone()),
        (
            "no epoch (compaction)",
            Config {
                use_epoch: false,
                ..base.clone()
            },
        ),
        (
            "no write tracking",
            Config {
                use_write_tracking: false,
                ..base.clone()
            },
        ),
        (
            "no result fingerprint",
            Config {
                use_result_fp: false,
                ..base.clone()
            },
        ),
        (
            "no error signature",
            Config {
                use_error_sig: false,
                ..base.clone()
            },
        ),
    ] {
        let r = run_all(&cfg);
        let hi = score(&r, Mode::High, None);
        let any = score(&r, Mode::Any, None);
        println!(
            "  {name:<24} high P={} R={}   any P={} R={}",
            pct(hi.overall.precision()),
            pct(hi.overall.recall()),
            pct(any.overall.precision()),
            pct(any.overall.recall())
        );
        ablation.push(
            json!({"variant": name, "high": hi, "any": any, "errors_any": errors(&r, Mode::Any)}),
        );
    }

    // E4: activity proxy vs acceptance evidence.
    let e4 = agentdoctor_bench::run_e4();
    let acc = agentdoctor_bench::score_e4(&e4, true);
    let proxy = agentdoctor_bench::score_e4(&e4, false);
    println!("\nE4 progress ({} synthetic scenarios):", e4.len());
    for (name, s) in [
        ("acceptance evidence", &acc),
        ("activity proxy (edits done)", &proxy),
    ] {
        println!(
            "  {name:<28} mean |error| {}  false 'done' {}  regressions found {}/{}  invented values {}  accepted agree {}/{}",
            s.mean_abs_error_final
                .map_or("n/a".into(), |x| format!("{x:.2}")),
            s.false_done,
            s.regressions_found,
            s.regressions_true,
            s.invented_values,
            s.accepted_agree,
            s.scenarios
        );
    }

    if write {
        let e4_out = json!({
            "experiment": "E4 progress: activity proxy vs acceptance evidence",
            "data": "synthetic only (crates/bench/src/scenarios.rs e4(), same author as the method)",
            "spec": agentdoctor_bench::scenarios::E4_SPEC,
            "rows": e4,
            "acceptance": acc,
            "proxy": proxy,
            "reproduce": "cargo run -p agentdoctor-bench --release -- --write",
        });
        let p4 = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../benchmarks/results/E4-synthetic.json");
        std::fs::write(&p4, serde_json::to_string_pretty(&e4_out).expect("json"))
            .expect("write E4");
        let out = json!({
            "experiment": "E2 detection + E5 ablation",
            "data": "synthetic only (agentdoctor-bench scenarios, same author as the rules)",
            "scenarios": all,
            "config": base,
            "e2": table,
            "e2_errors_high": errs_high,
            "e2_errors_naive": errs_naive,
            "unknown_high_violations": unk,
            "e5": ablation,
            "reproduce": "cargo run -p agentdoctor-bench --release -- --write",
        });
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../benchmarks/results/E2-E5-synthetic.json");
        std::fs::write(&path, serde_json::to_string_pretty(&out).expect("json"))
            .expect("write results");
        println!("\nwrote {}", path.display());
    }
}

/// Writes the Arena demo (manifest, spec, one trace per run) to
/// fixtures/synthetic/arena so `agentdoctor benchmark run` can replay it.
fn export_arena() {
    const REPEATS: u32 = 12;
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/synthetic/arena");
    std::fs::create_dir_all(dir.join("traces")).expect("dir");
    let spec: serde_json::Value = serde_json::from_str(scenarios::ARENA_SPEC).expect("spec");
    std::fs::write(
        dir.join("spec.json"),
        serde_json::to_string_pretty(&spec).expect("json") + "\n",
    )
    .expect("write spec");
    let mut traces: std::collections::BTreeMap<&str, Vec<String>> = Default::default();
    for (arm, r, body) in scenarios::arena(REPEATS, 2026) {
        let rel = format!("traces/{arm}-{:02}.jsonl", r + 1);
        std::fs::write(dir.join(&rel), body).expect("write trace");
        traces.entry(arm).or_default().push(rel);
    }
    let manifest = json!({
        "schema": "agentdoctor-experiment/1",
        "experiment_id": "arena-demo",
        "hypothesis": "SYNTHETIC DEMO: reading each file once and fixing before re-running tests uses fewer tokens without lowering the success rate",
        "task": {"task_id": "arena-demo", "baseline": "synthetic-baseline-0001", "acceptance": "spec.json"},
        "agent": {"name": "claude-code", "model": "claude-synthetic", "version": "synthetic"},
        "environment": {
            "tools_permissions": "recorded traces only; nothing is executed",
            "machine": "n/a (replay)",
            "dependency_lock": "n/a (replay)",
            "network": "none (replay)",
            "cache": "as recorded in the traces"
        },
        "arms": [
            {"arm_id": "A", "role": "baseline", "strategy": "original instructions"},
            {"arm_id": "B", "role": "candidate", "strategy": "read each file once; fix before re-running tests"}
        ],
        "repeats": REPEATS,
        "seed": 7,
        "order": "interleaved",
        "limits": {"max_tokens_per_run": 400000, "max_total_tokens": 20000000},
        "quality_gate": {"non_inferiority_margin": 0.05, "pre_registered": true, "min_runs_per_arm": 10},
        "replay": {"provider": "claude_code", "traces": traces}
    });
    std::fs::write(
        dir.join("manifest.json"),
        serde_json::to_string_pretty(&manifest).expect("json") + "\n",
    )
    .expect("write manifest");
    println!("wrote {}", dir.display());
}
