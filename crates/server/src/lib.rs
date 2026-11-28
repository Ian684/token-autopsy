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
//!   rescan or watch (on/off) of folders the user already authorized,
//!   settings, and purge/rebuild of Token Autopsy's own rows (purge needs the
//!   token from its preview). All writes are refused on demo data.
//!
//! The server runs in exactly one mode, DEMO or local, and every response
//! says which, so demo and real numbers can never be mixed.

pub mod live;
pub mod service;

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use token_autopsy_air::Provider;
use token_autopsy_analysis::diagnose::{self, Level};
use token_autopsy_analysis::pricing::{self, PriceTable};
use token_autopsy_analysis::{Metric, graph};

/// A per-request measure for the flame graph (`None` = unknown).
type Measure = Box<dyn Fn(&token_autopsy_air::Usage) -> Option<u64>>;
use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use token_autopsy_store::purge::PurgeScope;
use token_autopsy_store::{Filter, Store};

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
    live: Arc<live::Live>,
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
            live: Arc::new(live::Live::new(2000)),
        }
    }

    /// Sets the watch poll interval (clamped to 0.5–60 s).
    pub fn with_watch_interval(mut self, ms: u64) -> Self {
        self.live = Arc::new(live::Live::new(ms));
        self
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
    period: Option<String>,
    date: Option<String>,
    format: Option<String>,
    project: Option<String>,
    model: Option<String>,
    group: Option<String>,
}

fn day(s: &Option<String>) -> Result<Option<String>, ApiError> {
    match s.as_deref() {
        None | Some("") => Ok(None),
        Some(d)
            if d.len() == 10
                && token_autopsy_air::parse_rfc3339_ms(&format!("{d}T00:00:00Z")).is_some() =>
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
        Some("air") | Some("other") => Some(Provider::Other),
        Some(o) => return Err(bad(format!("unknown agent {o:?}"))),
    };
    Ok(Filter {
        provider,
        session_id: q.session.clone().filter(|s| !s.is_empty()),
        since: day(&q.since)?,
        until: day(&q.until)?,
        project: match q.project.as_deref() {
            None | Some("") => None,
            Some(p) if p.len() <= 64 && p.bytes().all(|b| b.is_ascii_alphanumeric()) => {
                Some(p.to_owned())
            }
            Some(_) => return Err(bad("invalid project id")),
        },
        model: match q.model.as_deref() {
            None | Some("") => None,
            Some(m) if m.len() <= 128 && !m.chars().any(char::is_control) => Some(m.to_owned()),
            Some(_) => return Err(bad("invalid model")),
        },
    })
}

/// User-defined tasks (linked from the CLI) and their sessions.
async fn tasks(State(st): State<AppState>) -> ApiResult {
    let label = st.label();
    let v = with_store(&st, move |s| {
        let mut by: std::collections::BTreeMap<String, Vec<Value>> =
            std::collections::BTreeMap::new();
        for (t, p, sid) in s.task_links()? {
            by.entry(t)
                .or_default()
                .push(json!({ "provider": p, "session_id": sid }));
        }
        let items: Vec<Value> = by
            .into_iter()
            .map(|(t, sessions)| json!({ "task_id": t, "sessions": sessions }))
            .collect();
        Ok(json!({ "data": label, "items": items }))
    })
    .await?;
    Ok(Json(v))
}

async fn models(State(st): State<AppState>) -> ApiResult {
    let label = st.label();
    let v = with_store(&st, move |s| {
        let items: Vec<Value> = s
            .models()?
            .into_iter()
            .map(|(m, n)| json!({ "model": m, "requests": n }))
            .collect();
        Ok(json!({ "data": label, "items": items }))
    })
    .await?;
    Ok(Json(v))
}

/// The OpenAPI 3.1 description of this API (also checked against the
/// router by a test).
pub const OPENAPI: &str = include_str!("../openapi.json");

async fn openapi() -> Response {
    let mut r = (StatusCode::OK, OPENAPI).into_response();
    r.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    r
}

async fn projects(State(st): State<AppState>, Query(q): Query<Q>) -> ApiResult {
    let p = filter(&q)?.provider;
    let label = st.label();
    let v = with_store(&st, move |s| {
        let items = s.projects(p)?;
        Ok(json!({
            "data": label,
            "items": items,
            "note": "A project is a salted fingerprint of the working directory; paths are never stored. Sessions imported before this existed, or without a working directory, are under project_id null until re-imported.",
        }))
    })
    .await?;
    Ok(Json(v))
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
            "air_schema": token_autopsy_air::SCHEMA_VERSION,
            "adapters": { "codex": token_autopsy_adapters::codex::VERSION, "claude_code": token_autopsy_adapters::claude::VERSION, "air": token_autopsy_adapters::air::VERSION },
            "rule_version": diagnose::RULE_VERSION,
            "capabilities": service::capabilities(),
            "db_schema_version": s.schema_version()?,
            "sources": s.source_count()?,
            "authorized_roots": roots,
            "import_diagnostics": d,
            "network": "none (no telemetry, no outbound requests)",
        "ai_api": "none (no LLM, no API key needed)",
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
        let mut totals = token_autopsy_air::UsageTotals::default();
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
    let name = q.metric.clone().unwrap_or_else(|| "total".into());
    // Token metrics, or the two non-token measures (cost, inferred time).
    let m = if matches!(name.as_str(), "cost" | "time") {
        None
    } else {
        Some(metric(&q)?)
    };
    let label = st.label();
    let prices = st.prices.clone();
    let by_task = match q.group.as_deref() {
        None | Some("") | Some("session") => false,
        Some("task") => true,
        Some(g) => return Err(bad(format!("unknown group {g:?}"))),
    };
    let v = with_store(&st, move |s| {
        let rows = s.usage_rows(&f)?;
        let root = f.session_id.as_deref().map_or("all sessions".to_owned(), |x| format!("session {x}"));
        let times = token_autopsy_analysis::measures::active_ms(&rows, 5 * 60_000);
        let measure: Measure = match (m, name.as_str()) {
            (Some(m), _) => Box::new(move |u| m.of(u)),
            (None, "cost") => Box::new(move |u| token_autopsy_analysis::measures::cost_micro_usd(&prices, u)),
            _ => Box::new(move |u| times.get(&u.request_key).copied()),
        };
        let mut tree = token_autopsy_analysis::build_tree_by(&rows, &*measure, &root);
        if by_task {
            let links: std::collections::HashMap<String, String> = s
                .task_links()?
                .into_iter()
                .map(|(t, p, sid)| (format!("{p}:{sid}"), t))
                .collect();
            tree = token_autopsy_analysis::group_by_task(tree, &|name| links.get(name).cloned());
        }
        let rec = token_autopsy_analysis::reconcile_by(&tree, &rows, &*measure);
        if !rec.conserved {
            return Err("attribution not conserved".into());
        }
        let (metric_label, unit) = match (m, name.as_str()) {
            (Some(m), _) => (m.label(), "tokens"),
            (None, "cost") => ("API-equivalent list-price cost estimate", "micro_usd"),
            _ => ("inferred active time (until the next request, gaps capped at 5 min)", "ms"),
        };
        Ok(json!({ "data": label, "metric": name, "metric_label": metric_label, "unit": unit, "reconciliation": rec, "tree": tree }))
    })
    .await?;
    Ok(Json(v))
}

async fn attribution(State(st): State<AppState>, Query(q): Query<Q>) -> ApiResult {
    let f = filter(&q)?;
    let label = st.label();
    let v = with_store(&st, move |s| {
        let mut v = serde_json::to_value(service::categories(s, &f)?)?;
        v["data"] = json!(label);
        Ok(v)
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
        let (files, failures, total, retained) = service::rescan_authorized(s)?;
        Ok(json!({ "data": "local", "files": files, "failures": failures, "report": total, "retention_deleted": retained }))
    })
    .await?;
    Ok(Json(v))
}

fn download(body: Vec<u8>, content_type: &'static str, filename: Option<&str>) -> Response {
    let mut res = (StatusCode::OK, body).into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    if let Some(f) = filename
        && let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{f}\""))
    {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    res
}

fn not_found_if_empty(e: ApiError) -> ApiError {
    if e.2.starts_with("no usage matches") {
        ApiError(StatusCode::NOT_FOUND, "not_found", e.2)
    } else {
        e
    }
}

/// Wrapped summary: `format=json` (default), `svg` or `png`. Aggregates only.
async fn wrapped(State(st): State<AppState>, Query(q): Query<Q>) -> Result<Response, ApiError> {
    use token_autopsy_report::wrapped::{PeriodKind, render_png, render_svg};
    let kind = PeriodKind::parse(q.period.as_deref().unwrap_or("week"))
        .ok_or_else(|| bad("period must be week, month or all"))?;
    let date = day(&q.date)?;
    let f = Filter {
        session_id: None,
        since: None,
        until: None,
        ..filter(&q)?
    };
    let format = q.format.clone().unwrap_or_else(|| "json".into());
    if !matches!(format.as_str(), "json" | "svg" | "png") {
        return Err(bad("format must be json, svg or png"));
    }
    let (demo, prices, version) = (st.demo, st.prices.clone(), st.version);
    let w = with_store(&st, move |s| {
        service::wrapped(
            s,
            &f,
            kind,
            date.as_deref(),
            demo,
            &prices,
            format!("token-autopsy {version}"),
        )
    })
    .await?;
    Ok(match format.as_str() {
        "svg" => download(render_svg(&w).into_bytes(), "image/svg+xml", None),
        "png" => download(
            render_png(&w),
            "image/png",
            Some("token-autopsy-wrapped.png"),
        ),
        _ => {
            Json(serde_json::to_value(&w).map_err(|e| {
                ApiError(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string())
            })?)
            .into_response()
        }
    })
}

/// Offline report download, always redacted: `format=html|json|csv`.
async fn report(State(st): State<AppState>, Query(q): Query<Q>) -> Result<Response, ApiError> {
    let f = filter(&q)?;
    let format = q.format.clone().unwrap_or_else(|| "html".into());
    let (ct, name): (&'static str, &str) = match format.as_str() {
        "html" => ("text/html; charset=utf-8", "token-autopsy-report.html"),
        "json" => ("application/json", "token-autopsy-report.json"),
        "csv" => ("text/csv; charset=utf-8", "token-autopsy-report.csv"),
        _ => return Err(bad("format must be html, json or csv")),
    };
    let (demo, prices, version) = (st.demo, st.prices.clone(), st.version);
    let fmt = format.clone();
    let body = with_store(&st, move |s| {
        let r = service::build_report(
            s,
            &f,
            demo,
            true,
            &prices,
            format!("token-autopsy {version}"),
        )?;
        Ok(match fmt.as_str() {
            "html" => token_autopsy_report::render_html(&r),
            "json" => serde_json::to_string_pretty(&r)?,
            _ => token_autopsy_report::render_csv(&r),
        })
    })
    .await
    .map_err(not_found_if_empty)?;
    Ok(download(body.into_bytes(), ct, Some(name)))
}

fn refuse_demo(st: &AppState, what: &str) -> Result<(), ApiError> {
    if st.demo {
        return Err(ApiError(
            StatusCode::CONFLICT,
            "demo_mode",
            format!("demo data: {what} is not available"),
        ));
    }
    Ok(())
}

async fn settings_get(State(st): State<AppState>) -> ApiResult {
    let (label, demo) = (st.label(), st.demo);
    let v = with_store(&st, move |s| {
        let roots: Vec<Value> = s
            .authorized_roots()?
            .into_iter()
            .map(|(p, r)| json!({ "provider": p, "path": if demo { "(demo)".to_owned() } else { r } }))
            .collect();
        let (files, missing) = s.rebuild_preview()?;
        let all = Filter::default();
        Ok(json!({
            "data": label,
            "retention_days": s.retention_days()?,
            "authorized_roots": roots,
            "sessions": s.sessions(&all)?.len(),
            "events": s.event_count(&all)?,
            "requests": s.usage_totals(&all)?.requests,
            "imported_files": files,
            "missing_files": missing,
            "db_schema_version": s.schema_version()?,
            "network": "none",
            "telemetry": "off",
        }))
    })
    .await?;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct SettingsBody {
    retention_days: Option<u32>,
}

async fn settings_put(State(st): State<AppState>, Json(b): Json<SettingsBody>) -> ApiResult {
    refuse_demo(&st, "changing settings")?;
    if b.retention_days.is_some_and(|d| !(1..=36_500).contains(&d)) {
        return Err(bad(
            "retention_days must be 1–36500, or null to keep everything",
        ));
    }
    with_store(&st, move |s| {
        s.set_retention_days(b.retention_days)?;
        s.apply_retention(token_autopsy_store::purge::today_day())?;
        Ok(())
    })
    .await?;
    settings_get(State(st)).await
}

#[derive(Deserialize)]
struct PurgeBody {
    #[serde(flatten)]
    scope: PurgeScope,
    /// From the preview. Without it, the call only previews.
    confirm_token: Option<String>,
}

/// Preview (no token) or delete (token from the preview) Token Autopsy's own rows.
async fn data_purge(State(st): State<AppState>, Json(b): Json<PurgeBody>) -> ApiResult {
    refuse_demo(&st, "purge")?;
    b.scope.validate().map_err(bad)?;
    let v = with_store(&st, move |s| {
        Ok(match &b.confirm_token {
            None => json!({ "data": "local", "plan": s.purge_preview(&b.scope)? }),
            Some(t) => json!({ "data": "local", "deleted": s.purge(&b.scope, t)? }),
        })
    })
    .await
    .map_err(|e| {
        if e.2.contains("changed since the preview") {
            ApiError(StatusCode::CONFLICT, "stale_preview", e.2)
        } else {
            e
        }
    })?;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct RebuildBody {
    #[serde(default)]
    confirm: bool,
}

async fn data_rebuild(State(st): State<AppState>, Json(b): Json<RebuildBody>) -> ApiResult {
    refuse_demo(&st, "rebuild")?;
    let v = with_store(&st, move |s| {
        let (files, missing) = s.rebuild_preview()?;
        if !b.confirm {
            return Ok(json!({ "data": "local", "rebuilt": false, "imported_files": files, "missing_files": missing }));
        }
        s.clear_imported()?;
        let (seen, failures, report, retained) = service::rescan_authorized(s)?;
        Ok(json!({ "data": "local", "rebuilt": true, "missing_files": missing, "files": seen, "failures": failures, "report": report, "retention_deleted": retained }))
    })
    .await?;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct WatchBody {
    watching: bool,
}

async fn watch_state(State(st): State<AppState>) -> ApiResult {
    let mut v = st.live.state();
    v["data"] = json!(st.label());
    v["available"] = json!(!st.demo);
    v["recent"] = json!(st.live.recent_ticks(20));
    Ok(Json(v))
}

/// Turns the watcher on or off. Only folders authorized from the CLI are read.
async fn watch_set(State(st): State<AppState>, Json(b): Json<WatchBody>) -> ApiResult {
    if b.watching {
        if st.demo {
            return Err(ApiError(
                StatusCode::CONFLICT,
                "demo_mode",
                "demo data cannot be watched".into(),
            ));
        }
        live::start(&st);
    } else {
        live::stop(&st);
    }
    watch_state(State(st)).await
}

async fn event_stream(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let last = headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok());
    live::stream(st.live.clone(), st.label(), last).into_response()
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

/// Removes the local manifest path from a stored record before it is sent.
fn without_path(mut v: Value) -> Value {
    if let Some(o) = v.as_object_mut() {
        o.remove("path");
    }
    v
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
    use token_autopsy_experiment::record::{compare_refs, load_batch};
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
            "manifest": without_path(b.record.clone()),
            "runs": b.runs,
            "comparisons": comparisons,
        }))
    })
    .await
    .map_err(|e| not_found_if(e, &["no experiment batch"]))?;
    Ok(Json(v))
}

/// Registered manifests with a plan preview. The stored file path is never
/// sent to the browser.
async fn manifests(State(st): State<AppState>) -> ApiResult {
    let label = st.label();
    let v = with_store(&st, move |s| {
        let mut items = Vec::new();
        for (id, _, body, created) in s.manifests()? {
            let record: Value = serde_json::from_str(&body)?;
            let l = token_autopsy_experiment::Loaded::from_record(&id, &record)?;
            let slots = token_autopsy_experiment::schedule(&l.manifest);
            items.push(json!({
                "manifest_id": id,
                "registered_at_unix": created,
                "spec_id": record["spec_id"],
                "manifest": l.manifest,
                "runs_planned": slots.len(),
                "schedule_preview": slots.iter().take(16).map(|x| format!("{}{}", x.arm_id, x.repeat + 1)).collect::<Vec<_>>(),
                "replay_available": l.manifest.replay.is_some() && !l.path.as_os_str().is_empty(),
            }));
        }
        Ok(json!({ "data": label, "items": items }))
    })
    .await?;
    Ok(Json(v))
}

/// Starts a free replay of a registered manifest. Reads only the files the
/// manifest was registered with (re-digested); never calls a model.
async fn manifest_replay(State(st): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let prices = st.prices.clone();
    let v = with_store(&st, move |s| {
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let (batch, runs) =
            token_autopsy_experiment::record::replay_registered(s, &id, &prices, &cancel)?;
        Ok(json!({ "batch_id": batch, "runs": runs.len() }))
    })
    .await
    .map_err(|e| {
        if e.2.starts_with("no registered manifest") {
            ApiError(StatusCode::NOT_FOUND, "not_found", e.2)
        } else if e.0 == StatusCode::INTERNAL_SERVER_ERROR {
            ApiError(StatusCode::CONFLICT, "conflict", e.2)
        } else {
            e
        }
    })?;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct ImportBody {
    runs: Vec<token_autopsy_experiment::manual::ManualRun>,
}

/// Imports runs the user executed by hand, by session ID only (sessions
/// already scanned into this database). No file paths are accepted.
async fn manifest_import(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<ImportBody>,
) -> ApiResult {
    if b.runs.len() > 8000 {
        return Err(bad("too many runs"));
    }
    if b.runs.iter().any(|r| r.trace.is_some()) {
        return Err(bad("only session IDs can be imported from the Web page"));
    }
    let prices = st.prices.clone();
    let v = with_store(&st, move |s| {
        let l = token_autopsy_experiment::record::registered(s, &id)?;
        let imp = token_autopsy_experiment::manual::import_sessions(s, &l, b.runs, &prices)?;
        Ok(json!({
            "batch_id": imp.batch_id,
            "runs": imp.runs.len(),
            "registered_before_runs": imp.registered_before_runs,
            "order_note": imp.order_note,
        }))
    })
    .await
    .map_err(|e| {
        if e.2.starts_with("no registered manifest") {
            ApiError(StatusCode::NOT_FOUND, "not_found", e.2)
        } else {
            ApiError(StatusCode::BAD_REQUEST, "bad_request", e.2)
        }
    })?;
    Ok(Json(v))
}

async fn experiments_pareto(State(st): State<AppState>) -> ApiResult {
    let label = st.label();
    let v = with_store(&st, move |s| {
        let pts = token_autopsy_experiment::optimize::pareto_points(s, &[])?;
        Ok(json!({ "data": label, "items": pts }))
    })
    .await?;
    Ok(Json(v))
}

// ---------- optimizer (pasted instruction text only; never file paths) ----------

#[derive(Deserialize)]
struct OptBody {
    text: String,
    #[serde(default)]
    session: Option<String>,
    #[serde(default)]
    patch_ids: Vec<String>,
}

fn opt_candidates(
    s: &Store,
    b: &OptBody,
) -> service::R<Vec<token_autopsy_experiment::optimize::StrategyPatch>> {
    let f = Filter {
        session_id: b.session.clone().filter(|x| !x.is_empty()),
        ..Default::default()
    };
    let (findings, bytes) = service::run_diagnosis(s, &f)?;
    Ok(token_autopsy_experiment::optimize::candidates(
        &b.text, &findings, &bytes,
    ))
}

/// Candidate StrategyPatches for pasted instruction text, the Pareto front of
/// combinations (estimates), and the verification status of each candidate
/// from Arena batches named `opt-<patch_id>`.
async fn optimize_plan(State(st): State<AppState>, Json(b): Json<OptBody>) -> ApiResult {
    if b.text.len() > token_autopsy_analysis::prompt::MAX_BYTES {
        return Err(bad("text larger than 2 MiB"));
    }
    let label = st.label();
    let v = with_store(&st, move |s| {
        let cands = opt_candidates(s, &b)?;
        let combos = token_autopsy_experiment::optimize::search(&cands, 2);
        let batches = s.batches()?;
        let mut verification = serde_json::Map::new();
        for p in &cands {
            let exp = format!("opt-{}", p.patch_id);
            let status = match batches.iter().rev().find(|x| x.experiment_id == exp) {
                None => json!({ "status": "not tested" }),
                Some(bt) => {
                    match token_autopsy_experiment::record::compare_refs(
                        s,
                        Some(&format!("{}:A", bt.batch_id)),
                        Some(&format!("{}:B", bt.batch_id)),
                    ) {
                        Ok(c) => json!({ "status": "tested", "batch_id": bt.batch_id, "runner": bt.runner, "verdict": c.verdict }),
                        Err(e) => json!({ "status": "error", "message": e }),
                    }
                }
            };
            verification.insert(p.patch_id.clone(), status);
        }
        Ok(json!({
            "data": label,
            "candidates": cands,
            "combinations": combos,
            "verification": verification,
            "note": "Estimates, not savings. A candidate counts as an improvement only after an Arena experiment.",
        }))
    })
    .await?;
    Ok(Json(v))
}

/// The patched text for chosen candidates (preview only; nothing is written).
async fn optimize_preview(State(st): State<AppState>, Json(b): Json<OptBody>) -> ApiResult {
    if b.text.len() > token_autopsy_analysis::prompt::MAX_BYTES
        || b.patch_ids.is_empty()
        || b.patch_ids.len() > 16
    {
        return Err(bad("give 1–16 patch_ids and at most 2 MiB of text"));
    }
    let v = with_store(&st, move |s| {
        let cands = opt_candidates(s, &b)?;
        let chosen: Vec<&token_autopsy_experiment::optimize::StrategyPatch> = b
            .patch_ids
            .iter()
            .map(|id| {
                cands
                    .iter()
                    .find(|p| &p.patch_id == id)
                    .ok_or(format!("no candidate {id}"))
            })
            .collect::<Result<_, _>>()?;
        let p = if chosen.len() == 1 {
            chosen[0].clone()
        } else {
            token_autopsy_experiment::optimize::combine(&b.text, &chosen)?
        };
        let text = token_autopsy_experiment::optimize::apply(&b.text, &p)?;
        Ok(json!({ "patch": p, "text": text }))
    })
    .await
    .map_err(|e| ApiError(StatusCode::BAD_REQUEST, "bad_request", e.2))?;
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
        let c = token_autopsy_experiment::record::compare_refs(s, Some(&q.a), Some(&q.b))?;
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
    use token_autopsy_analysis::prompt;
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

const NOT_BUILT: &str = "<!doctype html><meta charset=utf-8><title>token-autopsy</title>\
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
        .route("/openapi.json", get(openapi))
        .route("/projects", get(projects))
        .route("/models", get(models))
        .route("/tasks", get(tasks))
        .route("/sessions", get(sessions))
        .route("/sessions/{id}", get(session_detail))
        .route("/sessions/{id}/events", get(session_events))
        .route("/sessions/{id}/graph", get(session_graph))
        .route("/usage", get(usage))
        .route("/flamegraph", get(flamegraph))
        .route("/attribution", get(attribution))
        .route("/findings", get(findings))
        .route("/findings/{id}/explain", get(explain))
        .route("/findings/{id}/feedback", post(feedback))
        .route("/scan", post(rescan))
        .route("/watch", get(watch_state).post(watch_set))
        .route("/wrapped", get(wrapped))
        .route("/settings", get(settings_get).put(settings_put))
        .route("/data/purge", post(data_purge))
        .route("/data/rebuild", post(data_rebuild))
        .route("/reports", get(report))
        .route("/stream", get(event_stream))
        .route("/progress/specs", get(progress_specs))
        .route("/progress/{spec}", get(progress))
        .route("/prompt/audit", post(prompt_audit))
        .route("/experiments", get(experiments))
        .route("/experiments/compare", get(experiment_compare))
        .route("/experiments/manifests", get(manifests))
        .route("/experiments/pareto", get(experiments_pareto))
        .route("/optimize/plan", post(optimize_plan))
        .route("/optimize/preview", post(optimize_preview))
        .route("/experiments/manifests/{id}/replay", post(manifest_replay))
        .route("/experiments/manifests/{id}/import", post(manifest_import))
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
    watch: bool,
    on_ready: impl FnOnce(SocketAddr, &str),
) -> std::io::Result<()> {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    let addr = listener.local_addr()?;
    let token = random_token();
    on_ready(addr, &token);
    let state = AppState::new(store, token, addr.port(), demo, prices, version);
    if watch && !demo {
        live::start(&state);
    }
    let app = router(state);
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
}
