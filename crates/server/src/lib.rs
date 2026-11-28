//! Local HTTP API (`/api/v1/`) and the embedded Web Studio (AGENTS.md §7, §8).
//!
//! Security model, all enforced here:
//! * binds to 127.0.0.1 only;
//! * a random token is required on every API call (`Authorization: Bearer`);
//!   the UI receives it through the URL fragment, which browsers never send;
//! * the Host header must be the loopback address and port (DNS rebinding);
//! * a cross-site `Origin` is rejected, and no CORS headers are ever sent;
//! * strict CSP, `nosniff`, `no-referrer`, `frame-ancestors 'none'`, and
//!   `Cache-Control: no-store` on API responses;
//! * GET never has side effects; the only writes are a local label and a
//!   rescan of folders the user already authorized.
//!
//! The server runs in exactly one mode, DEMO or local, and every response
//! says which, so demo and real numbers can never be mixed.

pub mod service;

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use agentdoctor_air::Provider;
use agentdoctor_analysis::diagnose::{self, Level};
use agentdoctor_analysis::pricing::{self, PriceTable};
use agentdoctor_analysis::{Metric, build_tree, graph, reconcile};
use agentdoctor_store::{Filter, ImportReport, Store, discover};
use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};

mod ui {
    include!(concat!(env!("OUT_DIR"), "/ui_assets.rs"));
}

pub const API_PREFIX: &str = "/api/v1";

#[derive(Clone)]
pub struct AppState {
    store: Arc<Mutex<Store>>,
    token: Arc<String>,
    port: u16,
    demo: bool,
    prices: Arc<PriceTable>,
    version: &'static str,
}

impl AppState {
    pub fn new(
        store: Store,
        token: String,
        port: u16,
        demo: bool,
        prices: PriceTable,
        version: &'static str,
    ) -> Self {
        AppState {
            store: Arc::new(Mutex::new(store)),
            token: Arc::new(token),
            port,
            demo,
            prices: Arc::new(prices),
            version,
        }
    }
    fn label(&self) -> &'static str {
        if self.demo { "DEMO" } else { "local" }
    }
}

/// 32 random bytes as hex, from OS-seeded hasher keys.
pub fn random_token() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    (0..4u8)
        .map(|i| {
            let mut h = RandomState::new().build_hasher();
            h.write_u8(i);
            h.write_u128(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0),
            );
            format!("{:016x}", h.finish())
        })
        .collect()
}

// ---------- errors ----------

pub struct ApiError(StatusCode, &'static str, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.0,
            Json(json!({ "error": { "code": self.1, "message": self.2 } })),
        )
            .into_response()
    }
}

impl From<Box<dyn std::error::Error + Send + Sync>> for ApiError {
    fn from(e: Box<dyn std::error::Error + Send + Sync>) -> Self {
        ApiError(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string())
    }
}

fn bad(msg: impl Into<String>) -> ApiError {
    ApiError(StatusCode::BAD_REQUEST, "bad_request", msg.into())
}

type ApiResult = Result<Json<Value>, ApiError>;

async fn with_store<T, F>(st: &AppState, f: F) -> Result<T, ApiError>
where
    F: FnOnce(&mut Store) -> service::R<T> + Send + 'static,
    T: Send + 'static,
{
    let store = st.store.clone();
    tokio::task::spawn_blocking(move || {
        let mut guard = store.lock().map_err(|_| "store lock poisoned")?;
        f(&mut guard)
    })
    .await
    .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?
    .map_err(ApiError::from)
}

// ---------- security middleware ----------

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn forbidden(code: &'static str, msg: &str) -> Response {
    ApiError(StatusCode::FORBIDDEN, code, msg.into()).into_response()
}

async fn security(State(st): State<AppState>, req: Request, next: Next) -> Response {
    let headers = req.headers();
    let host_ok = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .is_some_and(|h| {
            [
                format!("127.0.0.1:{}", st.port),
                format!("localhost:{}", st.port),
                format!("[::1]:{}", st.port),
            ]
            .iter()
            .any(|a| a.eq_ignore_ascii_case(h))
        });
    if !host_ok {
        return forbidden(
            "bad_host",
            "unexpected Host header (only loopback is served)",
        );
    }
    if let Some(origin) = headers.get(header::ORIGIN) {
        let o = origin.to_str().unwrap_or("");
        let ok = [
            format!("http://127.0.0.1:{}", st.port),
            format!("http://localhost:{}", st.port),
        ]
        .iter()
        .any(|a| a.eq_ignore_ascii_case(o));
        if !ok {
            return forbidden("bad_origin", "cross-origin requests are not allowed");
        }
    }
    let is_api = req.uri().path().starts_with(API_PREFIX);
    if is_api {
        let token_ok = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .is_some_and(|t| ct_eq(t.as_bytes(), st.token.as_bytes()));
        if !token_ok {
            return ApiError(
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "missing or wrong access token".into(),
            )
            .into_response();
        }
    }
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; \
             connect-src 'self'; font-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        ),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    if is_api {
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    res
}

// ---------- query parsing ----------

#[derive(Debug, Default, Deserialize)]
pub struct Q {
    agent: Option<String>,
    session: Option<String>,
    since: Option<String>,
    until: Option<String>,
    metric: Option<String>,
    min_confidence: Option<String>,
    rule: Option<String>,
    q: Option<String>,
    limit: Option<usize>,
    cursor: Option<String>,
}

fn day(s: &Option<String>) -> Result<Option<String>, ApiError> {
    match s.as_deref() {
        None | Some("") => Ok(None),
        Some(d)
            if d.len() == 10
                && agentdoctor_air::parse_rfc3339_ms(&format!("{d}T00:00:00Z")).is_some() =>
        {
            Ok(Some(d.to_owned()))
        }
        Some(d) => Err(bad(format!("invalid date {d:?}, expected YYYY-MM-DD"))),
    }
}

fn filter(q: &Q) -> Result<Filter, ApiError> {
    let provider = match q.agent.as_deref() {
        None | Some("") | Some("all") => None,
        Some("codex") => Some(Provider::Codex),
        Some("claude") | Some("claude_code") => Some(Provider::ClaudeCode),
        Some(o) => return Err(bad(format!("unknown agent {o:?}"))),
    };
    Ok(Filter {
        provider,
        session_id: q.session.clone().filter(|s| !s.is_empty()),
        since: day(&q.since)?,
        until: day(&q.until)?,
    })
}

fn page(q: &Q) -> Result<(usize, usize), ApiError> {
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    let offset = match q.cursor.as_deref() {
        None | Some("") => 0,
        Some(c) => c.parse::<usize>().map_err(|_| bad("invalid cursor"))?,
    };
    Ok((offset, limit))
}

fn next_cursor(offset: usize, limit: usize, total: usize) -> Value {
    if offset + limit < total {
        json!((offset + limit).to_string())
    } else {
        Value::Null
    }
}

fn metric(q: &Q) -> Result<Metric, ApiError> {
    Ok(match q.metric.as_deref().unwrap_or("total") {
        "total" => Metric::Total,
        "input" => Metric::InputTotal,
        "input_uncached" => Metric::InputUncached,
        "cache_read" => Metric::CacheRead,
        "cache_write" => Metric::CacheWrite,
        "output" => Metric::Output,
        m => return Err(bad(format!("unknown metric {m:?}"))),
    })
}

fn level(s: Option<&str>) -> Result<Level, ApiError> {
    Ok(match s.unwrap_or("low") {
        "low" => Level::Low,
        "medium" => Level::Medium,
        "high" => Level::High,
        o => return Err(bad(format!("unknown confidence {o:?}"))),
    })
}

// ---------- handlers ----------

async fn health(State(st): State<AppState>) -> ApiResult {
    let schema = with_store(&st, |s| Ok(s.schema_version()?)).await?;
    Ok(Json(
        json!({ "ok": true, "version": st.version, "data": st.label(), "db_schema_version": schema }),
    ))
}

async fn capabilities(State(st): State<AppState>) -> ApiResult {
    let label = st.label();
    let version = st.version;
    let demo = st.demo;
    let v = with_store(&st, move |s| {
        let d = s.import_diagnostics()?;
        let roots: Vec<Value> = s
            .authorized_roots()?
            .into_iter()
            .map(|(p, r)| json!({ "provider": p, "path": if demo { "(demo)".to_owned() } else { r } }))
            .collect();
        Ok(json!({
            "data": label,
            "version": version,
            "air_schema": agentdoctor_air::SCHEMA_VERSION,
            "adapters": { "codex": agentdoctor_adapters::codex::VERSION, "claude_code": agentdoctor_adapters::claude::VERSION },
            "rule_version": diagnose::RULE_VERSION,
            "capabilities": service::capabilities(),
            "db_schema_version": s.schema_version()?,
            "sources": s.source_count()?,
            "authorized_roots": roots,
            "import_diagnostics": d,
            "network": "none (no telemetry, no outbound requests)",
        }))
    })
    .await?;
    Ok(Json(v))
}

async fn sessions(State(st): State<AppState>, Query(q): Query<Q>) -> ApiResult {
    let f = filter(&q)?;
    let (offset, limit) = page(&q)?;
    let needle = q.q.clone().unwrap_or_default().to_lowercase();
    let label = st.label();
    let v = with_store(&st, move |s| {
        let mut list = s.sessions(&f)?;
        if !needle.is_empty() {
            list.retain(|x| {
                x.session_id.to_lowercase().contains(&needle) || x.models.iter().any(|m| m.to_lowercase().contains(&needle))
            });
        }
        let total = list.len();
        let items: Vec<_> = list.into_iter().skip(offset).take(limit).collect();
        Ok(json!({ "data": label, "total": total, "items": items, "next_cursor": next_cursor(offset, limit, total) }))
    })
    .await?;
    Ok(Json(v))
}

async fn session_detail(State(st): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let label = st.label();
    let v = with_store(&st, move |s| {
        let f = Filter {
            session_id: Some(id.clone()),
            ..Default::default()
        };
        let summary = s.sessions(&f)?.into_iter().next();
        let Some(summary) = summary else {
            return Err(format!("no session {id}").into());
        };
        let tl = service::session_timelines(s, &f, 5 * 60_000)?
            .into_iter()
            .next()
            .map(|t| t.2);
        Ok(json!({ "data": label, "session": summary, "timeline": tl }))
    })
    .await
    .map_err(|e| {
        if e.2.starts_with("no session") {
            ApiError(StatusCode::NOT_FOUND, "not_found", e.2)
        } else {
            e
        }
    })?;
    Ok(Json(v))
}

async fn session_events(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<Q>,
) -> ApiResult {
    let (offset, limit) = page(&q)?;
    let label = st.label();
    let v = with_store(&st, move |s| {
        let events = s.events(&Filter { session_id: Some(id), ..Default::default() })?;
        let total = events.len();
        let items: Vec<Value> = events
            .into_iter()
            .skip(offset)
            .take(limit)
            .map(|e| {
                let p = &e.payload;
                json!({
                    "event_id": e.event_id, "type": e.event_type, "time": e.timestamp_utc,
                    "tool_call_id": e.tool_call_id, "request_id": e.request_id,
                    "tool_name": p.get("tool_name"), "tool_class": p.get("tool_class"),
                    "is_error": p.get("is_error"), "error_class": p.get("error_class"),
                    "exit_code": p.get("exit_code"), "model": p.get("model"),
                })
            })
            .collect();
        Ok(json!({ "data": label, "total": total, "items": items, "next_cursor": next_cursor(offset, limit, total) }))
    })
    .await?;
    Ok(Json(v))
}

async fn usage(State(st): State<AppState>, Query(q): Query<Q>) -> ApiResult {
    let f = filter(&q)?;
    let label = st.label();
    let prices = st.prices.clone();
    let v = with_store(&st, move |s| {
        let rows = s.usage_rows(&f)?;
        let mut totals = agentdoctor_air::UsageTotals::default();
        for u in &rows {
            totals.add(u);
        }
        let cost = pricing::summarize(&prices, &rows);
        Ok(json!({ "data": label, "usage": totals, "cost": cost, "daily": service::daily_usage(s, &f)? }))
    })
    .await?;
    Ok(Json(v))
}

async fn flamegraph(State(st): State<AppState>, Query(q): Query<Q>) -> ApiResult {
    let f = filter(&q)?;
    let m = metric(&q)?;
    let label = st.label();
    let v = with_store(&st, move |s| {
        let rows = s.usage_rows(&f)?;
        let root = f.session_id.as_deref().map_or("all sessions".to_owned(), |x| format!("session {x}"));
        let tree = build_tree(&rows, m, &root);
        let rec = reconcile(&tree, &rows, m);
        if !rec.conserved {
            return Err("attribution not conserved".into());
        }
        Ok(json!({ "data": label, "metric": m, "metric_label": m.label(), "reconciliation": rec, "tree": tree }))
    })
    .await?;
    Ok(Json(v))
}

async fn session_graph(State(st): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let label = st.label();
    let v = with_store(&st, move |s| {
        let groups = service::session_events(
            s,
            &Filter {
                session_id: Some(id),
                ..Default::default()
            },
        )?;
        let events = groups.into_values().next().unwrap_or_default();
        let mut v = graph::build(&events).to_json();
        v["data"] = json!(label);
        Ok(v)
    })
    .await?;
    Ok(Json(v))
}

async fn findings(State(st): State<AppState>, Query(q): Query<Q>) -> ApiResult {
    let f = filter(&q)?;
    let min = level(q.min_confidence.as_deref())?;
    let rule = q.rule.clone().filter(|r| !r.is_empty());
    let label = st.label();
    let v = with_store(&st, move |s| {
        let (mut all, bytes) = service::run_diagnosis(s, &f)?;
        all.retain(|x| x.confidence_level >= min && rule.as_deref().is_none_or(|r| x.rule_id.eq_ignore_ascii_case(r)));
        let fb = s.feedback()?;
        let summary = diagnose::summarize(&all, &bytes);
        let items: Vec<Value> = all
            .iter()
            .map(|x| {
                let mut v = serde_json::to_value(x).unwrap_or_default();
                v["feedback"] = fb.get(&x.finding_id).map_or(Value::Null, |l| json!(l));
                v
            })
            .collect();
        Ok(json!({ "data": label, "rule_version": diagnose::RULE_VERSION, "summary": summary, "items": items }))
    })
    .await?;
    Ok(Json(v))
}

async fn explain(State(st): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let label = st.label();
    let v = with_store(&st, move |s| {
        let e = service::explain(s, &Filter::default(), &id)?;
        let mut v = serde_json::to_value(e)?;
        v["data"] = json!(label);
        v["notice"] = json!("Read now from your local log files; shown here only, never stored.");
        Ok(v)
    })
    .await
    .map_err(|e| {
        if e.2.starts_with("no finding") {
            ApiError(StatusCode::NOT_FOUND, "not_found", e.2)
        } else {
            e
        }
    })?;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct FeedbackBody {
    label: String,
}

async fn feedback(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<FeedbackBody>,
) -> ApiResult {
    if !matches!(b.label.as_str(), "accept" | "reject" | "ignore") {
        return Err(bad("label must be accept, reject or ignore"));
    }
    let label = st.label();
    let v = with_store(&st, move |s| {
        let (all, _) = service::run_diagnosis(s, &Filter::default())?;
        let Some(x) = all.iter().find(|x| x.finding_id == id) else {
            return Err(format!("no finding {id}").into());
        };
        s.set_feedback(&id, &b.label, x.rule_id)?;
        Ok(json!({ "data": label, "finding_id": id, "label": b.label, "stored": "local database only" }))
    })
    .await
    .map_err(|e| if e.2.starts_with("no finding") { ApiError(StatusCode::NOT_FOUND, "not_found", e.2) } else { e })?;
    Ok(Json(v))
}

async fn rescan(State(st): State<AppState>) -> ApiResult {
    if st.demo {
        return Err(ApiError(
            StatusCode::CONFLICT,
            "demo_mode",
            "demo data cannot be rescanned".into(),
        ));
    }
    let v = with_store(&st, |s| {
        // Only folders the user already authorized from the CLI.
        let mut total = ImportReport::default();
        let mut failures = 0;
        let mut files = 0;
        for (prov, root) in s.authorized_roots()? {
            let provider = Provider::parse(&prov);
            for f in discover(std::path::Path::new(&root))? {
                files += 1;
                match s.ingest_file(provider, &f) {
                    Ok(r) => total.merge(&r),
                    Err(_) => failures += 1,
                }
            }
        }
        Ok(json!({ "data": "local", "files": files, "failures": failures, "report": total }))
    })
    .await?;
    Ok(Json(v))
}

async fn progress_specs(State(st): State<AppState>) -> ApiResult {
    let label = st.label();
    let v = with_store(&st, move |s| {
        let items: Vec<Value> = s
            .specs()?
            .into_iter()
            .map(|(id, task, version, _)| json!({ "spec_id": id, "task_id": task, "version": version }))
            .collect();
        Ok(json!({ "data": label, "items": items }))
    })
    .await?;
    Ok(Json(v))
}

async fn progress(
    State(st): State<AppState>,
    Path(spec): Path<String>,
    Query(q): Query<Q>,
) -> ApiResult {
    let label = st.label();
    let session = q.session.clone().filter(|s| !s.is_empty());
    let v = with_store(&st, move |s| {
        let mut v = service::progress_report(s, &spec, session.as_deref())?;
        v["data"] = json!(label);
        Ok(v)
    })
    .await
    .map_err(|e| {
        if e.2.starts_with("no acceptance spec") || e.2.starts_with("no events") {
            ApiError(StatusCode::NOT_FOUND, "not_found", e.2)
        } else {
            e
        }
    })?;
    Ok(Json(v))
}

// ---------- experiments (read-only: runs are started from the CLI) ----------

fn not_found_if(e: ApiError, prefixes: &[&str]) -> ApiError {
    if prefixes.iter().any(|p| e.2.starts_with(p)) {
        ApiError(StatusCode::NOT_FOUND, "not_found", e.2)
    } else {
        e
    }
}

async fn experiments(State(st): State<AppState>) -> ApiResult {
    let label = st.label();
    let v = with_store(&st, move |s| {
        Ok(json!({ "data": label, "items": s.batches()? }))
    })
    .await?;
    Ok(Json(v))
}

async fn experiment_detail(State(st): State<AppState>, Path(id): Path<String>) -> ApiResult {
    use agentdoctor_experiment::record::{compare_refs, load_batch};
    let label = st.label();
    let v = with_store(&st, move |s| {
        let b = load_batch(s, &id)?;
        let base = b.manifest.baseline_arm().arm_id.clone();
        let comparisons: Vec<Value> = b
            .manifest
            .arms
            .iter()
            .filter(|a| a.arm_id != base)
            .map(|a| {
                compare_refs(
                    s,
                    Some(&format!("{id}:{base}")),
                    Some(&format!("{id}:{}", a.arm_id)),
                )
                .map(|c| json!(c))
                .unwrap_or_else(|e| json!({ "error": e }))
            })
            .collect();
        Ok(json!({
            "data": label,
            "batch_id": b.batch_id,
            "runner": b.runner,
            "manifest": b.record,
            "runs": b.runs,
            "comparisons": comparisons,
        }))
    })
    .await
    .map_err(|e| not_found_if(e, &["no experiment batch"]))?;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct CompareQ {
    a: String,
    b: String,
}

async fn experiment_compare(State(st): State<AppState>, Query(q): Query<CompareQ>) -> ApiResult {
    if q.a.len() > 300 || q.b.len() > 300 {
        return Err(bad("arm reference too long"));
    }
    let label = st.label();
    let v = with_store(&st, move |s| {
        let c = agentdoctor_experiment::record::compare_refs(s, Some(&q.a), Some(&q.b))?;
        let mut v = json!(c);
        v["data"] = json!(label);
        Ok(v)
    })
    .await
    .map_err(|e| not_found_if(e, &["no experiment batch", "batch "]))?;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct AuditBody {
    text: String,
}

/// Audits pasted text only. The API never opens files by path.
async fn prompt_audit(State(st): State<AppState>, Json(b): Json<AuditBody>) -> ApiResult {
    use agentdoctor_analysis::prompt;
    if b.text.len() > prompt::MAX_BYTES {
        return Err(bad(format!("text larger than {} bytes", prompt::MAX_BYTES)));
    }
    let text = b.text;
    let a = tokio::task::spawn_blocking(move || {
        let a = prompt::audit(&text);
        let preview = prompt::compacted(&text, &a.removable_lines);
        (a, preview)
    })
    .await
    .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?;
    Ok(Json(
        json!({ "data": st.label(), "audit": a.0, "compacted_preview": a.1 }),
    ))
}

// ---------- static UI ----------

fn content_type(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "json" => "application/json",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

const NOT_BUILT: &str = "<!doctype html><meta charset=utf-8><title>agentdoctor</title>\
<p>The Web Studio was not built into this binary. Run <code>pnpm install &amp;&amp; pnpm build</code> in apps/web, \
then rebuild. The API under /api/v1 works without it.</p>";

async fn static_ui(req: Request) -> Response {
    let path = req.uri().path().trim_start_matches('/');
    if path.starts_with("api/") {
        return ApiError(
            StatusCode::NOT_FOUND,
            "not_found",
            "no such endpoint".into(),
        )
        .into_response();
    }
    let want = if path.is_empty() { "index.html" } else { path };
    let found = ui::ASSETS.iter().find(|(p, _)| *p == want).or_else(|| {
        // SPA fallback for client-side routes (no file extension).
        (!want.contains('.'))
            .then(|| ui::ASSETS.iter().find(|(p, _)| *p == "index.html"))
            .flatten()
    });
    match found {
        Some((p, bytes)) => {
            let mut h = HeaderMap::new();
            h.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static(content_type(p)),
            );
            if p.starts_with("assets/") {
                h.insert(
                    header::CACHE_CONTROL,
                    HeaderValue::from_static("public, max-age=31536000, immutable"),
                );
            }
            (h, *bytes).into_response()
        }
        None if ui::ASSETS.is_empty() => (
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            NOT_BUILT,
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

pub fn ui_embedded() -> bool {
    !ui::ASSETS.is_empty()
}

pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .route("/health", get(health))
        .route("/capabilities", get(capabilities))
        .route("/sessions", get(sessions))
        .route("/sessions/{id}", get(session_detail))
        .route("/sessions/{id}/events", get(session_events))
        .route("/sessions/{id}/graph", get(session_graph))
        .route("/usage", get(usage))
        .route("/flamegraph", get(flamegraph))
        .route("/findings", get(findings))
        .route("/findings/{id}/explain", get(explain))
        .route("/findings/{id}/feedback", post(feedback))
        .route("/scan", post(rescan))
        .route("/progress/specs", get(progress_specs))
        .route("/progress/{spec}", get(progress))
        .route("/prompt/audit", post(prompt_audit))
        .route("/experiments", get(experiments))
        .route("/experiments/compare", get(experiment_compare))
        .route("/experiments/{id}", get(experiment_detail));
    Router::new()
        .nest(API_PREFIX, api)
        .fallback(static_ui)
        .layer(middleware::from_fn_with_state(state.clone(), security))
        .with_state(state)
}

/// Binds 127.0.0.1:`port` (0 = any free port) and serves until Ctrl-C.
/// `on_ready` receives the bound address before serving starts.
pub async fn serve(
    store: Store,
    port: u16,
    demo: bool,
    prices: PriceTable,
    version: &'static str,
    on_ready: impl FnOnce(SocketAddr, &str),
) -> std::io::Result<()> {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    let addr = listener.local_addr()?;
    let token = random_token();
    on_ready(addr, &token);
    let app = router(AppState::new(
        store,
        token,
        addr.port(),
        demo,
        prices,
        version,
    ));
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
}
