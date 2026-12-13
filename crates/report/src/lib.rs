//! Offline reports (AGENTS.md §3 Reports, §8 Export).
//!
//! * Redacted by default. Session, turn and subagent IDs and request keys
//!   are replaced by pseudonyms local to one report (`session-1`, `turn-1.2`,
//!   …), so reports cannot be joined with each other or traced back to local
//!   files. No prompts, paths or repository names exist in the data at all.
//! * The HTML is one self-contained file: inline CSS, inline SVG, no script,
//!   no external resources, a restrictive CSP, and every text escaped.

pub mod wrapped;

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::Serialize;
use token_autopsy_air::{Tally, Usage, UsageTotals};
use token_autopsy_analysis::flamegraph::{escape, group, render_svg};
use token_autopsy_analysis::pricing::CostSummary;
use token_autopsy_analysis::timeline::Timeline;
use token_autopsy_analysis::{Metric, Reconciliation, build_tree, reconcile};

/// Replaces identifiers with report-local pseudonyms (first-seen order).
pub fn pseudonymize(usages: &[Usage]) -> (Vec<Usage>, BTreeMap<String, String>) {
    let mut sessions: BTreeMap<String, String> = BTreeMap::new();
    let mut turns: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut agents: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut turn_count: BTreeMap<String, usize> = BTreeMap::new();
    let mut agent_count: BTreeMap<String, usize> = BTreeMap::new();
    let mut sorted: Vec<&Usage> = usages.iter().collect();
    sorted.sort_by(|a, b| {
        a.timestamp_utc
            .cmp(&b.timestamp_utc)
            .then(a.request_key.cmp(&b.request_key))
    });
    let mut out = Vec::with_capacity(usages.len());
    for (i, u) in sorted.into_iter().enumerate() {
        let n = sessions.len() + 1;
        let s = sessions
            .entry(u.session_id.clone())
            .or_insert_with(|| format!("session-{n}"))
            .clone();
        let turn_id = u.turn_id.as_ref().map(|t| {
            turns
                .entry((u.session_id.clone(), t.clone()))
                .or_insert_with(|| {
                    let c = turn_count.entry(s.clone()).or_default();
                    *c += 1;
                    format!("{}.{}", s.trim_start_matches("session-"), c)
                })
                .clone()
        });
        let agent_id = u.agent_id.as_ref().map(|a| {
            agents
                .entry((u.session_id.clone(), a.clone()))
                .or_insert_with(|| {
                    let c = agent_count.entry(s.clone()).or_default();
                    *c += 1;
                    format!("agent-{c}")
                })
                .clone()
        });
        out.push(Usage {
            session_id: s,
            turn_id,
            agent_id,
            request_key: format!("request-{}", i + 1),
            source_ref: token_autopsy_air::SourceRef {
                source_id: "redacted".into(),
                record_offset: None,
                record_id: None,
                digest: None,
            },
            ..u.clone()
        });
    }
    // Pseudonym map (real → pseudonym) is returned for timeline joins only;
    // it is never written into a report.
    (out, sessions)
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionRow {
    pub session: String,
    pub provider: String,
    pub requests: u64,
    pub total: Tally,
    pub models: Vec<String>,
    pub timeline: Option<Timeline>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub schema: &'static str,
    pub generator: String,
    /// "DEMO" or "local".
    pub data: String,
    pub redacted: bool,
    pub filter: String,
    pub usage: UsageTotals,
    pub cost: Option<CostSummary>,
    pub reconciliation: Reconciliation,
    pub sessions: Vec<SessionRow>,
    pub quality_flags: BTreeMap<String, u64>,
    pub import_health: serde_json::Value,
    pub limitations: Vec<String>,
    #[serde(skip)]
    pub flamegraph_svg: String,
}

pub struct Inputs<'a> {
    pub generator: String,
    pub demo: bool,
    pub redact: bool,
    pub filter: String,
    pub usages: &'a [Usage],
    /// Timelines keyed by the real (provider, session_id).
    pub timelines: BTreeMap<(String, String), Timeline>,
    pub cost: Option<CostSummary>,
    pub import_health: serde_json::Value,
}

pub fn build(inp: Inputs) -> Report {
    let (usages, map) = if inp.redact {
        pseudonymize(inp.usages)
    } else {
        (inp.usages.to_vec(), BTreeMap::new())
    };
    let shown = |real: &str| -> String {
        if inp.redact {
            map.get(real).cloned().unwrap_or_else(|| "session-?".into())
        } else {
            real.to_owned()
        }
    };
    let mut usage = UsageTotals::default();
    let mut flags: BTreeMap<String, u64> = BTreeMap::new();
    for u in &usages {
        usage.add(u);
        for f in &u.quality_flags {
            *flags.entry(f.clone()).or_default() += 1;
        }
    }
    let tree = build_tree(
        &usages,
        Metric::Total,
        if inp.demo {
            "all sessions (DEMO)"
        } else {
            "all sessions"
        },
    );
    let reconciliation = reconcile(&tree, &usages, Metric::Total);
    let banner = inp.demo.then_some("DEMO — synthetic data, not your usage");
    let flamegraph_svg = render_svg(&tree, Metric::Total, &reconciliation, banner);

    // Sessions: group original rows so timelines can be joined, then display pseudonyms.
    let mut per: BTreeMap<(String, String), (u64, Tally, Vec<String>)> = BTreeMap::new();
    for u in inp.usages {
        let e = per
            .entry((u.provider.as_str().to_owned(), u.session_id.clone()))
            .or_default();
        e.0 += 1;
        e.1.add(u.total());
        if let Some(m) = &u.model
            && !e.2.contains(m)
        {
            e.2.push(m.clone());
        }
    }
    let mut sessions: Vec<SessionRow> = per
        .into_iter()
        .map(|((p, s), (requests, total, models))| SessionRow {
            session: shown(&s),
            provider: p.clone(),
            requests,
            total,
            models,
            timeline: inp.timelines.get(&(p, s)).cloned().map(|mut t| {
                t.spans.clear(); // per-tool detail stays out of exports
                t
            }),
        })
        .collect();
    sessions.sort_by(|a, b| a.session.cmp(&b.session));

    Report {
        schema: "token-autopsy-report/1",
        generator: inp.generator,
        data: if inp.demo { "DEMO".into() } else { "local".into() },
        redacted: inp.redact,
        filter: inp.filter,
        usage,
        cost: inp.cost,
        reconciliation,
        sessions,
        quality_flags: flags,
        import_health: inp.import_health,
        limitations: vec![
            "Token counts come from the agents' own logs; unknown values are counted, never shown as 0.".into(),
            "Cost is an API-equivalent list-price estimate, not subscription spend; unpriced requests are N/A.".into(),
            "Turns are inferred from log order for Claude Code and observed for Codex; unattributed requests are shown separately.".into(),
            "Redaction replaces identifiers; it cannot guarantee that no sensitive detail remains in model names or flags.".into(),
        ],
        flamegraph_svg,
    }
}

fn tally(t: Tally) -> String {
    match (t.known, t.unknown_count) {
        (k, 0) => group(k),
        (0, u) => format!("Unknown ({u})"),
        (k, u) => format!("{} + {u} unknown", group(k)),
    }
}

fn fmt_ms(ms: i64) -> String {
    if ms < 60_000 {
        return format!("{:.1}s", ms as f64 / 1000.0);
    }
    let s = ms / 1000;
    let (h, m, s) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 {
        format!("{h}h {m:02}m {s:02}s")
    } else {
        format!("{m}m {s:02}s")
    }
}

const CSS: &str = r#"
:root{--bg:#ffffff;--fg:#1b1f24;--muted:#57606a;--line:#d0d7de;--card:#f6f8fa;--warn:#9a3412;--demo:#b00020}
@media (prefers-color-scheme:dark){:root{--bg:#0d1117;--fg:#e6edf3;--muted:#9da7b3;--line:#30363d;--card:#161b22;--warn:#fdba74;--demo:#ff7b8a}}
*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--fg);font:14px/1.5 system-ui,-apple-system,"Segoe UI",sans-serif}
main{max-width:1120px;margin:0 auto;padding:24px 16px}h1{font-size:22px;margin:0 0 4px}h2{font-size:17px;margin:28px 0 8px}
.muted{color:var(--muted)}.demo{color:var(--demo);font-weight:700}.card{background:var(--card);border:1px solid var(--line);border-radius:8px;padding:12px 14px}
.kpis{display:grid;grid-template-columns:repeat(auto-fit,minmax(170px,1fr));gap:10px}.kpi b{display:block;font-size:18px}
table{border-collapse:collapse;width:100%;font-variant-numeric:tabular-nums}th,td{border-bottom:1px solid var(--line);padding:6px 8px;text-align:left;vertical-align:top}
progress{width:90px;accent-color:#188373}td.n,th.n{text-align:right}.scroll{overflow-x:auto}svg{max-width:100%;height:auto;background:#fff;border:1px solid var(--line);border-radius:6px}
ul{margin:4px 0;padding-left:20px}code{font-family:ui-monospace,Consolas,monospace;white-space:nowrap}
"#;

/// Per-session CSV (RFC 4180, CRLF, formula-safe cells). Same pseudonyms
/// as the HTML/JSON report; a leading comment row says DEMO or local.
pub fn render_csv(r: &Report) -> String {
    use wrapped::csv_row;
    let mut s = csv_row(&[format!("# {} data, {}", r.data, r.generator)]);
    s.push_str(&csv_row(
        &[
            "session",
            "provider",
            "requests",
            "known_total_tokens",
            "requests_with_unknown_usage",
            "models",
            "span_ms",
            "tool_wall_ms",
        ]
        .map(String::from),
    ));
    for x in &r.sessions {
        s.push_str(&csv_row(&[
            x.session.clone(),
            x.provider.clone(),
            x.requests.to_string(),
            x.total.known.to_string(),
            x.total.unknown_count.to_string(),
            x.models.join(" "),
            x.timeline
                .as_ref()
                .and_then(|t| t.span_ms)
                .map_or(String::new(), |v| v.to_string()),
            x.timeline
                .as_ref()
                .map_or(String::new(), |t| t.tool_wall_ms.to_string()),
        ]));
    }
    s
}

pub fn render_html(r: &Report) -> String {
    let mut h = String::new();
    let _ = write!(
        h,
        "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'; img-src data:\">\
<meta name=\"referrer\" content=\"no-referrer\">\
<title>Agent usage report</title><style>{CSS}</style></head><body><main>"
    );
    let _ = write!(h, "<h1>Agent usage report</h1>");
    if r.data == "DEMO" {
        let _ = write!(
            h,
            "<p class=\"demo\">DEMO — synthetic data, not your usage</p>"
        );
    }
    let _ = write!(
        h,
        "<p class=\"muted\">{} · data: {} · {} · filter: {}</p>",
        escape(&r.generator),
        escape(&r.data),
        if r.redacted {
            "identifiers replaced with report-local pseudonyms"
        } else {
            "identifiers shown (not redacted)"
        },
        escape(&r.filter)
    );

    // KPIs
    let u = &r.usage;
    let _ = write!(h, "<h2>Summary</h2><div class=\"kpis\">");
    for (label, v) in [
        ("Requests", group(u.requests)),
        ("Total tokens", tally(u.total)),
        ("Input (uncached)", tally(u.input_uncached)),
        ("Cache read", tally(u.input_cache_read)),
        ("Cache write", tally(u.input_cache_write)),
        ("Output", tally(u.output_total)),
        ("of which reasoning", tally(u.reasoning_subset)),
    ] {
        let _ = write!(
            h,
            "<div class=\"card kpi\"><span class=\"muted\">{}</span><b>{}</b></div>",
            escape(label),
            escape(&v)
        );
    }
    if let Some(c) = &r.cost {
        let _ = write!(
            h,
            "<div class=\"card kpi\"><span class=\"muted\">Estimated cost (list price)</span><b>{}</b><span class=\"muted\">{} priced · {} N/A</span></div>",
            escape(&match c.coverage {
                "none" => "N/A".to_owned(),
                "partial" => format!("${} (partial)", c.usd),
                _ => format!("${}", c.usd),
            }),
            c.priced_requests,
            c.unpriced_requests
        );
    }
    h.push_str("</div>");

    // Flame graph
    let rec = &r.reconciliation;
    let _ = write!(
        h,
        "<h2>Where the tokens went</h2><p class=\"muted\">Session → turn → subagent → request. Width = known total tokens. \
Conservation check: <b>{}</b> (tree {} = direct sum {}); {} requests with unknown value; {} tokens not attributed to a turn.</p>\
<div class=\"scroll\">{}</div>",
        if rec.conserved { "passed" } else { "FAILED" },
        group(rec.tree_known),
        group(rec.direct_known),
        rec.tree_unknown_requests,
        group(rec.unattributed_known),
        r.flamegraph_svg
    );

    // Sessions table (also the accessible alternative to the chart)
    let _ = write!(
        h,
        "<h2>Sessions</h2><div class=\"scroll\"><table><thead><tr><th>Session</th><th>Agent</th><th class=\"n\">Requests</th>\
<th class=\"n\">Total tokens</th><th>Models</th><th class=\"n\">Span</th><th class=\"n\">Tool wall time</th>\
<th class=\"n\">Tool work time</th><th class=\"n\">Calls without result</th></tr></thead><tbody>"
    );
    for s in &r.sessions {
        let (span, wall, work, unpaired) = match &s.timeline {
            Some(t) => (
                t.span_ms.map_or("Unknown".into(), fmt_ms),
                fmt_ms(t.tool_wall_ms),
                fmt_ms(t.tool_work_ms),
                t.unpaired_calls.to_string(),
            ),
            None => (
                "Unknown".into(),
                "Unknown".into(),
                "Unknown".into(),
                "Unknown".into(),
            ),
        };
        let _ = write!(
            h,
            "<tr><td><code>{}</code></td><td>{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td><td>{}</td>\
<td class=\"n\">{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td></tr>",
            escape(&s.session),
            escape(&s.provider),
            s.requests,
            escape(&tally(s.total)),
            escape(&s.models.join(", ")),
            escape(&span),
            escape(&wall),
            escape(&work),
            escape(&unpaired)
        );
    }
    h.push_str("</tbody></table></div>");

    // Cost detail
    if let Some(c) = &r.cost {
        let _ = write!(
            h,
            r#"<h2>Cost estimate</h2><p class="muted">{}</p>
<p>USD for priced requests only. Bars show the fraction of requests priced. Components are rounded independently.</p>
<div class="scroll"><table><thead><tr><th>Model</th><th>Priced</th><th class="n">Input</th><th class="n">Cache read</th><th class="n">Cache write</th><th class="n">Output</th><th class="n">Subtotal</th></tr></thead><tbody>"#,
            escape(c.basis)
        );
        for row in &c.model_breakdown {
            let name = escape(row.model.as_deref().unwrap_or("(unknown model)"));
            let _ = write!(
                h,
                r#"<tr><th scope="row">{name}</th><td>{}/{}<br><progress aria-label="Requests priced" value="{}" max="{}"></progress></td>"#,
                row.priced_requests, row.requests, row.priced_requests, row.requests
            );
            if let Some(p) = &row.usd {
                for value in [&p.input, &p.cache_read, &p.cache_write, &p.output, &p.total] {
                    let _ = write!(h, r#"<td class="n">${}</td>"#, escape(value));
                }
            } else {
                h.push_str(r#"<td colspan="5" class="n">N/A</td>"#);
            }
            h.push_str("</tr>");
            if !row.unpriced_reasons.is_empty() {
                let _ = write!(
                    h,
                    r#"<tr><td colspan="7" class="muted">N/A · {} · {}</td></tr>"#,
                    name,
                    escape(&row.reasons())
                );
            }
        }
        h.push_str("</tbody></table></div>");
        if !c.unpriced_reasons.is_empty() {
            h.push_str("<p>Not priced (N/A):</p><ul>");
            for (k, v) in &c.unpriced_reasons {
                let _ = write!(h, "<li><code>{}</code> × {}</li>", escape(k), v);
            }
            h.push_str("</ul>");
        }
        h.push_str("<p class=\"muted\">Price sources:</p><ul>");
        for s in &c.sources {
            let _ = write!(h, "<li class=\"muted\">{}</li>", escape(s));
        }
        h.push_str("</ul>");
    }

    // Data health
    h.push_str("<h2>Data health</h2><div class=\"card\"><ul>");
    if let Some(obj) = r.import_health.as_object() {
        for (k, v) in obj {
            let _ = write!(
                h,
                "<li>{}: <b>{}</b></li>",
                escape(&k.replace('_', " ")),
                escape(&v.to_string())
            );
        }
    }
    for (k, v) in &r.quality_flags {
        let _ = write!(
            h,
            "<li>quality flag <code>{}</code>: {} requests</li>",
            escape(k),
            v
        );
    }
    h.push_str("</ul></div><h2>Limitations</h2><ul>");
    for l in &r.limitations {
        let _ = write!(h, "<li>{}</li>", escape(l));
    }
    h.push_str("</ul></main></body></html>\n");
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use token_autopsy_air::{Provider, SourceMode, SourceRef};

    fn u(sid: &str, turn: Option<&str>, key: &str, ts: &str, model: &str) -> Usage {
        Usage {
            request_key: key.into(),
            provider: Provider::ClaudeCode,
            session_id: sid.into(),
            agent_id: Some("agent-real-id".into()),
            turn_id: turn.map(str::to_owned),
            timestamp_utc: Some(ts.into()),
            model: Some(model.into()),
            input_uncached: Some(1),
            input_cache_read: Some(2),
            input_cache_write: Some(3),
            output_total: Some(4),
            reasoning_subset: None,
            raw_total: None,
            cache_write_1h: None,
            speed: None,
            inference_geo: None,
            source_mode: SourceMode::Snapshot,
            source_ref: SourceRef {
                source_id: "/home/me/secret-project/log.jsonl".into(),
                record_offset: Some(9),
                record_id: None,
                digest: None,
            },
            quality_flags: vec![],
        }
    }

    fn sample() -> Vec<Usage> {
        vec![
            u(
                "6f1c-real-session-uuid",
                Some("prompt:abc-real"),
                "claude:msg_real:req_real",
                "2026-11-01T00:00:00Z",
                "m<script>",
            ),
            u(
                "6f1c-real-session-uuid",
                Some("prompt:def-real"),
                "claude:msg_2:req_2",
                "2026-11-01T00:01:00Z",
                "m",
            ),
            u(
                "second-real-session",
                None,
                "claude:msg_3:req_3",
                "2026-11-02T00:00:00Z",
                "m",
            ),
        ]
    }

    #[test]
    fn redacted_report_contains_no_real_identifiers_and_no_script() {
        let us = sample();
        let r = build(Inputs {
            generator: "token-autopsy test".into(),
            demo: false,
            redact: true,
            filter: "all".into(),
            usages: &us,
            timelines: BTreeMap::new(),
            cost: Some(token_autopsy_analysis::pricing::summarize(
                &token_autopsy_analysis::pricing::PriceTable::builtin(),
                &us,
            )),
            import_health: serde_json::json!({"corrupt_lines": 0}),
        });
        let html = render_html(&r);
        let json = serde_json::to_string(&r).unwrap();
        for leak in [
            "6f1c-real-session-uuid",
            "second-real-session",
            "abc-real",
            "msg_real",
            "agent-real-id",
            "secret-project",
            "/home/me",
        ] {
            assert!(!html.contains(leak), "html leaks {leak}");
            assert!(!json.contains(leak), "json leaks {leak}");
        }
        assert!(html.contains("session-1") && html.contains("session-2"));
        assert!(
            !html.to_lowercase().contains("<script"),
            "model name must be escaped"
        );
        assert!(html.contains("m&lt;script&gt;"));
        assert!(html.contains("no_price_for_model"));
        assert!(html.contains("Requests priced"));
        assert!(html.contains("class=\"n\">N/A</td>"));
        assert!(html.contains("Content-Security-Policy"));
        assert!(
            !html.contains("http://")
                || html.matches("http://").count()
                    == html.matches("http://www.w3.org/2000/svg").count()
        );
        assert!(r.reconciliation.conserved);
        assert_eq!(r.usage.total.known, 30);
    }

    #[test]
    fn unredacted_report_keeps_ids_when_asked() {
        let us = sample();
        let r = build(Inputs {
            generator: "t".into(),
            demo: true,
            redact: false,
            filter: "all".into(),
            usages: &us,
            timelines: BTreeMap::new(),
            cost: None,
            import_health: serde_json::json!({}),
        });
        let html = render_html(&r);
        assert!(html.contains("6f1c-real-session-uuid"));
        assert!(html.contains("DEMO"));
    }

    #[test]
    fn pseudonyms_are_stable_and_distinct() {
        let (p, _) = pseudonymize(&sample());
        let turns: Vec<_> = p.iter().map(|u| u.turn_id.clone()).collect();
        assert_eq!(turns, vec![Some("1.1".into()), Some("1.2".into()), None]);
        assert_eq!(p[0].session_id, p[1].session_id);
        assert_ne!(p[0].session_id, p[2].session_id);
        assert_eq!(p[0].agent_id.as_deref(), Some("agent-1"));
    }
}
