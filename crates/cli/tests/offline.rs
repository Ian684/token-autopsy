//! G-12 (AGENTS.md v1.1 §0/§8): the product has no AI API and no outbound
//! HTTP client. Core features and the demo work without any API key.

use std::path::Path;
use std::process::Command;

/// Crates that make outbound HTTP requests or wrap LLM APIs.
const FORBIDDEN: &[&str] = &[
    "reqwest",
    "ureq",
    "isahc",
    "curl",
    "attohttpc",
    "surf",
    "hyper-tls",
    "hyper-rustls",
    "async-openai",
    "openai",
    "anthropic",
    "anthropic-sdk",
    "ollama-rs",
    "llm",
];

#[test]
fn lockfile_has_no_http_client_or_llm_crate() {
    let lock =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock"))
            .unwrap();
    let names: Vec<&str> = lock
        .lines()
        .filter_map(|l| l.strip_prefix("name = \""))
        .map(|l| l.trim_end_matches('"'))
        .collect();
    assert!(names.len() > 20, "lockfile parsed");
    for f in FORBIDDEN {
        assert!(!names.contains(f), "forbidden dependency {f} in Cargo.lock");
    }
}

#[test]
fn demo_runs_without_keys_and_reports_no_network() {
    // Strip every variable that could carry an API key.
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_token-autopsy"));
    for (k, _) in std::env::vars() {
        let u = k.to_ascii_uppercase();
        if u.contains("KEY")
            || u.contains("TOKEN")
            || u.contains("OPENAI")
            || u.contains("ANTHROPIC")
        {
            cmd.env_remove(&k);
        }
    }
    let dir = std::env::temp_dir().join(format!("ad-offline-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = cmd
        .args(["doctor", "--json", "--db"])
        .arg(dir.join("t.db"))
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(v["network"].as_str().unwrap().starts_with("none"), "{v}");
    assert!(v["ai_api"].as_str().unwrap().starts_with("none"), "{v}");
    let demo = Command::new(env!("CARGO_BIN_EXE_token-autopsy"))
        .args(["benchmark", "demo", "--json"])
        .output()
        .unwrap();
    assert!(demo.status.success());
}
