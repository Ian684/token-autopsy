//! G-09: the committed third-party license list is complete and allowed.

#[test]
fn third_party_license_list_covers_cargo_lock_and_is_allowed() {
    use token_autopsy_bench::licenses::{allowed, lock_packages};
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let lock = std::fs::read_to_string(root.join("Cargo.lock")).unwrap();
    let list: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root.join("docs/release/THIRD_PARTY_LICENSES.json")).unwrap(),
    )
    .unwrap();
    let listed: std::collections::BTreeMap<(String, String), String> = list["rust"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                (
                    p["name"].as_str().unwrap().to_owned(),
                    p["version"].as_str().unwrap().to_owned(),
                ),
                p["license"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    let missing: Vec<String> = lock_packages(&lock)
        .into_iter()
        .filter(|k| !listed.contains_key(k))
        .map(|(n, v)| format!("{n} {v}"))
        .collect();
    assert!(
        missing.is_empty(),
        "run `cargo run -p token-autopsy-bench -- --licenses`; not listed: {missing:?}"
    );
    for ((n, v), l) in &listed {
        assert!(allowed(l), "{n} {v}: {l}");
    }
    assert!(
        !list["web_runtime"].as_array().unwrap().is_empty(),
        "web runtime deps listed"
    );
}
