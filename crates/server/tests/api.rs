//! API security and consistency tests (in-process, no network).

use std::path::Path;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::Value;
use token_autopsy_air::Provider;
use token_autopsy_analysis::pricing::PriceTable;
use token_autopsy_server::{AppState, router};
use token_autopsy_store::Store;
use tower::ServiceExt;

const TOKEN: &str = "test-token-0123456789";
const PORT: u16 = 47123;

fn app(demo: bool) -> axum::Router {
    let mut store = Store::open_in_memory().unwrap();
    let fx = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/synthetic");
    for (p, f) in [
        (Provider::Codex, "codex/normal.jsonl"),
        (Provider::ClaudeCode, "claude/normal.jsonl"),
        (Provider::ClaudeCode, "claude/waste.jsonl"),
    ] {
        store.ingest_file(p, &fx.join(f)).unwrap();
    }
    router(AppState::new(
        store,
        TOKEN.into(),
        PORT,
        demo,
        PriceTable::builtin(),
        "test",
    ))
}

fn req(method: &str, uri: &str) -> axum::http::request::Builder {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, format!("127.0.0.1:{PORT}"))
        .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
}

async fn send(app: &axum::Router, r: Request<Body>) -> (StatusCode, axum::http::HeaderMap, Value) {
    let res = app.clone().oneshot(r).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let v = serde_json::from_slice(&bytes)
        .unwrap_or(Value::String(String::from_utf8_lossy(&bytes).into()));
    (status, headers, v)
}

async fn get_json(app: &axum::Router, uri: &str) -> Value {
    let (s, _, v) = send(app, req("GET", uri).body(Body::empty()).unwrap()).await;
    assert_eq!(s, StatusCode::OK, "{uri}: {v}");
    v
}

#[tokio::test]
async fn token_is_required_and_checked() {
    let a = app(true);
    let no_token = Request::get("/api/v1/health")
        .header(header::HOST, format!("127.0.0.1:{PORT}"))
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&a, no_token).await.0, StatusCode::UNAUTHORIZED);
    let wrong = Request::get("/api/v1/health")
        .header(header::HOST, format!("127.0.0.1:{PORT}"))
        .header(header::AUTHORIZATION, "Bearer nope")
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&a, wrong).await.0, StatusCode::UNAUTHORIZED);
    // Token in the query string is not accepted.
    let in_query = Request::get(format!("/api/v1/health?token={TOKEN}"))
        .header(header::HOST, format!("127.0.0.1:{PORT}"))
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&a, in_query).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(get_json(&a, "/api/v1/health").await["data"], "DEMO");
}

#[tokio::test]
async fn host_and_origin_checks_block_rebinding_and_cross_site() {
    let a = app(true);
    for host in [
        "evil.example:47123",
        "127.0.0.1:1",
        "localhost",
        "127.0.0.1.nip.io:47123",
    ] {
        let r = req("GET", "/api/v1/health")
            .header(header::HOST, host)
            .body(Body::empty())
            .unwrap();
        // The builder appends a second Host; build a clean request instead.
        let mut r = r;
        r.headers_mut().insert(header::HOST, host.parse().unwrap());
        assert_eq!(send(&a, r).await.0, StatusCode::FORBIDDEN, "{host}");
    }
    let evil = req("GET", "/api/v1/health")
        .header(header::ORIGIN, "https://evil.example")
        .body(Body::empty())
        .unwrap();
    let (s, h, _) = send(&a, evil).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert!(h.get(header::ACCESS_CONTROL_ALLOW_ORIGIN).is_none());
    let same = req("GET", "/api/v1/health")
        .header(header::ORIGIN, format!("http://localhost:{PORT}"))
        .body(Body::empty())
        .unwrap();
    let (s, h, _) = send(&a, same).await;
    assert_eq!(s, StatusCode::OK);
    assert!(
        h.get(header::ACCESS_CONTROL_ALLOW_ORIGIN).is_none(),
        "never any CORS header"
    );
    // Static UI also requires a loopback Host (rebinding protection for the page itself).
    let mut page = Request::get("/").body(Body::empty()).unwrap();
    page.headers_mut()
        .insert(header::HOST, "evil.example".parse().unwrap());
    assert_eq!(send(&a, page).await.0, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn security_headers_on_everything() {
    let a = app(true);
    let (_, h, _) = send(
        &a,
        req("GET", "/api/v1/health").body(Body::empty()).unwrap(),
    )
    .await;
    let csp = h
        .get(header::CONTENT_SECURITY_POLICY)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(
        csp.contains("default-src 'none'")
            && csp.contains("script-src 'self'")
            && csp.contains("frame-ancestors 'none'")
    );
    assert_eq!(h.get(header::X_CONTENT_TYPE_OPTIONS).unwrap(), "nosniff");
    assert_eq!(h.get(header::CACHE_CONTROL).unwrap(), "no-store");
    let page = Request::get("/")
        .header(header::HOST, format!("localhost:{PORT}"))
        .body(Body::empty())
        .unwrap();
    let (s, h, _) = send(&a, page).await;
    assert_eq!(s, StatusCode::OK, "index or the not-built notice");
    assert!(h.get(header::CONTENT_SECURITY_POLICY).is_some());
    let (s, _, _) = send(&a, req("GET", "/api/v1/nope").body(Body::empty()).unwrap()).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn numbers_match_the_golden_totals() {
    let a = app(false);
    let u = get_json(&a, "/api/v1/usage?agent=claude&session=syn-claude-0001").await;
    assert_eq!(u["data"], "local");
    assert_eq!(u["usage"]["total"]["known"], 15885);
    let c = get_json(&a, "/api/v1/usage?agent=codex").await;
    assert_eq!(c["usage"]["total"]["known"], 3850);
    assert_eq!(
        c["cost"]["coverage"], "none",
        "no verified prices for synthetic models"
    );
    let f = get_json(
        &a,
        "/api/v1/flamegraph?session=syn-claude-0001&metric=output",
    )
    .await;
    assert_eq!(f["reconciliation"]["conserved"], true);
    assert_eq!(f["reconciliation"]["tree_known"], 550);
    let d = get_json(&a, "/api/v1/usage?since=2026-11-03&until=2026-11-03").await;
    assert_eq!(d["daily"].as_array().unwrap().len(), 1);
    let (s, _, _) = send(
        &a,
        req("GET", "/api/v1/usage?since=2026-13-40")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _, _) = send(
        &a,
        req("GET", "/api/v1/usage?agent=gemini")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn sessions_events_pagination_and_detail() {
    let a = app(true);
    let s = get_json(&a, "/api/v1/sessions?limit=2").await;
    assert_eq!(s["items"].as_array().unwrap().len(), 2);
    let total = s["total"].as_u64().unwrap();
    assert!(total >= 4);
    let next = s["next_cursor"].as_str().unwrap().to_owned();
    let s2 = get_json(&a, &format!("/api/v1/sessions?limit=2&cursor={next}")).await;
    assert_ne!(s["items"][0]["session_id"], s2["items"][0]["session_id"]);
    let q = get_json(&a, "/api/v1/sessions?q=storm").await;
    assert_eq!(q["total"], 1);
    let d = get_json(&a, "/api/v1/sessions/syn-codex-0001").await;
    assert_eq!(d["session"]["usage"]["total"]["known"], 3850);
    assert_eq!(d["timeline"]["paired_tools"], 2);
    let e = get_json(&a, "/api/v1/sessions/syn-codex-0001/events?limit=5").await;
    assert_eq!(e["items"].as_array().unwrap().len(), 5);
    assert!(
        e["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|x| x.get("payload").is_none()),
        "no raw payload"
    );
    let (st, _, _) = send(
        &a,
        req("GET", "/api/v1/sessions/nope")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let g = get_json(&a, "/api/v1/sessions/mix_oscillation_and_repeat_read/graph").await;
    assert_eq!(g["summary"]["cycles"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn progress_and_prompt_audit_endpoints() {
    let a = app(true);
    let specs = get_json(&a, "/api/v1/progress/specs").await;
    assert_eq!(specs["items"].as_array().unwrap().len(), 0);
    let (s, _, _) = send(
        &a,
        req("GET", "/api/v1/progress/nope@1")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let body = serde_json::json!({ "text": "# R\n- Always run the full test suite before you commit.\n- Always run the full test suite before you commit.\n" });
    let (s, _, v) = send(
        &a,
        req("POST", "/api/v1/prompt/audit")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["audit"]["removable_lines"], serde_json::json!([3]));
    assert_eq!(v["compacted_preview"].as_str().unwrap().lines().count(), 2);
    // The endpoint takes text only; a path is just text, never opened.
    let path = serde_json::json!({ "text": "C:\\Windows\\win.ini" });
    let (s, _, v) = send(
        &a,
        req("POST", "/api/v1/prompt/audit")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(path.to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["audit"]["lines"], 1);
}

#[tokio::test]
async fn findings_labels_explain_and_scan() {
    let a = app(true);
    let f = get_json(&a, "/api/v1/findings?min_confidence=high").await;
    let items = f["items"].as_array().unwrap();
    assert_eq!(items.len(), 5);
    let id = items[0]["finding_id"].as_str().unwrap().to_owned();
    let body = |l: &str| Body::from(format!("{{\"label\":\"{l}\"}}"));
    let post = |uri: &str, b: Body| {
        req("POST", uri)
            .header(header::CONTENT_TYPE, "application/json")
            .body(b)
            .unwrap()
    };
    let (s, _, v) = send(
        &a,
        post(&format!("/api/v1/findings/{id}/feedback"), body("accept")),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let f2 = get_json(&a, "/api/v1/findings?min_confidence=high").await;
    assert!(
        f2["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["finding_id"] == id && x["feedback"] == "accept")
    );
    assert_eq!(
        send(
            &a,
            post(&format!("/api/v1/findings/{id}/feedback"), body("maybe"))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        send(&a, post("/api/v1/findings/0000/feedback", body("accept")))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    // A form-encoded cross-site POST is rejected (no JSON, no token anyway).
    let form = Request::post(format!("/api/v1/findings/{id}/feedback"))
        .header(header::HOST, format!("127.0.0.1:{PORT}"))
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from("label=accept"))
        .unwrap();
    assert_eq!(send(&a, form).await.0, StatusCode::UNAUTHORIZED);
    // GET on a write endpoint is not allowed.
    assert_eq!(
        send(&a, req("GET", "/api/v1/scan").body(Body::empty()).unwrap())
            .await
            .0,
        StatusCode::METHOD_NOT_ALLOWED
    );
    // Demo data cannot be rescanned.
    assert_eq!(
        send(&a, req("POST", "/api/v1/scan").body(Body::empty()).unwrap())
            .await
            .0,
        StatusCode::CONFLICT
    );
    let e = get_json(&a, &format!("/api/v1/findings/{id}/explain")).await;
    assert!(!e["events"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn experiments_are_listed_and_compared() {
    use std::sync::atomic::AtomicBool;
    let store = Store::open_in_memory().unwrap();
    let l = token_autopsy_experiment::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/synthetic/arena/manifest.json"),
    )
    .unwrap();
    let (batch, _) = token_autopsy_experiment::record::run_and_record(
        &store,
        &l,
        &PriceTable::builtin(),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    let cli_view = token_autopsy_experiment::record::compare_refs(&store, None, None).unwrap();
    let a = router(AppState::new(
        store,
        TOKEN.into(),
        PORT,
        true,
        PriceTable::builtin(),
        "test",
    ));
    let list = get_json(&a, "/api/v1/experiments").await;
    assert_eq!(list["items"][0]["batch_id"], batch.as_str());
    assert_eq!(list["items"][0]["runs"], 24);
    let d = get_json(&a, &format!("/api/v1/experiments/{batch}")).await;
    assert_eq!(d["runs"].as_array().unwrap().len(), 24);
    assert_eq!(d["comparisons"][0]["verdict"], "observed_trend");
    // Same numbers as the CLI/library view.
    assert_eq!(
        d["comparisons"][0]["median_tokens_delta"],
        serde_json::json!(cli_view.median_tokens_delta)
    );
    let c = get_json(
        &a,
        &format!("/api/v1/experiments/compare?a={batch}:A&b={batch}:B"),
    )
    .await;
    assert_eq!(c["delta_ci95"], serde_json::json!(cli_view.delta_ci95));
    let (s, _, _) = send(
        &a,
        req("GET", "/api/v1/experiments/nope")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // There is no endpoint that starts runs or reads a manifest by path.
    let (s, _, _) = send(
        &a,
        req("POST", "/api/v1/experiments")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(s, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn registered_manifest_preview_replay_and_session_import() {
    use std::sync::atomic::AtomicBool;
    let mut store = Store::open_in_memory().unwrap();
    let fx = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/synthetic/arena");
    let l = token_autopsy_experiment::load(&fx.join("manifest.json")).unwrap();
    token_autopsy_experiment::record::run_and_record(
        &store,
        &l,
        &PriceTable::builtin(),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    // Two sessions the user "ran by hand" are already scanned.
    store
        .ingest_file(Provider::ClaudeCode, &fx.join("traces/A-01.jsonl"))
        .unwrap();
    store
        .ingest_file(Provider::ClaudeCode, &fx.join("traces/B-01.jsonl"))
        .unwrap();
    let a = router(AppState::new(
        store,
        TOKEN.into(),
        PORT,
        false,
        PriceTable::builtin(),
        "test",
    ));

    let m = get_json(&a, "/api/v1/experiments/manifests").await;
    let item = &m["items"][0];
    let id = item["manifest_id"].as_str().unwrap().to_owned();
    assert_eq!(item["runs_planned"], 24);
    assert_eq!(item["replay_available"], true);
    assert!(
        !m.to_string().contains("manifest.json"),
        "no local path is sent"
    );

    let post = |uri: String, body: &str| {
        req("POST", &uri)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ORIGIN, format!("http://127.0.0.1:{PORT}"))
            .body(Body::from(body.to_owned()))
            .unwrap()
    };
    let (s, _, v) = send(
        &a,
        post(format!("/api/v1/experiments/manifests/{id}/replay"), "{}"),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["runs"], 24);

    let body = r#"{"runs":[{"arm_id":"A","session_id":"arena-A-01"},{"arm_id":"B","session_id":"arena-B-01"}]}"#;
    let (s, _, v) = send(
        &a,
        post(format!("/api/v1/experiments/manifests/{id}/import"), body),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["runs"], 24, "2 imported + 22 planned-but-missing");
    assert_eq!(v["registered_before_runs"], false);

    // File paths are refused; unknown sessions and manifests are errors.
    let (s, _, _) = send(
        &a,
        post(
            format!("/api/v1/experiments/manifests/{id}/import"),
            r#"{"runs":[{"arm_id":"A","trace":"traces/A-01.jsonl"}]}"#,
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _, _) = send(
        &a,
        post(
            format!("/api/v1/experiments/manifests/{id}/import"),
            r#"{"runs":[{"arm_id":"A","session_id":"nope"}]}"#,
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _, _) = send(
        &a,
        post("/api/v1/experiments/manifests/nope/replay".into(), "{}"),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // Batch detail does not leak the manifest path either.
    let list = get_json(&a, "/api/v1/experiments").await;
    let b = list["items"][0]["batch_id"].as_str().unwrap().to_owned();
    let d = get_json(&a, &format!("/api/v1/experiments/{b}")).await;
    assert!(d["manifest"].get("path").is_none());
}

#[tokio::test]
async fn optimizer_plans_and_previews_pasted_text_only() {
    let a = app(true);
    let doc = "# Rules\n- Keep commits small and focused.\n- Never commit secrets or credentials.\n- Keep commits small and focused.\n- Never commit secrets or credentials.\n";
    let post = |uri: &str, body: serde_json::Value| {
        req("POST", uri)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    let (s, _, v) = send(
        &a,
        post("/api/v1/optimize/plan", serde_json::json!({"text": doc})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let cands = v["candidates"].as_array().unwrap();
    let dedup = cands
        .iter()
        .find(|c| c["strategy"] == "remove_exact_duplicates")
        .unwrap();
    let id = dedup["patch_id"].as_str().unwrap();
    assert!(
        cands.iter().any(|c| c["rule_ids"][0] == "R01"),
        "fixture sessions have R01 findings"
    );
    assert_eq!(v["verification"][id]["status"], "not tested");
    let (s, _, p) = send(
        &a,
        post(
            "/api/v1/optimize/preview",
            serde_json::json!({"text": doc, "patch_ids": [id]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    let text = p["text"].as_str().unwrap();
    assert_eq!(text.matches("Keep commits small").count(), 1);
    assert_eq!(
        text.matches("Never commit secrets").count(),
        2,
        "protected lines kept"
    );
    let (s, _, _) = send(
        &a,
        post(
            "/api/v1/optimize/preview",
            serde_json::json!({"text": doc, "patch_ids": ["nope"]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let pareto = get_json(&a, "/api/v1/experiments/pareto").await;
    assert!(pareto["items"].as_array().unwrap().is_empty());
}

/// Reads SSE frames until `pred` matches the text read so far, or times out.
async fn read_sse_until(body: Body, pred: impl Fn(&str) -> bool) -> String {
    let mut body = body;
    let mut text = String::new();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
    while !pred(&text) {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(left, body.frame()).await {
            Ok(Some(Ok(f))) => {
                if let Some(d) = f.data_ref() {
                    text.push_str(&String::from_utf8_lossy(d));
                }
            }
            _ => panic!("stream ended or timed out; got:\n{text}"),
        }
    }
    text
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn watch_is_off_by_default_streams_ticks_and_stops() {
    let dir = std::env::temp_dir().join(format!("token-autopsy-api-watch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_in_memory().unwrap();
    store
        .authorize_root(Provider::ClaudeCode, &dir.canonicalize().unwrap())
        .unwrap();
    let a = router(
        AppState::new(
            store,
            TOKEN.into(),
            PORT,
            false,
            PriceTable::builtin(),
            "test",
        )
        .with_watch_interval(500),
    );

    let st = get_json(&a, "/api/v1/watch").await;
    assert_eq!(st["watching"], false);
    assert_eq!(st["available"], true);

    // The stream needs the token like every other endpoint.
    let r = Request::builder()
        .uri("/api/v1/stream")
        .header(header::HOST, format!("127.0.0.1:{PORT}"))
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        a.clone().oneshot(r).await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );

    let res = a
        .clone()
        .oneshot(req("GET", "/api/v1/stream").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(
        res.headers()[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/event-stream")
    );
    let body = res.into_body();

    let on = Request::builder()
        .method("POST")
        .uri("/api/v1/watch")
        .header(header::HOST, format!("127.0.0.1:{PORT}"))
        .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(r#"{"watching":true}"#))
        .unwrap();
    let (s, _, v) = send(&a, on).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["watching"], true);

    // A session log appears in the allowed folder.
    let fx = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/synthetic");
    // Written under another name, then renamed, so no poll sees half a file.
    std::fs::copy(fx.join("claude/waste.jsonl"), dir.join("s.tmp")).unwrap();
    std::fs::rename(dir.join("s.tmp"), dir.join("s.jsonl")).unwrap();
    let text = read_sse_until(body, |t| t.contains("event: tick")).await;
    assert!(text.contains("event: hello"), "{text}");
    let tick = text
        .split("\n\n")
        .find(|b| b.contains("event: tick"))
        .unwrap();
    let data = tick.lines().find_map(|l| l.strip_prefix("data: ")).unwrap();
    let v: Value = serde_json::from_str(data).unwrap();
    assert!(v["new_requests"].as_u64().unwrap() > 0, "{v}");
    assert!(!v["sessions"].as_array().unwrap().is_empty(), "{v}");
    // The waste fixture triggers non-blocking rule hints (rule IDs only).
    assert!(!v["alerts"].as_array().unwrap().is_empty(), "{v}");
    assert!(
        !data.contains("cargo test") && !data.contains("\"text\""),
        "no log content: {data}"
    );

    // A reconnecting client gets the missed events from Last-Event-ID.
    let res = a
        .clone()
        .oneshot(
            req("GET", "/api/v1/stream")
                .header("last-event-id", "0")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let text = read_sse_until(res.into_body(), |t| t.contains("event: tick")).await;
    assert!(text.contains("id: "), "{text}");

    let off = Request::builder()
        .method("POST")
        .uri("/api/v1/watch")
        .header(header::HOST, format!("127.0.0.1:{PORT}"))
        .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(r#"{"watching":false}"#))
        .unwrap();
    let (_, _, v) = send(&a, off).await;
    assert_eq!(v["watching"], false);
    let st = get_json(&a, "/api/v1/watch").await;
    assert!(!st["recent"].as_array().unwrap().is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn demo_cannot_be_watched() {
    let a = app(true);
    let on = Request::builder()
        .method("POST")
        .uri("/api/v1/watch")
        .header(header::HOST, format!("127.0.0.1:{PORT}"))
        .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(r#"{"watching":true}"#))
        .unwrap();
    let (s, _, _) = send(&a, on).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(get_json(&a, "/api/v1/watch").await["available"], false);
}

async fn get_raw(app: &axum::Router, uri: &str) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let res = app
        .clone()
        .oneshot(req("GET", uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let (s, h) = (res.status(), res.headers().clone());
    (
        s,
        h,
        res.into_body().collect().await.unwrap().to_bytes().to_vec(),
    )
}

#[tokio::test]
async fn wrapped_and_reports_are_aggregates_and_agree_with_usage() {
    let a = app(false);
    let usage = get_json(&a, "/api/v1/usage").await;
    let w = get_json(&a, "/api/v1/wrapped?period=all").await;
    assert_eq!(w["schema"], "token-autopsy-wrapped/1");
    assert_eq!(
        w["usage"]["total"], usage["usage"]["total"],
        "same totals as /usage"
    );
    assert_eq!(w["usage"]["requests"], usage["usage"]["requests"]);
    let findings = get_json(&a, "/api/v1/findings").await;
    assert_eq!(w["findings"], findings["items"].as_array().unwrap().len());
    let text = w.to_string();
    for sid in ["syn-claude-0001", "syn-codex"] {
        assert!(!text.contains(sid), "no session IDs in wrapped: {sid}");
    }

    let (s, h, svg) = get_raw(&a, "/api/v1/wrapped?period=all&format=svg").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(h[header::CONTENT_TYPE], "image/svg+xml");
    let svg = String::from_utf8(svg).unwrap();
    assert!(svg.starts_with("<svg") && !svg.contains("<script"));

    let (s, h, png) = get_raw(&a, "/api/v1/wrapped?period=all&format=png").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(h[header::CONTENT_TYPE], "image/png");
    assert!(
        h[header::CONTENT_DISPOSITION]
            .to_str()
            .unwrap()
            .starts_with("attachment")
    );
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(&png[16..24], &[0, 0, 4, 176, 0, 0, 2, 118], "1200x630");

    // A week with no data is empty, not an error; bad input is a 400.
    let empty = get_json(&a, "/api/v1/wrapped?period=week&date=2001-01-01").await;
    assert_eq!(empty["usage"]["requests"], 0);
    assert_eq!(empty["daily"].as_array().unwrap().len(), 7);
    let (s, _, _) = get_raw(&a, "/api/v1/wrapped?period=year").await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // Reports: always redacted, formula-safe CSV.
    let (s, h, csv) = get_raw(&a, "/api/v1/reports?format=csv").await;
    assert_eq!(s, StatusCode::OK);
    assert!(
        h[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/csv")
    );
    let csv = String::from_utf8(csv).unwrap();
    assert!(
        csv.contains("session-1,") && !csv.contains("syn-claude-0001"),
        "{csv}"
    );
    let rows: u64 = csv
        .lines()
        .skip(2)
        .map(|l| l.split(',').nth(3).unwrap().parse::<u64>().unwrap())
        .sum();
    assert_eq!(
        rows,
        usage["usage"]["total"]["known"].as_u64().unwrap(),
        "CSV sums to /usage"
    );
    let (s, _, html) = get_raw(&a, "/api/v1/reports?format=html").await;
    assert_eq!(s, StatusCode::OK);
    assert!(!String::from_utf8(html).unwrap().contains("<script"));
    let (s, _, _) = get_raw(
        &a,
        "/api/v1/reports?format=csv&since=2001-01-01&until=2001-01-02",
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

async fn send_json(app: &axum::Router, method: &str, uri: &str, body: &str) -> (StatusCode, Value) {
    let r = req(method, uri)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_owned()))
        .unwrap();
    let (s, _, v) = send(app, r).await;
    (s, v)
}

#[tokio::test]
async fn settings_purge_and_rebuild_need_preview_and_refuse_demo() {
    let dir = std::env::temp_dir().join(format!("token-autopsy-api-purge-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let fx = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/synthetic");
    std::fs::copy(fx.join("claude/normal.jsonl"), dir.join("a.jsonl")).unwrap();
    let mut store = Store::open_in_memory().unwrap();
    store
        .authorize_root(Provider::ClaudeCode, &dir.canonicalize().unwrap())
        .unwrap();
    store
        .ingest_file(Provider::ClaudeCode, &dir.join("a.jsonl"))
        .unwrap();
    let a = router(AppState::new(
        store,
        TOKEN.into(),
        PORT,
        false,
        PriceTable::builtin(),
        "test",
    ));

    let st = get_json(&a, "/api/v1/settings").await;
    assert_eq!(st["retention_days"], Value::Null);
    assert_eq!(st["telemetry"], "off");
    let requests = st["requests"].as_u64().unwrap();
    assert!(requests > 0);

    let (s, _) = send_json(&a, "PUT", "/api/v1/settings", r#"{"retention_days":0}"#).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, v) = send_json(&a, "PUT", "/api/v1/settings", r#"{"retention_days":30000}"#).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["retention_days"], 30000);
    let (_, v) = send_json(&a, "PUT", "/api/v1/settings", r#"{"retention_days":null}"#).await;
    assert_eq!(v["retention_days"], Value::Null);

    // Purge: no token = preview only.
    let (s, v) = send_json(&a, "POST", "/api/v1/data/purge", r#"{"all":true}"#).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["plan"]["counts"]["usage"], requests);
    assert_eq!(
        get_json(&a, "/api/v1/settings").await["requests"],
        requests,
        "preview deletes nothing"
    );
    let (s, _) = send_json(
        &a,
        "POST",
        "/api/v1/data/purge",
        r#"{"all":true,"confirm_token":"bad"}"#,
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, _) = send_json(&a, "POST", "/api/v1/data/purge", r#"{}"#).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let token = v["plan"]["confirm_token"].as_str().unwrap();
    let (s, v) = send_json(
        &a,
        "POST",
        "/api/v1/data/purge",
        &format!(r#"{{"all":true,"confirm_token":"{token}"}}"#),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["deleted"]["usage"], requests);
    assert_eq!(get_json(&a, "/api/v1/settings").await["requests"], 0);
    assert!(dir.join("a.jsonl").is_file(), "log files are never touched");

    // Rebuild: preview, then re-import from the allowed folder.
    let (_, v) = send_json(&a, "POST", "/api/v1/data/rebuild", r#"{}"#).await;
    assert_eq!(v["rebuilt"], false);
    let (s, v) = send_json(&a, "POST", "/api/v1/data/rebuild", r#"{"confirm":true}"#).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(get_json(&a, "/api/v1/settings").await["requests"], requests);

    let demo = app(true);
    for (m, u, b) in [
        ("PUT", "/api/v1/settings", r#"{"retention_days":5}"#),
        ("POST", "/api/v1/data/purge", r#"{"all":true}"#),
        ("POST", "/api/v1/data/rebuild", r#"{"confirm":true}"#),
    ] {
        assert_eq!(
            send_json(&demo, m, u, b).await.0,
            StatusCode::CONFLICT,
            "{u}"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn openapi_document_lists_exactly_the_router_paths() {
    let doc: Value = serde_json::from_str(token_autopsy_server::OPENAPI).unwrap();
    assert_eq!(doc["openapi"], "3.1.0");
    let documented: std::collections::BTreeSet<String> =
        doc["paths"].as_object().unwrap().keys().cloned().collect();
    let src = include_str!("../src/lib.rs");
    let routed: std::collections::BTreeSet<String> = src
        .match_indices(".route(\"")
        .map(|(i, m)| {
            let rest = &src[i + m.len()..];
            rest[..rest.find('"').unwrap()].to_owned()
        })
        .collect();
    assert_eq!(
        documented, routed,
        "openapi.json and the router must list the same paths"
    );
    // Every operation declares the typed error response.
    for (p, ops) in doc["paths"].as_object().unwrap() {
        for (m, op) in ops.as_object().unwrap() {
            assert!(op["responses"]["400"].is_object(), "{m} {p}");
        }
    }
}

#[tokio::test]
async fn openapi_and_projects_are_served() {
    let a = app(false);
    let doc = get_json(&a, "/api/v1/openapi.json").await;
    assert_eq!(doc["info"]["title"], "Token Autopsy local API");
    let p = get_json(&a, "/api/v1/projects").await;
    let items = p["items"].as_array().unwrap();
    assert!(!items.is_empty());
    let sessions: u64 = items.iter().map(|x| x["sessions"].as_u64().unwrap()).sum();
    let all = get_json(&a, "/api/v1/sessions?limit=500").await;
    assert_eq!(
        sessions,
        all["total"].as_u64().unwrap(),
        "every session is in exactly one project row"
    );
    let (s, _, _) = send(
        &a,
        req("GET", "/api/v1/usage?project=..%2Fetc")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn flamegraph_cost_and_time_measures_are_conserved() {
    let a = app(false);
    for (m, unit) in [("cost", "micro_usd"), ("time", "ms"), ("total", "tokens")] {
        let v = get_json(&a, &format!("/api/v1/flamegraph?metric={m}")).await;
        assert_eq!(v["unit"], unit, "{m}");
        assert_eq!(v["reconciliation"]["conserved"], true, "{m}: {v}");
    }
    // Inferred time: the last request of each session is unknown, never 0.
    let v = get_json(&a, "/api/v1/flamegraph?metric=time").await;
    let sessions = get_json(&a, "/api/v1/sessions?limit=500").await["total"]
        .as_u64()
        .unwrap();
    assert!(
        v["reconciliation"]["tree_unknown_requests"]
            .as_u64()
            .unwrap()
            >= sessions
    );
    let (s, _, _) = send(
        &a,
        req("GET", "/api/v1/flamegraph?metric=bogus")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn flamegraph_groups_by_linked_task_and_stays_conserved() {
    let mut store = Store::open_in_memory().unwrap();
    let fx = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/synthetic");
    store
        .ingest_file(Provider::ClaudeCode, &fx.join("claude/normal.jsonl"))
        .unwrap();
    store
        .ingest_file(Provider::Codex, &fx.join("codex/normal.jsonl"))
        .unwrap();
    store
        .link_task("fix-login", Provider::ClaudeCode, "syn-claude-0001")
        .unwrap();
    let a = router(AppState::new(
        store,
        TOKEN.into(),
        PORT,
        false,
        PriceTable::builtin(),
        "test",
    ));
    let v = get_json(&a, "/api/v1/flamegraph?group=task").await;
    assert_eq!(v["reconciliation"]["conserved"], true);
    let tasks: Vec<(String, String)> = v["tree"]["children"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["kind"].as_str().unwrap().to_owned(),
                c["name"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        tasks,
        vec![
            ("task".into(), "(no task)".into()),
            ("task".into(), "fix-login".into())
        ]
    );
    let t = get_json(&a, "/api/v1/tasks").await;
    assert_eq!(t["items"][0]["task_id"], "fix-login");
    let (s, _, _) = send(
        &a,
        req("GET", "/api/v1/flamegraph?group=week")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}
