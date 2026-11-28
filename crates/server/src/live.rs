//! Live Monitor: an optional background watcher plus an SSE event stream
//! (`GET /api/v1/stream`, AGENTS.md §3, §7).
//!
//! * Watching is **off** until the user turns it on (`POST /watch`, or
//!   `dashboard --watch`), and stops at once when turned off.
//! * It only reads folders the user already authorized with `scan`.
//! * Events carry counts, session IDs and rule IDs only, never log content.
//! * Every event has an `id`. A client that reconnects with `Last-Event-ID`
//!   receives the events it missed from a small ring buffer, or a `reset`
//!   event when they are no longer kept.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::response::sse::{Event, KeepAlive, Sse};
use futures_util::stream::{self, Stream, StreamExt};
use serde_json::{Value, json};
use token_autopsy_analysis::diagnose::Level;
use token_autopsy_store::watch::Watcher;
use token_autopsy_store::{Filter, Store};
use tokio::sync::broadcast;

use crate::{AppState, service};

const RING: usize = 256;
/// At most this many touched sessions are diagnosed per poll.
const MAX_ALERT_SESSIONS: usize = 3;

#[derive(Clone, Debug)]
pub struct Ev {
    pub id: u64,
    pub name: &'static str,
    pub data: String,
}

pub struct Live {
    tx: broadcast::Sender<Ev>,
    inner: Mutex<Inner>,
}

struct Inner {
    seq: u64,
    ring: VecDeque<Ev>,
    task: Option<tokio::task::JoinHandle<()>>,
    interval_ms: u64,
    last_poll_at: Option<String>,
    polls: u64,
}

impl Live {
    pub fn new(interval_ms: u64) -> Self {
        Live {
            tx: broadcast::channel(RING).0,
            inner: Mutex::new(Inner {
                seq: 0,
                ring: VecDeque::new(),
                task: None,
                interval_ms: interval_ms.clamp(500, 60_000),
                last_poll_at: None,
                polls: 0,
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn publish(&self, name: &'static str, data: Value) {
        let mut g = self.lock();
        g.seq += 1;
        let ev = Ev {
            id: g.seq,
            name,
            data: data.to_string(),
        };
        if g.ring.len() == RING {
            g.ring.pop_front();
        }
        g.ring.push_back(ev.clone());
        let _ = self.tx.send(ev);
    }

    pub fn state(&self) -> Value {
        let g = self.lock();
        json!({
            "watching": g.task.is_some(),
            "interval_ms": g.interval_ms,
            "last_poll_at": g.last_poll_at,
            "polls": g.polls,
            "last_event_id": g.seq,
        })
    }

    /// The last `n` tick events (oldest first), for the page's first render.
    pub fn recent_ticks(&self, n: usize) -> Vec<Value> {
        let g = self.lock();
        let mut v: Vec<Value> = g
            .ring
            .iter()
            .rev()
            .filter(|e| e.name == "tick")
            .take(n)
            .filter_map(|e| serde_json::from_str(&e.data).ok())
            .collect();
        v.reverse();
        v
    }
}

fn now_utc() -> String {
    token_autopsy_experiment::now_rfc3339()
}

/// Starts the watcher. No-op when it already runs.
pub fn start(st: &AppState) {
    let live = st.live.clone();
    {
        let mut g = live.lock();
        if g.task.is_some() {
            return;
        }
        let store = st.store.clone();
        let live2 = live.clone();
        let interval = Duration::from_millis(g.interval_ms);
        g.task = Some(tokio::spawn(async move {
            let mut watcher = Some(Watcher::new(None));
            loop {
                let store = store.clone();
                let mut w = watcher
                    .take()
                    .expect("the watcher comes back after every poll");
                let res = tokio::task::spawn_blocking(move || {
                    let out = match store.lock() {
                        Ok(mut s) => poll_once(&mut s, &mut w),
                        Err(_) => Err("store lock poisoned".to_string()),
                    };
                    (w, out)
                })
                .await;
                let Ok((w, out)) = res else { break };
                watcher = Some(w);
                {
                    let mut g = live2.lock();
                    g.polls += 1;
                    g.last_poll_at = Some(now_utc());
                }
                match out {
                    Ok(Some(v)) => live2.publish("tick", v),
                    Ok(None) => {}
                    Err(e) => live2.publish("error", json!({ "at": now_utc(), "error": e })),
                }
                tokio::time::sleep(interval).await;
            }
        }));
    }
    live.publish("state", live.state());
}

/// Stops the watcher at once. A file import already in progress finishes;
/// nothing new is read.
pub fn stop(st: &AppState) {
    let was = st.live.lock().task.take();
    if let Some(t) = was {
        t.abort();
    }
    st.live.publish("state", st.live.state());
}

/// One poll. Returns the tick event, or None when nothing changed.
fn poll_once(s: &mut Store, w: &mut Watcher) -> Result<Option<Value>, String> {
    let tick = w.poll(s).map_err(|e| e.to_string())?;
    if !tick.is_news() {
        return Ok(None);
    }
    let r = &tick.report;
    let mut sessions = Vec::new();
    for sid in &r.sessions_touched {
        let f = Filter {
            session_id: Some(sid.clone()),
            ..Default::default()
        };
        if let Some(x) = s
            .sessions(&f)
            .map_err(|e| e.to_string())?
            .into_iter()
            .next()
        {
            sessions.push(json!({
                "session_id": x.session_id,
                "provider": x.provider,
                "last_timestamp_utc": x.last_timestamp_utc,
                "events": x.events,
                "requests": x.usage.requests,
                "known_tokens": x.usage.total.known,
                "unknown_requests": x.usage.total.unknown_count,
            }));
        }
    }
    // Non-blocking hints: waste rules that fire on the touched sessions.
    let mut alerts = Vec::new();
    for sid in r.sessions_touched.iter().take(MAX_ALERT_SESSIONS) {
        let f = Filter {
            session_id: Some(sid.clone()),
            ..Default::default()
        };
        let Ok((found, _)) = service::run_diagnosis(s, &f) else {
            continue;
        };
        if found.is_empty() {
            continue;
        }
        let mut rules: Vec<&str> = found.iter().map(|x| x.rule_id).collect();
        rules.sort_unstable();
        rules.dedup();
        alerts.push(json!({
            "session_id": sid,
            "findings": found.len(),
            "high_confidence": found.iter().filter(|x| x.confidence_level == Level::High).count(),
            "rules": rules,
        }));
    }
    Ok(Some(json!({
        "at": now_utc(),
        "files": tick.files,
        "changed_files": tick.changed,
        "new_events": r.events_inserted,
        "new_requests": r.usage_inserted,
        "updated_requests": r.usage_updated,
        "duplicates": r.usage_duplicates,
        "corrupt_lines": r.diagnostics.corrupt_lines,
        "truncated_or_rewritten": tick.resets.len(),
        "failures": tick.failures.len(),
        "vanished": tick.vanished,
        "sessions": sessions,
        "alerts": alerts,
        "sessions_not_diagnosed": r.sessions_touched.len().saturating_sub(MAX_ALERT_SESSIONS),
    })))
}

fn to_event(e: &Ev) -> Event {
    Event::default()
        .id(e.id.to_string())
        .event(e.name)
        .data(e.data.clone())
}

/// The SSE response. `last_id` comes from the `Last-Event-ID` header.
pub fn stream(
    live: Arc<Live>,
    label: &'static str,
    last_id: Option<u64>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    // Subscribe before reading the ring so no event falls in between.
    let rx = live.tx.subscribe();
    let (backlog, newest) = {
        let g = live.lock();
        let oldest = g.ring.front().map_or(g.seq + 1, |e| e.id);
        let mut first = Vec::new();
        match last_id {
            Some(id) if id < g.seq && id + 1 < oldest => first.push(Ev {
                id: g.seq,
                name: "reset",
                data: json!({ "reason": "missed events are no longer kept; reload" }).to_string(),
            }),
            Some(id) => first.extend(g.ring.iter().filter(|e| e.id > id).cloned()),
            None => {}
        }
        (first, g.seq)
    };
    let mut hello = live.state();
    hello["data"] = json!(label);
    let hello = Ev {
        id: newest,
        name: "hello",
        data: hello.to_string(),
    };
    let head: Vec<Result<Event, Infallible>> = std::iter::once(hello)
        .chain(backlog)
        .map(|e| Ok(to_event(&e)))
        .collect();
    let tail = stream::unfold(rx, move |mut rx| async move {
        loop {
            match rx.recv().await {
                Ok(e) if e.id <= newest => continue,
                Ok(e) => return Some((Ok(to_event(&e)), rx)),
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    let ev = Event::default()
                        .event("reset")
                        .data(json!({ "reason": "the client fell behind; reload" }).to_string());
                    return Some((Ok(ev), rx));
                }
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    });
    Sse::new(stream::iter(head).chain(tail).boxed())
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}
