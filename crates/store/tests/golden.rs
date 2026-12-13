//! Golden accounting tests: fixture → adapter → SQLite → query must equal the
//! hand-computed totals in fixtures/expected (AGENTS.md §5.3 acceptance).

use std::path::{Path, PathBuf};

use serde_json::Value;
use token_autopsy_air::Provider;
use token_autopsy_store::{Filter, Store};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn fixture(rel: &str) -> PathBuf {
    root().join("fixtures/synthetic").join(rel)
}

fn expected(name: &str) -> Value {
    let p = root()
        .join("fixtures/expected")
        .join(format!("{name}.json"));
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

fn tmpdir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("token-autopsy-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn check(store: &Store, provider: Provider, name: &str) {
    let exp = expected(name);
    let f = Filter {
        provider: Some(provider),
        session_id: None,
        ..Default::default()
    };
    let totals = serde_json::to_value(store.usage_totals(&f).unwrap()).unwrap();
    assert_eq!(totals, exp["totals"], "{name}: totals");
    assert_eq!(
        store.event_count(&f).unwrap(),
        exp["events"].as_u64().unwrap(),
        "{name}: events"
    );
    let flags = serde_json::to_value(store.flag_counts(&f).unwrap()).unwrap();
    assert_eq!(flags, exp["flagged_requests"], "{name}: flags");
    let sessions: Vec<String> = store
        .sessions(&f)
        .unwrap()
        .into_iter()
        .map(|s| s.session_id)
        .collect();
    let exp_sessions: Vec<String> = serde_json::from_value(exp["sessions"].clone()).unwrap();
    assert_eq!(sessions, exp_sessions, "{name}: sessions");
}

fn cases() -> [(Provider, &'static str, &'static str); 7] {
    [
        (Provider::Codex, "codex/normal.jsonl", "codex_normal"),
        (Provider::Codex, "codex/edge.jsonl", "codex_edge"),
        (Provider::Codex, "codex/records.jsonl", "codex_records"),
        (Provider::ClaudeCode, "claude/normal.jsonl", "claude_normal"),
        (Provider::ClaudeCode, "claude/edge.jsonl", "claude_edge"),
        // Timezone offsets, a model switch, interleaved requests with stream updates.
        (Provider::ClaudeCode, "claude/mixed.jsonl", "claude_mixed"),
        // Canonical AIR JSONL from any producer ("other" sources).
        (Provider::Other, "air/normal.jsonl", "air_normal"),
    ]
}

#[test]
fn golden_totals_match_hand_computed() {
    for (provider, rel, name) in cases() {
        let mut store = Store::open_in_memory().unwrap();
        let rep = store.ingest_file(provider, &fixture(rel)).unwrap();
        let exp = expected(name);
        let diag = serde_json::to_value(&rep.diagnostics).unwrap();
        assert_eq!(diag, exp["diagnostics"], "{name}: diagnostics");
        if let Some(s) = exp.get("store") {
            assert_eq!(
                rep.usage_inserted,
                s["inserted"].as_u64().unwrap(),
                "{name}: inserted"
            );
            assert_eq!(
                rep.usage_duplicates,
                s["duplicates"].as_u64().unwrap(),
                "{name}: duplicates"
            );
            assert_eq!(
                rep.usage_updated,
                s["updated"].as_u64().unwrap(),
                "{name}: updated"
            );
        }
        check(&store, provider, name);
    }
}

#[test]
fn reimport_adds_nothing() {
    for (provider, rel, name) in cases() {
        let mut store = Store::open_in_memory().unwrap();
        store.ingest_file(provider, &fixture(rel)).unwrap();
        let second = store.ingest_file(provider, &fixture(rel)).unwrap();
        assert_eq!(second.usage_inserted, 0, "{name}");
        assert_eq!(second.events_inserted, 0, "{name}");
        check(&store, provider, name);
    }
}

#[test]
fn per_session_and_global_sums_agree() {
    let mut store = Store::open_in_memory().unwrap();
    for (provider, rel, _) in cases() {
        store.ingest_file(provider, &fixture(rel)).unwrap();
    }
    let global = store.usage_totals(&Filter::default()).unwrap();
    let mut sum = token_autopsy_air::UsageTotals::default();
    for s in store.sessions(&Filter::default()).unwrap() {
        sum.merge(&s.usage);
    }
    assert_eq!(global, sum);
    // + air_normal: 3 requests, 1085 known, 1 unknown; + claude_mixed: 3 requests, 233 known (hand-computed).
    assert_eq!(global.requests, 3 + 2 + 4 + 3 + 1 + 3 + 3);
    assert_eq!(global.total.known, 3850 + 110 + 3990 + 15885 + 1085 + 233);
    assert_eq!(global.total.unknown_count, 2 + 1);
}

#[test]
fn incremental_append_with_split_line_equals_full_import() {
    for (provider, rel, name) in cases() {
        let dir = tmpdir(&format!("incr-{name}"));
        let target = dir.join("log.jsonl");
        let full = std::fs::read(fixture(rel)).unwrap();
        let mut store = Store::open_in_memory().unwrap();
        // Write in 3 uneven pieces that cut lines in the middle.
        let cuts = [full.len() / 3 + 7, 2 * full.len() / 3 + 3, full.len()];
        let mut start = 0;
        for cut in cuts {
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&target)
                .unwrap();
            std::io::Write::write_all(&mut f, &full[start..cut]).unwrap();
            drop(f);
            store.ingest_file(provider, &target).unwrap();
            start = cut;
        }
        check(&store, provider, name);
        assert_eq!(
            serde_json::to_value(store.import_diagnostics().unwrap()).unwrap(),
            expected(name)["diagnostics"],
            "{name}: cumulative diagnostics"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn copied_file_is_not_double_counted() {
    let dir = tmpdir("copy");
    let mut store = Store::open_in_memory().unwrap();
    for (provider, rel, _) in cases() {
        let copy = dir.join(rel.replace('/', "_"));
        std::fs::copy(fixture(rel), &copy).unwrap();
        store.ingest_file(provider, &fixture(rel)).unwrap();
        store.ingest_file(provider, &copy).unwrap();
    }
    for (provider, _, name) in cases() {
        // Each provider has two fixtures, so check the per-session totals.
        let exp = expected(name);
        // A fixture with several sessions is the only one of its provider:
        // compare the provider total then.
        let sessions = exp["sessions"].as_array().unwrap();
        let sid = (sessions.len() == 1).then(|| sessions[0].as_str().unwrap().to_owned());
        let t = store
            .usage_totals(&Filter {
                provider: Some(provider),
                session_id: sid,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(serde_json::to_value(t).unwrap(), exp["totals"], "{name}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn truncated_or_replaced_file_resets_cursor_without_double_count() {
    let dir = tmpdir("trunc");
    let target = dir.join("log.jsonl");
    std::fs::copy(fixture("codex/normal.jsonl"), &target).unwrap();
    let mut store = Store::open_in_memory().unwrap();
    store.ingest_file(Provider::Codex, &target).unwrap();
    // Rotation: the same path now holds a different, shorter log.
    std::fs::copy(fixture("codex/edge.jsonl"), &target).unwrap();
    let rep = store.ingest_file(Provider::Codex, &target).unwrap();
    assert!(rep.source_reset);
    let t = store.usage_totals(&Filter::default()).unwrap();
    assert_eq!(t.requests, 3 + 2);
    // And back again: nothing new is counted.
    std::fs::copy(fixture("codex/normal.jsonl"), &target).unwrap();
    let rep = store.ingest_file(Provider::Codex, &target).unwrap();
    assert!(rep.source_reset);
    assert_eq!(rep.usage_inserted, 0);
    assert_eq!(store.usage_totals(&Filter::default()).unwrap().requests, 5);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn oversized_line_is_skipped_and_following_lines_still_count() {
    let dir = tmpdir("oversized");
    let target = dir.join("log.jsonl");
    let normal = std::fs::read(fixture("codex/normal.jsonl")).unwrap();
    // Session meta first, then a line just over the limit, then the rest.
    let split = normal.iter().position(|&b| b == b'\n').unwrap() + 1;
    let mut data = normal[..split].to_vec();
    data.extend_from_slice(b"{\"type\":\"compacted\",\"payload\":{\"message\":\"");
    data.resize(data.len() + token_autopsy_adapters::MAX_LINE_BYTES, b'x');
    data.extend_from_slice(b"\"}}\n");
    data.extend_from_slice(&normal[split..]);
    std::fs::write(&target, &data).unwrap();
    let mut store = Store::open_in_memory().unwrap();
    let rep = store.ingest_file(Provider::Codex, &target).unwrap();
    assert_eq!(rep.diagnostics.oversized_lines, 1);
    assert_eq!(rep.byte_offset, data.len() as u64);
    let t = store.usage_totals(&Filter::default()).unwrap();
    assert_eq!(
        serde_json::to_value(t).unwrap(),
        expected("codex_normal")["totals"]
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn file_database_persists_and_migrations_are_idempotent() {
    let dir = tmpdir("db");
    let db = dir.join("a.db");
    {
        let mut s = Store::open(&db).unwrap();
        s.ingest_file(Provider::Codex, &fixture("codex/normal.jsonl"))
            .unwrap();
        assert_eq!(s.schema_version().unwrap(), 11);
    }
    let s = Store::open(&db).unwrap();
    assert_eq!(s.schema_version().unwrap(), 11);
    assert_eq!(
        s.usage_totals(&Filter::default()).unwrap().total.known,
        3850
    );
    drop(s);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn v1_database_upgrades_without_losing_rows() {
    let dir = tmpdir("migrate");
    let db = dir.join("old.db");
    {
        // Simulate a database written by schema v1 (no turn_id column).
        let c = rusqlite::Connection::open(&db).unwrap();
        c.execute_batch(
            "CREATE TABLE migrations(version INTEGER PRIMARY KEY, applied_at INTEGER NOT NULL);
             INSERT INTO migrations VALUES (1, 0);
             CREATE TABLE authorized_roots(path TEXT NOT NULL, provider TEXT NOT NULL, granted_at INTEGER NOT NULL, PRIMARY KEY(provider, path));
             CREATE TABLE sources(id TEXT PRIMARY KEY, path TEXT NOT NULL UNIQUE, provider TEXT NOT NULL, adapter_version TEXT NOT NULL, head_len INTEGER NOT NULL, head_digest TEXT NOT NULL, last_import_at INTEGER NOT NULL);
             CREATE TABLE import_cursors(source_id TEXT PRIMARY KEY REFERENCES sources(id) ON DELETE CASCADE, byte_offset INTEGER NOT NULL, state_json TEXT NOT NULL, diagnostics_json TEXT NOT NULL, resets INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE sessions(provider TEXT NOT NULL, id TEXT NOT NULL, parent_session_id TEXT, PRIMARY KEY(provider, id));
             CREATE TABLE events(event_id TEXT PRIMARY KEY, provider TEXT NOT NULL, session_id TEXT NOT NULL, type TEXT NOT NULL, timestamp_utc TEXT, sequence INTEGER, turn_id TEXT, request_id TEXT, tool_call_id TEXT, source_id TEXT NOT NULL, record_offset INTEGER, provenance TEXT NOT NULL, payload_json TEXT NOT NULL, quality_flags_json TEXT NOT NULL);
             CREATE TABLE usage(provider TEXT NOT NULL, request_key TEXT NOT NULL, session_id TEXT NOT NULL, agent_id TEXT, timestamp_utc TEXT, model TEXT, input_uncached INTEGER, input_cache_read INTEGER, input_cache_write INTEGER, output_total INTEGER, reasoning_subset INTEGER, raw_total INTEGER, source_mode TEXT NOT NULL, source_id TEXT NOT NULL, record_offset INTEGER, quality_flags_json TEXT NOT NULL, PRIMARY KEY(provider, request_key));
             INSERT INTO usage VALUES ('codex','old-key','old-session',NULL,NULL,NULL,1,2,3,4,NULL,NULL,'delta','src',0,'[]');",
        )
        .unwrap();
    }
    let s = Store::open(&db).unwrap();
    assert_eq!(s.schema_version().unwrap(), 11);
    let rows = s.usage_rows(&Filter::default()).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].total(), Some(10));
    assert_eq!(
        rows[0].turn_id, None,
        "old rows stay unattributed, never guessed"
    );
    drop(s);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn turns_are_attributed_from_observed_boundaries() {
    let mut store = Store::open_in_memory().unwrap();
    for (provider, rel, _) in cases() {
        store.ingest_file(provider, &fixture(rel)).unwrap();
    }
    let rows = store.usage_rows(&Filter::default()).unwrap();
    let turn_of = |key_part: &str| {
        rows.iter()
            .find(|u| u.request_key.contains(key_part))
            .unwrap()
            .turn_id
            .clone()
    };
    // Claude: main-thread prompt u1 opens the turn; the sidechain stays inside it.
    assert_eq!(turn_of("msg_A").as_deref(), Some("prompt:u1"));
    assert_eq!(turn_of("msg_B").as_deref(), Some("prompt:u1"));
    assert_eq!(turn_of("msg_C").as_deref(), Some("prompt:u1"));
    // Claude edge has no prompt line: unknown, not guessed.
    assert_eq!(turn_of("msg_D"), None);
    // Codex: task_started turn_id t1 covers all three requests; edge has none.
    for u in rows.iter().filter(|u| u.session_id == "syn-codex-0001") {
        assert_eq!(u.turn_id.as_deref(), Some("t1"));
    }
    for u in rows.iter().filter(|u| u.session_id == "syn-codex-0002") {
        assert_eq!(u.turn_id, None);
    }
}

fn zst(bytes: &[u8]) -> Vec<u8> {
    ruzstd::encoding::compress_to_vec(bytes, ruzstd::encoding::CompressionLevel::Fastest)
}

#[test]
fn compressed_archives_match_plain_and_are_not_reread() {
    for (provider, rel, name) in cases() {
        let dir = tmpdir(&format!("zst-{name}"));
        let plain = std::fs::read(fixture(rel)).unwrap();
        // Single-frame archive.
        let one = dir.join("one.jsonl.zst");
        std::fs::write(&one, zst(&plain)).unwrap();
        let mut store = Store::open_in_memory().unwrap();
        store.ingest_file(provider, &one).unwrap();
        check(&store, provider, name);
        // Unchanged + complete: skipped without decompressing again.
        let again = store.ingest_file(provider, &one).unwrap();
        assert_eq!(again.bytes_read, 0, "{name}");
        assert_eq!(again.usage_inserted, 0, "{name}");

        // Multi-frame archive split mid-line, in a fresh store.
        let cut = plain.len() / 2 + 3;
        let mut multi = zst(&plain[..cut]);
        multi.extend(zst(&plain[cut..]));
        let two = dir.join("two.jsonl.zst");
        std::fs::write(&two, multi).unwrap();
        let mut store2 = Store::open_in_memory().unwrap();
        store2.ingest_file(provider, &two).unwrap();
        check(&store2, provider, name);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn replaced_archive_is_reimported_without_double_count() {
    let dir = tmpdir("zst-replace");
    let p = dir.join("a.jsonl.zst");
    let normal = std::fs::read(fixture("codex/normal.jsonl")).unwrap();
    let half = normal
        .iter()
        .take(normal.len() / 2)
        .rposition(|&b| b == b'\n')
        .unwrap()
        + 1;
    std::fs::write(&p, zst(&normal[..half])).unwrap();
    let mut store = Store::open_in_memory().unwrap();
    store.ingest_file(Provider::Codex, &p).unwrap();
    // The archive is rewritten with the full session.
    std::fs::write(&p, zst(&normal)).unwrap();
    let rep = store.ingest_file(Provider::Codex, &p).unwrap();
    assert!(rep.source_reset);
    check(&store, Provider::Codex, "codex_normal");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn corrupt_archive_fails_cleanly() {
    let dir = tmpdir("zst-corrupt");
    let p = dir.join("bad.jsonl.zst");
    std::fs::write(&p, b"this is not zstd").unwrap();
    let mut store = Store::open_in_memory().unwrap();
    assert!(store.ingest_file(Provider::Codex, &p).is_err());
    assert_eq!(store.usage_totals(&Filter::default()).unwrap().requests, 0);
    let listed = token_autopsy_store::discover(&dir).unwrap();
    assert_eq!(listed.len(), 1, "discover lists .jsonl.zst");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn private_content_is_not_stored() {
    let dir = tmpdir("privacy");
    let db = dir.join("p.db");
    {
        let mut s = Store::open(&db).unwrap();
        for (provider, rel, _) in cases() {
            s.ingest_file(provider, &fixture(rel)).unwrap();
        }
    }
    // Checkpoint the WAL so every byte is in the main file, then scan it.
    {
        let c = rusqlite::Connection::open(&db).unwrap();
        c.pragma_update(None, "wal_checkpoint", "TRUNCATE").unwrap();
    }
    let bytes = std::fs::read(&db).unwrap();
    let hay = String::from_utf8_lossy(&bytes);
    // Positive control: stored metadata must be findable by this scan.
    assert!(hay.contains("syn-codex-0001") && hay.contains("claude-synthetic"));
    for needle in [
        "SYNTHETIC PROMPT",
        "SYNTHETIC OUTPUT",
        "SYNTHETIC FILE",
        "/synthetic/a.rs",
        "\"cmd\"",
        "SYNTHETIC SECRET ARGS",
        "SYNTHETIC CONTENT",
    ] {
        assert!(
            !hay.contains(needle),
            "database contains private content: {needle}"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn watcher_imports_appended_lines_once() {
    use token_autopsy_store::watch::Watcher;
    for (provider, rel, name) in cases() {
        let dir = tmpdir(&format!("watch-{name}"));
        let target = dir.join("live.jsonl");
        let full = std::fs::read(fixture(rel)).unwrap();
        let mut store = Store::open_in_memory().unwrap();
        store
            .authorize_root(provider, &dir.canonicalize().unwrap())
            .unwrap();
        let mut w = Watcher::new(Some(provider));

        let half = full.len() / 2 + 5; // cuts a line in the middle
        std::fs::write(&target, &full[..half]).unwrap();
        let t1 = w.poll(&mut store).unwrap();
        assert_eq!((t1.files, t1.changed), (1, 1), "{name}");

        // Nothing changed: the file is not read again.
        let t2 = w.poll(&mut store).unwrap();
        assert_eq!(t2.changed, 0, "{name}");
        assert!(!t2.is_news(), "{name}");

        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&target)
            .unwrap();
        std::io::Write::write_all(&mut f, &full[half..]).unwrap();
        drop(f);
        let t3 = w.poll(&mut store).unwrap();
        assert_eq!(t3.changed, 1, "{name}");
        assert!(t1.is_news() || t3.is_news(), "{name}");
        assert!(
            !t1.report.sessions_touched.is_empty() || !t3.report.sessions_touched.is_empty(),
            "{name}: touched sessions are reported"
        );
        // Same totals as one full import.
        check(&store, provider, name);

        // Removing the file is reported, not an error.
        std::fs::remove_file(&target).unwrap();
        let t4 = w.poll(&mut store).unwrap();
        assert_eq!((t4.files, t4.vanished), (0, 1), "{name}");
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn watcher_reports_truncation_as_reset() {
    use token_autopsy_store::watch::Watcher;
    let (provider, rel, _) = cases()[0];
    let dir = tmpdir("watch-reset");
    let target = dir.join("live.jsonl");
    let full = std::fs::read(fixture(rel)).unwrap();
    let mut store = Store::open_in_memory().unwrap();
    store
        .authorize_root(provider, &dir.canonicalize().unwrap())
        .unwrap();
    let mut w = Watcher::new(None);
    std::fs::write(&target, &full).unwrap();
    w.poll(&mut store).unwrap();
    // Rewritten with different, shorter content.
    std::fs::write(&target, b"{}\n").unwrap();
    let t = w.poll(&mut store).unwrap();
    assert_eq!(t.resets.len(), 1);
    assert!(t.is_news());
    std::fs::remove_dir_all(dir).unwrap();
}

fn two_agents(name: &str) -> (Store, PathBuf) {
    let dir = tmpdir(name);
    for (sub, rel) in [
        ("codex", "codex/normal.jsonl"),
        ("claude", "claude/normal.jsonl"),
    ] {
        std::fs::create_dir_all(dir.join(sub)).unwrap();
        std::fs::copy(fixture(rel), dir.join(sub).join("log.jsonl")).unwrap();
    }
    let mut store = Store::open_in_memory().unwrap();
    store
        .ingest_file(Provider::Codex, &dir.join("codex/log.jsonl"))
        .unwrap();
    store
        .ingest_file(Provider::ClaudeCode, &dir.join("claude/log.jsonl"))
        .unwrap();
    (store, dir)
}

fn requests(store: &Store, p: Option<Provider>) -> u64 {
    store
        .usage_totals(&Filter {
            provider: p,
            ..Default::default()
        })
        .unwrap()
        .requests
}

#[test]
fn purge_by_agent_previews_exactly_and_rescan_restores() {
    use token_autopsy_store::purge::PurgeScope;
    let (mut store, dir) = two_agents("purge-agent");
    let codex = requests(&store, Some(Provider::Codex));
    let claude = requests(&store, Some(Provider::ClaudeCode));
    let scope = PurgeScope {
        agent: Some("claude".into()),
        ..Default::default()
    };
    let plan = store.purge_preview(&scope).unwrap();
    assert_eq!(plan.counts.usage, claude);
    assert_eq!(plan.counts.cursors_forgotten, 1);
    // The preview deleted nothing.
    assert_eq!(requests(&store, Some(Provider::ClaudeCode)), claude);
    // A wrong token is refused.
    assert!(store.purge(&scope, "0000").is_err());
    let done = store.purge(&scope, &plan.confirm_token).unwrap();
    assert_eq!(done, plan.counts);
    assert_eq!(requests(&store, Some(Provider::ClaudeCode)), 0);
    assert_eq!(
        requests(&store, Some(Provider::Codex)),
        codex,
        "other agent untouched"
    );
    // The log file itself is untouched, and a re-import restores the totals.
    assert!(dir.join("claude/log.jsonl").is_file());
    store
        .ingest_file(Provider::ClaudeCode, &dir.join("claude/log.jsonl"))
        .unwrap();
    check(&store, Provider::ClaudeCode, "claude_normal");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn purge_session_stays_deleted_and_stale_token_is_refused() {
    use token_autopsy_store::purge::PurgeScope;
    let (mut store, dir) = two_agents("purge-session");
    let sid = store
        .sessions(&Filter {
            provider: Some(Provider::ClaudeCode),
            ..Default::default()
        })
        .unwrap()[0]
        .session_id
        .clone();
    let scope = PurgeScope {
        session_id: Some(sid.clone()),
        ..Default::default()
    };
    let plan = store.purge_preview(&scope).unwrap();
    assert_eq!(plan.counts.sessions, 1);
    assert_eq!(plan.counts.cursors_forgotten, 0);
    store.purge(&scope, &plan.confirm_token).unwrap();
    let f = Filter {
        session_id: Some(sid),
        ..Default::default()
    };
    assert_eq!(store.event_count(&f).unwrap(), 0);
    // Cursor kept: re-importing the unchanged file does not bring it back.
    store
        .ingest_file(Provider::ClaudeCode, &dir.join("claude/log.jsonl"))
        .unwrap();
    assert_eq!(store.event_count(&f).unwrap(), 0);

    // A token from before a change is refused and deletes nothing.
    let all = PurgeScope {
        all: true,
        ..Default::default()
    };
    let old = store.purge_preview(&all).unwrap();
    std::fs::copy(fixture("codex/edge.jsonl"), dir.join("codex/more.jsonl")).unwrap();
    store
        .ingest_file(Provider::Codex, &dir.join("codex/more.jsonl"))
        .unwrap();
    let before = requests(&store, None);
    assert!(store.purge(&all, &old.confirm_token).is_err());
    assert_eq!(requests(&store, None), before);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn purge_before_date_retention_and_everything() {
    use token_autopsy_store::purge::{PurgeScope, day_string};
    let (mut store, dir) = two_agents("purge-before");
    // Nothing is older than 1970-01-02; everything is older than 2999-01-01.
    let early = PurgeScope {
        before: Some("1970-01-02".into()),
        ..Default::default()
    };
    assert_eq!(store.purge_preview(&early).unwrap().counts.usage, 0);
    let late = PurgeScope {
        before: Some("2999-01-01".into()),
        ..Default::default()
    };
    let plan = store.purge_preview(&late).unwrap();
    assert!(plan.counts.usage > 0);
    assert!(plan.counts.usage <= requests(&store, None));

    // Retention: 1 day, applied "far in the future", removes the timed rows.
    assert_eq!(store.apply_retention(0).unwrap(), None, "no retention set");
    store.set_retention_days(Some(1)).unwrap();
    assert_eq!(store.retention_days().unwrap(), Some(1));
    assert!(store.set_retention_days(Some(0)).is_err());
    let deleted = store.apply_retention(36_500 + 30_000).unwrap().unwrap();
    assert_eq!(deleted.usage, plan.counts.usage);
    assert_eq!(day_string(0), "1970-01-01");

    // Validation.
    assert!(store.purge_preview(&PurgeScope::default()).is_err());
    assert!(
        store
            .purge_preview(&PurgeScope {
                all: true,
                agent: Some("codex".into()),
                ..Default::default()
            })
            .is_err()
    );
    assert!(
        store
            .purge_preview(&PurgeScope {
                before: Some("2026-02-30".into()),
                ..Default::default()
            })
            .is_err()
    );

    // Everything also forgets authorized folders and settings.
    store
        .authorize_root(Provider::Codex, &dir.canonicalize().unwrap())
        .unwrap();
    let ev = PurgeScope {
        everything: true,
        ..Default::default()
    };
    let p = store.purge_preview(&ev).unwrap();
    assert_eq!(p.counts.authorized_folders, 1);
    store.purge(&ev, &p.confirm_token).unwrap();
    assert!(store.authorized_roots().unwrap().is_empty());
    assert_eq!(store.retention_days().unwrap(), None);
    assert_eq!(requests(&store, None), 0);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn rebuild_preview_counts_missing_files_and_clear_reimports() {
    let (mut store, dir) = two_agents("rebuild");
    assert_eq!(store.rebuild_preview().unwrap(), (2, 0));
    std::fs::remove_file(dir.join("codex/log.jsonl")).unwrap();
    assert_eq!(
        store.rebuild_preview().unwrap(),
        (2, 1),
        "a rebuild would lose the codex data"
    );
    store.clear_imported().unwrap();
    assert_eq!(requests(&store, None), 0);
    store
        .ingest_file(Provider::ClaudeCode, &dir.join("claude/log.jsonl"))
        .unwrap();
    check(&store, Provider::ClaudeCode, "claude_normal");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn usage_totals_sql_matches_rows() {
    // The SQL aggregate must equal the row-by-row reference on every
    // fixture, per provider, per session and with date filters.
    let mut store = Store::open_in_memory().unwrap();
    for (provider, rel, _) in cases() {
        store.ingest_file(provider, &fixture(rel)).unwrap();
    }
    let mut filters = vec![Filter::default()];
    for p in [Provider::Codex, Provider::ClaudeCode, Provider::Other] {
        filters.push(Filter {
            provider: Some(p),
            ..Default::default()
        });
    }
    for s in store.sessions(&Filter::default()).unwrap() {
        filters.push(Filter {
            session_id: Some(s.session_id.clone()),
            ..Default::default()
        });
        // Session summaries use the same aggregate.
        let f = Filter {
            session_id: Some(s.session_id.clone()),
            ..Default::default()
        };
        let mut by_provider = token_autopsy_air::UsageTotals::default();
        for u in store
            .usage_rows(&f)
            .unwrap()
            .iter()
            .filter(|u| u.provider.as_str() == s.provider)
        {
            by_provider.add(u);
        }
        assert_eq!(s.usage, by_provider, "session {}", s.session_id);
    }
    filters.push(Filter {
        since: Some("2026-11-03".into()),
        until: Some("2026-11-04".into()),
        ..Default::default()
    });
    for f in &filters {
        assert_eq!(
            store.usage_totals(f).unwrap(),
            store.usage_totals_by_rows(f).unwrap(),
            "{f:?}"
        );
    }
}

#[test]
fn projects_group_sessions_by_salted_cwd_and_filter_and_purge() {
    use token_autopsy_store::purge::PurgeScope;
    let mut store = Store::open_in_memory().unwrap();
    // waste.jsonl: every record has cwd "/work/repo" (one project).
    store
        .ingest_file(Provider::ClaudeCode, &fixture("claude/waste.jsonl"))
        .unwrap();
    store
        .ingest_file(Provider::Codex, &fixture("codex/normal.jsonl"))
        .unwrap();
    let projects = store.projects(None).unwrap();
    let known: Vec<_> = projects.iter().filter(|p| p.project_id.is_some()).collect();
    assert!(!known.is_empty());
    let pid = known
        .iter()
        .find(|p| p.sessions == 3)
        .expect("the three waste sessions share one project")
        .project_id
        .clone()
        .unwrap();
    // The ID is a fingerprint, not the path.
    assert!(!pid.contains("work") && !pid.contains('/'));
    let f = Filter {
        project: Some(pid.clone()),
        ..Default::default()
    };
    let in_project = store.usage_totals(&f).unwrap();
    let claude = store
        .usage_totals(&Filter {
            provider: Some(Provider::ClaudeCode),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        in_project, claude,
        "the project holds exactly the waste sessions"
    );
    assert_eq!(store.sessions(&f).unwrap().len(), 3);
    assert!(
        store
            .sessions(&f)
            .unwrap()
            .iter()
            .all(|s| s.project_id.as_deref() == Some(pid.as_str()))
    );
    // Project totals agree with the filter.
    let p = projects
        .iter()
        .find(|p| p.project_id.as_deref() == Some(pid.as_str()))
        .unwrap();
    assert_eq!(p.usage, in_project);
    // Purge by project removes exactly that project's rows.
    let scope = PurgeScope {
        project: Some(pid.clone()),
        ..Default::default()
    };
    let plan = store.purge_preview(&scope).unwrap();
    assert_eq!(plan.counts.usage, in_project.requests);
    store.purge(&scope, &plan.confirm_token).unwrap();
    assert_eq!(store.usage_totals(&f).unwrap().requests, 0);
    assert!(
        store
            .usage_totals(&Filter {
                provider: Some(Provider::Codex),
                ..Default::default()
            })
            .unwrap()
            .requests
            > 0
    );
    assert!(
        store
            .purge_preview(&PurgeScope {
                project: Some("../x".into()),
                ..Default::default()
            })
            .is_err()
    );
}

#[test]
fn model_filter_restricts_usage_and_sessions() {
    let mut store = Store::open_in_memory().unwrap();
    store
        .ingest_file(Provider::ClaudeCode, &fixture("claude/normal.jsonl"))
        .unwrap();
    store
        .ingest_file(Provider::Codex, &fixture("codex/normal.jsonl"))
        .unwrap();
    let models = store.models().unwrap();
    assert!(models.len() >= 2, "{models:?}");
    let total: u64 = models.iter().map(|m| m.1).sum();
    let all = store.usage_totals(&Filter::default()).unwrap();
    let unmodelled = store
        .usage_rows(&Filter::default())
        .unwrap()
        .iter()
        .filter(|u| u.model.is_none())
        .count() as u64;
    assert_eq!(total + unmodelled, all.requests);
    let mut sum = token_autopsy_air::UsageTotals::default();
    for (m, n) in &models {
        let f = Filter {
            model: Some(m.clone()),
            ..Default::default()
        };
        let t = store.usage_totals(&f).unwrap();
        assert_eq!(t.requests, *n, "{m}");
        assert_eq!(t, store.usage_totals_by_rows(&f).unwrap(), "{m}");
        sum.merge(&t);
        // Sessions listed under a model all used it.
        for s in store.sessions(&f).unwrap() {
            assert!(s.models.contains(m), "{m}: {:?}", s.models);
        }
    }
    assert_eq!(sum.requests + unmodelled, all.requests);
}

#[test]
fn offsets_are_stored_in_utc_and_filter_by_utc_day() {
    let mut store = Store::open_in_memory().unwrap();
    store
        .ingest_file(Provider::ClaudeCode, &fixture("claude/mixed.jsonl"))
        .unwrap();
    let day = |d: &str| Filter {
        since: Some(d.into()),
        until: Some(d.into()),
        ..Default::default()
    };
    // All three requests are on UTC day 2026-11-05, although one was logged as 11-04 (-05:00).
    assert_eq!(store.usage_totals(&day("2026-11-05")).unwrap().requests, 3);
    assert_eq!(store.usage_totals(&day("2026-11-04")).unwrap().requests, 0);
    for u in store.usage_rows(&Filter::default()).unwrap() {
        assert!(
            u.timestamp_utc.as_deref().unwrap().ends_with('Z'),
            "{:?}",
            u.timestamp_utc
        );
    }
    // Model switch: both models are listed for the session, in first-seen order.
    let s = &store.sessions(&Filter::default()).unwrap()[0];
    assert_eq!(
        s.models,
        vec![
            "claude-synthetic".to_owned(),
            "claude-synthetic-small".to_owned()
        ]
    );
}

#[test]
fn codex_subagent_thread_links_to_its_parent() {
    // Real Codex logs (schema checked 2026-11-28, aggregates only): a
    // subagent thread's session_meta has its own `id` and the parent in
    // `parent_thread_id`.
    let dir = tmpdir("codex-sub");
    let sub = dir.join("sub.jsonl");
    std::fs::write(
        &sub,
        "{\"timestamp\":\"2026-11-01T10:05:00.000Z\",\"type\":\"session_meta\",\"payload\":{\"id\":\"syn-codex-sub-1\",\"session_id\":\"syn-codex-0001\",\"parent_thread_id\":\"syn-codex-0001\",\"thread_source\":\"guardian_review\",\"cli_version\":\"0.0.0-synthetic\"}}\n",
    )
    .unwrap();
    let mut store = Store::open_in_memory().unwrap();
    store
        .ingest_file(Provider::Codex, &fixture("codex/normal.jsonl"))
        .unwrap();
    store.ingest_file(Provider::Codex, &sub).unwrap();
    let all = store.sessions(&Filter::default()).unwrap();
    let s = all
        .iter()
        .find(|s| s.session_id == "syn-codex-sub-1")
        .unwrap();
    assert_eq!(s.parent_session_id.as_deref(), Some("syn-codex-0001"));
    assert!(
        all.iter()
            .any(|p| p.session_id == "syn-codex-0001" && p.parent_session_id.is_none())
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn incomplete_codex_snapshots_survive_import_and_replay() {
    let dir = tmpdir("incomplete-codex");
    let path = dir.join("session.jsonl");
    let mut log = String::from("{\"type\":\"session_meta\",\"payload\":{\"id\":\"synthetic\"}}\n");
    for input in [10, 20] {
        let record = serde_json::json!({
            "type":"event_msg", "payload":{"type":"token_count","info":{
                "total_token_usage":{},
                "last_token_usage":{"input_tokens":input,"cached_input_tokens":0,
                    "cache_write_input_tokens":0,"output_tokens":2,"total_tokens":input+2}
            }}
        });
        log.push_str(&format!("{record}\n"));
    }
    std::fs::write(&path, &log).unwrap();
    let copy = dir.join("copy.jsonl");
    std::fs::write(&copy, &log).unwrap();
    let mut store = Store::open_in_memory().unwrap();
    for file in [&path, &path, &copy] {
        store.ingest_file(Provider::Codex, file).unwrap();
        let totals = store.usage_totals(&Filter::default()).unwrap();
        assert_eq!(totals.requests, 2);
        assert_eq!(totals.total.known, 34);
        assert_eq!(totals.total.unknown_count, 0);
    }
    std::fs::remove_dir_all(dir).unwrap();
}
