//! Static flame graph (icicle, top-down) as SVG, plus a plain-text table.
//!
//! The SVG contains no script and no external resources (AGENTS.md §8). All
//! text is XML-escaped. State is never shown by colour alone: unattributed
//! frames are dashed and labelled, and every frame has a `<title>` tooltip.
//! Interactive zoom belongs to the Web Studio; this file is the export.

use std::fmt::Write as _;

use crate::{Frame, FrameKind, Metric, Reconciliation};

const WIDTH: f64 = 1200.0;
const PAD: f64 = 10.0;
const ROW: f64 = 22.0;
const HEADER: f64 = 92.0;
const MIN_TEXT_PX: f64 = 40.0;
const CHAR_PX: f64 = 7.0;

pub fn escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            c if (c as u32) < 0x20 && c != '\t' => o.push(' '),
            c => o.push(c),
        }
    }
    o
}

fn fill(kind: FrameKind) -> &'static str {
    match kind {
        FrameKind::Root => "#5b6170",
        FrameKind::Task => "#8a5a2b",
        FrameKind::Session => "#2f6db5",
        FrameKind::Turn => "#3f8f6b",
        FrameKind::Unattributed => "#9aa0a6",
        FrameKind::Agent => "#7a4fb0",
        FrameKind::Request => "#d9822b",
    }
}

fn kind_word(kind: FrameKind) -> &'static str {
    match kind {
        FrameKind::Root => "all",
        FrameKind::Task => "task",
        FrameKind::Session => "session",
        FrameKind::Turn => "turn",
        FrameKind::Unattributed => "unattributed",
        FrameKind::Agent => "subagent",
        FrameKind::Request => "request",
    }
}

pub fn group(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn pct(v: u64, total: u64) -> String {
    if total == 0 {
        "n/a".into()
    } else {
        format!("{:.1}%", v as f64 * 100.0 / total as f64)
    }
}

pub fn render_svg(
    tree: &Frame,
    metric: Metric,
    rec: &Reconciliation,
    banner: Option<&str>,
) -> String {
    let rows = tree.depth();
    let height = HEADER + rows as f64 * ROW + PAD * 2.0 + 18.0;
    let mut s = String::new();
    let title = format!("Token flame graph — {}", metric.label());
    let line1 = format!(
        "{} known {} across {} requests; {} requests with unknown value (zero width).",
        group(rec.tree_known),
        metric.label(),
        rec.requests,
        rec.tree_unknown_requests,
    );
    let line2 = format!(
        "{} known tokens unattributed to a turn. Conservation check: {}.",
        group(rec.unattributed_known),
        if rec.conserved { "passed" } else { "FAILED" }
    );
    let desc = format!("{line1} {line2}");
    let _ = write!(
        s,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="100%" viewBox="0 0 {w} {h}" role="img" aria-labelledby="t d" font-family="ui-monospace, Menlo, Consolas, monospace" font-size="12">
<title id="t">{title}</title>
<desc id="d">{desc}</desc>
<rect x="0" y="0" width="{w}" height="{h}" fill="#ffffff"/>
"##,
        w = WIDTH + PAD * 2.0,
        h = height,
        title = escape(&title),
        desc = escape(&desc),
    );
    let mut y = PAD + 16.0;
    if let Some(b) = banner {
        let _ = writeln!(
            s,
            r##"<text x="{PAD}" y="{y}" font-weight="bold" fill="#b00020">{}</text>"##,
            escape(b)
        );
        y += 18.0;
    }
    let _ = writeln!(
        s,
        r##"<text x="{PAD}" y="{y}" font-weight="bold" fill="#111">{}</text>"##,
        escape(&title)
    );
    y += 18.0;
    for line in [&line1, &line2] {
        let _ = writeln!(
            s,
            r##"<text x="{PAD}" y="{y}" fill="#333">{}</text>"##,
            escape(line)
        );
        y += 18.0;
    }

    let top = HEADER + PAD;
    let total = tree.value;
    let mut stack: Vec<(&Frame, usize, f64)> = vec![(tree, 0, PAD)];
    while let Some((f, depth, x)) = stack.pop() {
        let w = if total == 0 {
            if f.kind == FrameKind::Root {
                WIDTH
            } else {
                0.0
            }
        } else {
            f.value as f64 / total as f64 * WIDTH
        };
        if w >= 0.5 {
            let fy = top + depth as f64 * ROW;
            let dashed = if f.kind == FrameKind::Unattributed {
                r##" stroke="#333" stroke-dasharray="4 2""##
            } else {
                r##" stroke="#ffffff""##
            };
            let tip = format!(
                "{} {} | inclusive {} ({}) | self {} | requests {} | unknown-value requests {}{}",
                kind_word(f.kind),
                f.name,
                group(f.value),
                pct(f.value, total),
                group(f.self_value),
                f.requests,
                f.unknown_requests,
                f.first_timestamp_utc
                    .as_deref()
                    .map(|t| format!(" | first {t}"))
                    .unwrap_or_default()
            );
            let _ = write!(
                s,
                r#"<g><title>{}</title><rect x="{x:.2}" y="{fy:.2}" width="{w:.2}" height="{rh:.2}" fill="{}"{dashed}/>"#,
                escape(&tip),
                fill(f.kind),
                rh = ROW - 2.0
            );
            if w >= MIN_TEXT_PX {
                let max_chars = ((w - 6.0) / CHAR_PX).floor() as usize;
                let label = format!("{}: {} ({})", kind_word(f.kind), f.name, group(f.value));
                let label: String = if label.chars().count() > max_chars {
                    label
                        .chars()
                        .take(max_chars.saturating_sub(1))
                        .chain(['…'])
                        .collect()
                } else {
                    label
                };
                let _ = write!(
                    s,
                    r##"<text x="{:.2}" y="{:.2}" fill="#ffffff">{}</text>"##,
                    x + 3.0,
                    fy + ROW - 7.0,
                    escape(&label)
                );
            }
            s.push_str("</g>\n");
        }
        // Push children in reverse so they are drawn left-to-right.
        let mut cx = x;
        let mut kids = Vec::with_capacity(f.children.len());
        for c in &f.children {
            kids.push((c, depth + 1, cx));
            if total > 0 {
                cx += c.value as f64 / total as f64 * WIDTH;
            }
        }
        stack.extend(kids.into_iter().rev());
    }
    s.push_str("</svg>\n");
    s
}

/// Indented text table: the accessible alternative and reconciliation view.
pub fn render_text(tree: &Frame, metric: Metric, rec: &Reconciliation) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "Metric: {}", metric.label());
    let _ = writeln!(
        s,
        "{:<64} {:>14} {:>8} {:>14} {:>6} {:>8}",
        "frame", "inclusive", "share", "self", "reqs", "unknown"
    );
    let total = tree.value;
    tree.walk(0, &mut |f, d| {
        let name = format!("{}{} {}", "  ".repeat(d), kind_word(f.kind), f.name);
        let name: String = name.chars().take(64).collect();
        let _ = writeln!(
            s,
            "{:<64} {:>14} {:>8} {:>14} {:>6} {:>8}",
            name,
            group(f.value),
            pct(f.value, total),
            group(f.self_value),
            f.requests,
            f.unknown_requests
        );
    });
    let _ = writeln!(s);
    let _ = writeln!(s, "Reconciliation");
    let _ = writeln!(s, "  tree known total         {}", group(rec.tree_known));
    let _ = writeln!(s, "  direct sum of requests   {}", group(rec.direct_known));
    let _ = writeln!(
        s,
        "  unknown-value requests   {} (tree) / {} (direct)",
        rec.tree_unknown_requests, rec.direct_unknown_requests
    );
    let _ = writeln!(
        s,
        "  unattributed to a turn   {}",
        group(rec.unattributed_known)
    );
    let _ = writeln!(
        s,
        "  conserved                {}",
        if rec.conserved { "yes" } else { "NO" }
    );
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{build_tree, reconcile};
    use token_autopsy_air::{Provider, SourceMode, SourceRef, Usage};

    fn u(key: &str, model: &str, out: Option<u64>) -> Usage {
        Usage {
            request_key: key.into(),
            provider: Provider::ClaudeCode,
            session_id: "<script>alert(1)</script>".into(),
            agent_id: None,
            turn_id: Some("prompt:t&1".into()),
            timestamp_utc: Some("2026-11-01T00:00:00Z".into()),
            model: Some(model.into()),
            input_uncached: Some(1),
            input_cache_read: Some(2),
            input_cache_write: Some(3),
            output_total: out,
            reasoning_subset: None,
            raw_total: None,
            cache_write_1h: None,
            speed: None,
            inference_geo: None,
            source_mode: SourceMode::Snapshot,
            source_ref: SourceRef {
                source_id: "s".into(),
                record_offset: None,
                record_id: None,
                digest: None,
            },
            quality_flags: vec![],
        }
    }

    #[test]
    fn svg_escapes_hostile_names_and_has_no_script() {
        let us = vec![u("a", "\"><script>x</script>", Some(10)), u("b", "m", None)];
        let tree = build_tree(&us, Metric::Total, "all");
        let rec = reconcile(&tree, &us, Metric::Total);
        let svg = render_svg(&tree, Metric::Total, &rec, Some("DEMO"));
        assert!(!svg.to_lowercase().contains("<script"));
        assert!(svg.contains("&lt;script&gt;"));
        assert!(svg.contains("t&amp;1"));
        assert!(svg.contains("1 requests with unknown value"));
        assert!(svg.contains("Conservation check: passed"));
        assert!(
            !svg.contains("http://")
                || !svg
                    .replace("http://www.w3.org/2000/svg", "")
                    .contains("http://")
        );
    }

    #[test]
    fn empty_tree_renders() {
        let tree = build_tree(&[], Metric::Total, "all");
        let rec = reconcile(&tree, &[], Metric::Total);
        let svg = render_svg(&tree, Metric::Total, &rec, None);
        assert!(svg.starts_with("<svg") && svg.trim_end().ends_with("</svg>"));
        assert!(render_text(&tree, Metric::Total, &rec).contains("conserved                yes"));
    }
}
