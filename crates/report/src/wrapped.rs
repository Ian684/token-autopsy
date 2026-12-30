//! Wrapped: a period summary and a share card (AGENTS.md §3 Reports &
//! Wrapped, §8 Export).
//!
//! The card holds aggregates only: no session IDs, prompts, paths or repo
//! names. Unknown usage is counted, never shown as 0, and estimates are
//! marked. One layout (a list of rectangles and text runs) is drawn twice:
//! as SVG (text escaped) and as PNG (a built-in 5×7 pixel font, palette
//! image, deflate with run-length matches), so both always agree and no
//! image library or font file is needed.

use std::collections::BTreeMap;

use serde::Serialize;
use token_autopsy_air::{Tally, Usage, UsageTotals};
use token_autopsy_analysis::flamegraph::{escape, group};
use token_autopsy_analysis::pricing::{self, PriceTable};

// ---------- dates (UTC days) ----------

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// `YYYY-MM-DD` → day number, if valid.
pub fn parse_day(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let y: i64 = s[0..4].parse().ok()?;
    let m: i64 = s[5..7].parse().ok()?;
    let d: i64 = s[8..10].parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let n = days_from_civil(y, m, d);
    (civil_from_days(n) == (y, m, d)).then_some(n)
}

pub fn fmt_day(n: i64) -> String {
    let (y, m, d) = civil_from_days(n);
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn today() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
        .div_euclid(86_400)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PeriodKind {
    Week,
    Month,
    All,
}

impl PeriodKind {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "week" => Some(Self::Week),
            "month" => Some(Self::Month),
            "all" => Some(Self::All),
            _ => None,
        }
    }
}

/// Inclusive day range. Week = ISO week (Mon–Sun) containing `anchor`;
/// month = calendar month. `All` has no bounds.
pub fn period_bounds(kind: PeriodKind, anchor: i64) -> Option<(i64, i64)> {
    match kind {
        PeriodKind::Week => {
            // 1970-01-01 was a Thursday; Monday = 0.
            let dow = (anchor + 3).rem_euclid(7);
            Some((anchor - dow, anchor - dow + 6))
        }
        PeriodKind::Month => {
            let (y, m, _) = civil_from_days(anchor);
            let start = days_from_civil(y, m, 1);
            let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
            Some((start, days_from_civil(ny, nm, 1) - 1))
        }
        PeriodKind::All => None,
    }
}

fn day_of(ts: &Option<String>) -> Option<i64> {
    ts.as_deref().and_then(|t| t.get(..10)).and_then(parse_day)
}

// ---------- summary ----------

/// A finding reduced to what the card needs.
pub struct FindingLite {
    pub rule_id: String,
    pub high_confidence: bool,
    pub day: Option<String>,
}

pub struct Inputs<'a> {
    pub generator: String,
    pub demo: bool,
    pub kind: PeriodKind,
    pub anchor_day: i64,
    pub usages: &'a [Usage],
    pub findings: Vec<FindingLite>,
    pub prices: &'a PriceTable,
}

#[derive(Debug, Clone, Serialize)]
pub struct Period {
    pub kind: PeriodKind,
    pub start: Option<String>,
    pub end: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Day {
    pub day: String,
    pub requests: u64,
    pub total: Tally,
}

#[derive(Debug, Clone, Serialize)]
pub struct Wrapped {
    pub schema: &'static str,
    pub generator: String,
    pub data: &'static str,
    pub period: Period,
    pub sessions: u64,
    pub active_days: u64,
    pub usage: UsageTotals,
    /// Requests outside the period that had no timestamp (not counted).
    pub untimed_requests_excluded: u64,
    /// Cache-read share of input, over requests whose three input parts are all known.
    pub cache_read_share: Option<f64>,
    pub cache_share_basis_requests: u64,
    pub daily: Vec<Day>,
    pub busiest_day: Option<Day>,
    pub top_models: Vec<(String, u64)>,
    pub findings: u64,
    pub high_confidence_findings: u64,
    pub findings_by_rule: Vec<(String, u64)>,
    /// API-equivalent list-price estimate; None when nothing could be priced.
    pub cost_usd_estimate: Option<String>,
    pub cost_coverage: &'static str,
    pub previous_period_total: Option<Tally>,
    pub notes: Vec<String>,
}

pub fn build(inp: Inputs) -> Wrapped {
    let bounds = period_bounds(inp.kind, inp.anchor_day);
    let in_period = |d: Option<i64>| match (bounds, d) {
        (None, _) => true,
        (Some((a, b)), Some(d)) => a <= d && d <= b,
        (Some(_), None) => false,
    };
    let mut untimed = 0;
    let rows: Vec<&Usage> = inp
        .usages
        .iter()
        .filter(|u| {
            let d = day_of(&u.timestamp_utc);
            if bounds.is_some() && d.is_none() {
                untimed += 1;
            }
            in_period(d)
        })
        .collect();

    let mut usage = UsageTotals::default();
    let mut sessions = std::collections::BTreeSet::new();
    let mut daily: BTreeMap<i64, (u64, Tally)> = BTreeMap::new();
    let mut models: BTreeMap<String, u64> = BTreeMap::new();
    let (mut cr, mut inp_total, mut basis) = (0u64, 0u64, 0u64);
    for u in &rows {
        usage.add(u);
        sessions.insert((u.provider.as_str(), u.session_id.as_str()));
        if let Some(d) = day_of(&u.timestamp_utc) {
            let e = daily.entry(d).or_default();
            e.0 += 1;
            e.1.add(u.total());
        }
        *models
            .entry(u.model.clone().unwrap_or_else(|| "unknown model".into()))
            .or_default() += 1;
        if let (Some(a), Some(b), Some(c)) =
            (u.input_uncached, u.input_cache_read, u.input_cache_write)
        {
            cr += b;
            inp_total += a + b + c;
            basis += 1;
        }
    }
    // Every day of a bounded period appears, so empty days show as empty.
    let span = bounds.or_else(|| {
        let (a, b) = (daily.keys().next()?, daily.keys().next_back()?);
        (b - a <= 400).then_some((*a, *b))
    });
    if let Some((a, b)) = span {
        for d in a..=b {
            daily.entry(d).or_default();
        }
    }
    let daily: Vec<Day> = daily
        .into_iter()
        .map(|(d, (requests, total))| Day {
            day: fmt_day(d),
            requests,
            total,
        })
        .collect();
    let busiest_day = daily
        .iter()
        .filter(|d| d.requests > 0)
        .max_by(|a, b| a.total.known.cmp(&b.total.known).then(b.day.cmp(&a.day)))
        .cloned();
    let mut top_models: Vec<(String, u64)> = models.into_iter().collect();
    top_models.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    top_models.truncate(3);

    let mut by_rule: BTreeMap<String, u64> = BTreeMap::new();
    let (mut nf, mut nh) = (0, 0);
    for f in &inp.findings {
        let d = f
            .day
            .as_deref()
            .and_then(|t| t.get(..10))
            .and_then(parse_day);
        if !in_period(d) {
            continue;
        }
        nf += 1;
        nh += u64::from(f.high_confidence);
        *by_rule.entry(f.rule_id.clone()).or_default() += 1;
    }
    let mut findings_by_rule: Vec<(String, u64)> = by_rule.into_iter().collect();
    findings_by_rule.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));

    let owned: Vec<Usage> = rows.iter().map(|u| (*u).clone()).collect();
    let cost = pricing::summarize(inp.prices, &owned);
    let previous_period_total = bounds.map(|(a, b)| {
        let (pa, pb) = match inp.kind {
            PeriodKind::Month => {
                let prev = a - 1;
                period_bounds(PeriodKind::Month, prev).unwrap_or((prev, prev))
            }
            _ => (a - (b - a + 1), a - 1),
        };
        let mut t = Tally::default();
        for u in inp.usages {
            if day_of(&u.timestamp_utc).is_some_and(|d| pa <= d && d <= pb) {
                t.add(u.total());
            }
        }
        t
    });

    let mut notes = vec![
        "Aggregates only: no prompts, file paths, repository names or session IDs.".to_owned(),
        "Token counts come from the agents' own logs; requests with unknown usage are counted separately.".to_owned(),
        "Findings are rule-based candidates, not proven waste; their impact is not a saving.".to_owned(),
    ];
    if cost.coverage != "none" {
        notes.push(format!(
            "Cost is an API-equivalent list-price estimate ({} coverage), not what you paid.",
            cost.coverage
        ));
    }
    if sessions.len() < 3 {
        notes.push(format!(
            "Small sample: {} session(s) in this period.",
            sessions.len()
        ));
    }
    if untimed > 0 {
        notes.push(format!(
            "{untimed} request(s) without a timestamp are not in any period."
        ));
    }

    Wrapped {
        schema: "token-autopsy-wrapped/1",
        generator: inp.generator,
        data: if inp.demo { "DEMO" } else { "local" },
        period: Period {
            kind: inp.kind,
            start: bounds.map(|b| fmt_day(b.0)),
            end: bounds.map(|b| fmt_day(b.1)),
        },
        sessions: sessions.len() as u64,
        active_days: daily.iter().filter(|d| d.requests > 0).count() as u64,
        untimed_requests_excluded: untimed,
        cache_read_share: (basis > 0 && inp_total > 0).then_some(cr as f64 / inp_total as f64),
        cache_share_basis_requests: basis,
        usage,
        daily,
        busiest_day,
        top_models,
        findings: nf,
        high_confidence_findings: nh,
        findings_by_rule,
        cost_usd_estimate: (cost.coverage != "none").then(|| cost.usd.clone()),
        cost_coverage: cost.coverage,
        previous_period_total,
        notes,
    }
}

// ---------- layout ----------

pub const W: u32 = 1200;
pub const H: u32 = 630;

#[derive(Clone, Copy, PartialEq, Eq)]
enum C {
    Bg,
    Panel,
    Fg,
    Muted,
    Accent,
    Bar,
    Demo,
}

const PALETTE: [(C, [u8; 3], &str); 7] = [
    (C::Bg, [0x0d, 0x11, 0x17], "#0d1117"),
    (C::Panel, [0x16, 0x1b, 0x22], "#161b22"),
    (C::Fg, [0xe6, 0xed, 0xf3], "#e6edf3"),
    (C::Muted, [0x9d, 0xa7, 0xb3], "#9da7b3"),
    (C::Accent, [0x58, 0xa6, 0xff], "#58a6ff"),
    (C::Bar, [0x3f, 0xb9, 0x50], "#3fb950"),
    (C::Demo, [0xff, 0x7b, 0x8a], "#ff7b8a"),
];

fn idx(c: C) -> u8 {
    PALETTE.iter().position(|p| p.0 == c).unwrap_or(0) as u8
}
fn hex(c: C) -> &'static str {
    PALETTE.iter().find(|p| p.0 == c).map_or("#000", |p| p.2)
}

enum Op {
    Rect(i32, i32, i32, i32, C),
    /// x, y (top), pixel scale, colour, text
    Text(i32, i32, i32, C, String),
}

/// Characters that fit in `px` pixels at `scale` (6 px per glyph cell).
fn fit(s: &str, scale: i32, px: i32) -> String {
    let max = (px / (6 * scale)).max(1) as usize;
    let n = s.chars().count();
    if n <= max {
        s.to_owned()
    } else {
        let mut t: String = s.chars().take(max.saturating_sub(1)).collect();
        t.push('.');
        t
    }
}

fn tally_text(t: Tally) -> String {
    match (t.known, t.unknown_count) {
        (k, 0) => group(k),
        (0, u) => format!("Unknown ({u})"),
        (k, _) => group(k),
    }
}

fn layout(w: &Wrapped) -> Vec<Op> {
    let mut ops = vec![Op::Rect(0, 0, W as i32, H as i32, C::Bg)];
    let t = |x, y, s, c, text: &str, px: i32| Op::Text(x, y, s, c, fit(text, s, px));
    ops.push(t(60, 44, 4, C::Fg, "Token Autopsy Wrapped", 700));
    let period = match (&w.period.start, &w.period.end) {
        (Some(a), Some(b)) => format!(
            "{} {a} to {b} (UTC)",
            if w.period.kind == PeriodKind::Week {
                "Week"
            } else {
                "Month"
            }
        ),
        _ => "All time".to_owned(),
    };
    ops.push(t(60, 90, 3, C::Muted, &period, 700));
    if w.data == "DEMO" {
        ops.push(t(780, 50, 3, C::Demo, "DEMO - synthetic data", 380));
    }

    ops.push(t(60, 150, 9, C::Fg, &tally_text(w.usage.total), 1080));
    let sub = if w.usage.total.unknown_count > 0 {
        format!(
            "known tokens, plus {} request(s) with unknown usage",
            w.usage.total.unknown_count
        )
    } else {
        "known tokens".to_owned()
    };
    ops.push(t(60, 222, 3, C::Muted, &sub, 1080));

    let kpis = [
        ("Sessions", group(w.sessions)),
        ("Requests", group(w.usage.requests)),
        (
            "Cache read of input",
            w.cache_read_share
                .map_or("N/A".to_owned(), |s| format!("{:.0}%", s * 100.0)),
        ),
        (
            "List-price est.",
            w.cost_usd_estimate
                .as_ref()
                .map_or("N/A".to_owned(), |c| format!("${c}")),
        ),
    ];
    for (i, (label, value)) in kpis.iter().enumerate() {
        let x = 60 + i as i32 * 272;
        ops.push(Op::Rect(x, 270, 256, 110, C::Panel));
        ops.push(t(x + 16, 286, 2, C::Muted, label, 230));
        ops.push(t(x + 16, 318, 5, C::Fg, value, 230));
    }

    // Daily bars (left).
    ops.push(Op::Rect(60, 400, 600, 170, C::Panel));
    ops.push(t(76, 412, 2, C::Muted, "Known tokens per day (UTC)", 560));
    let days: Vec<&Day> = if w.daily.len() > 62 {
        w.daily[w.daily.len() - 62..].iter().collect()
    } else {
        w.daily.iter().collect()
    };
    let max = days.iter().map(|d| d.total.known).max().unwrap_or(0).max(1);
    if !days.is_empty() {
        let slot = 568 / days.len() as i32;
        let bw = (slot - 2).max(1);
        for (i, d) in days.iter().enumerate() {
            let h = ((d.total.known as f64 / max as f64) * 110.0).round() as i32;
            let h = if d.total.known > 0 { h.max(2) } else { 0 };
            if h > 0 {
                ops.push(Op::Rect(76 + i as i32 * slot, 550 - h, bw, h, C::Bar));
            }
        }
    }

    // Highlights (right).
    ops.push(Op::Rect(680, 400, 460, 170, C::Panel));
    let rule = w
        .findings_by_rule
        .first()
        .map_or("none".to_owned(), |(r, n)| format!("{r} x {n}"));
    let model = w
        .top_models
        .first()
        .map_or("-".to_owned(), |(m, n)| format!("{m} ({n})"));
    let busiest = w
        .busiest_day
        .as_ref()
        .map_or("-".to_owned(), |d| d.day.clone());
    for (i, (label, value)) in [
        ("Top waste rule (candidates)", rule),
        ("Top model (requests)", model),
        ("Busiest day", busiest),
    ]
    .iter()
    .enumerate()
    {
        let y = 414 + i as i32 * 52;
        ops.push(t(696, y, 2, C::Muted, label, 430));
        ops.push(t(696, y + 18, 3, C::Accent, value, 430));
    }

    ops.push(t(
        60,
        592,
        2,
        C::Muted,
        "Local-first. No prompts, paths or IDs. Findings are candidates; cost is an estimate.",
        1080,
    ));
    ops
}

/// The share card as SVG (1200×630), every text escaped.
pub fn render_svg(w: &Wrapped) -> String {
    let mut s = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" viewBox="0 0 {W} {H}" role="img" aria-label="Token Autopsy Wrapped">"#
    );
    for op in layout(w) {
        match op {
            Op::Rect(x, y, rw, rh, c) => s.push_str(&format!(
                r#"<rect x="{x}" y="{y}" width="{rw}" height="{rh}" rx="{}" fill="{}"/>"#,
                if rw < W as i32 && rh > 20 { 8 } else { 0 },
                hex(c)
            )),
            Op::Text(x, y, sc, c, text) => s.push_str(&format!(
                r#"<text x="{x}" y="{}" font-family="ui-monospace,Consolas,monospace" font-size="{}" fill="{}">{}</text>"#,
                y + 7 * sc,
                8 * sc,
                hex(c),
                escape(&text)
            )),
        }
    }
    s.push_str("</svg>");
    s
}

// ---------- PNG ----------

fn glyph(ch: char) -> [u8; 7] {
    let rows: [&str; 7] = match ch.to_ascii_uppercase() {
        'A' => [
            "01110", "10001", "10001", "11111", "10001", "10001", "10001",
        ],
        'B' => [
            "11110", "10001", "10001", "11110", "10001", "10001", "11110",
        ],
        'C' => [
            "01110", "10001", "10000", "10000", "10000", "10001", "01110",
        ],
        'D' => [
            "11110", "10001", "10001", "10001", "10001", "10001", "11110",
        ],
        'E' => [
            "11111", "10000", "10000", "11110", "10000", "10000", "11111",
        ],
        'F' => [
            "11111", "10000", "10000", "11110", "10000", "10000", "10000",
        ],
        'G' => [
            "01110", "10001", "10000", "10111", "10001", "10001", "01111",
        ],
        'H' => [
            "10001", "10001", "10001", "11111", "10001", "10001", "10001",
        ],
        'I' => [
            "01110", "00100", "00100", "00100", "00100", "00100", "01110",
        ],
        'J' => [
            "00111", "00010", "00010", "00010", "00010", "10010", "01100",
        ],
        'K' => [
            "10001", "10010", "10100", "11000", "10100", "10010", "10001",
        ],
        'L' => [
            "10000", "10000", "10000", "10000", "10000", "10000", "11111",
        ],
        'M' => [
            "10001", "11011", "10101", "10101", "10001", "10001", "10001",
        ],
        'N' => [
            "10001", "10001", "11001", "10101", "10011", "10001", "10001",
        ],
        'O' => [
            "01110", "10001", "10001", "10001", "10001", "10001", "01110",
        ],
        'P' => [
            "11110", "10001", "10001", "11110", "10000", "10000", "10000",
        ],
        'Q' => [
            "01110", "10001", "10001", "10001", "10101", "10010", "01101",
        ],
        'R' => [
            "11110", "10001", "10001", "11110", "10100", "10010", "10001",
        ],
        'S' => [
            "01111", "10000", "10000", "01110", "00001", "00001", "11110",
        ],
        'T' => [
            "11111", "00100", "00100", "00100", "00100", "00100", "00100",
        ],
        'U' => [
            "10001", "10001", "10001", "10001", "10001", "10001", "01110",
        ],
        'V' => [
            "10001", "10001", "10001", "10001", "10001", "01010", "00100",
        ],
        'W' => [
            "10001", "10001", "10001", "10101", "10101", "10101", "01010",
        ],
        'X' => [
            "10001", "10001", "01010", "00100", "01010", "10001", "10001",
        ],
        'Y' => [
            "10001", "10001", "01010", "00100", "00100", "00100", "00100",
        ],
        'Z' => [
            "11111", "00001", "00010", "00100", "01000", "10000", "11111",
        ],
        '0' => [
            "01110", "10001", "10011", "10101", "11001", "10001", "01110",
        ],
        '1' => [
            "00100", "01100", "00100", "00100", "00100", "00100", "01110",
        ],
        '2' => [
            "01110", "10001", "00001", "00010", "00100", "01000", "11111",
        ],
        '3' => [
            "11111", "00010", "00100", "00010", "00001", "10001", "01110",
        ],
        '4' => [
            "00010", "00110", "01010", "10010", "11111", "00010", "00010",
        ],
        '5' => [
            "11111", "10000", "11110", "00001", "00001", "10001", "01110",
        ],
        '6' => [
            "00110", "01000", "10000", "11110", "10001", "10001", "01110",
        ],
        '7' => [
            "11111", "00001", "00010", "00100", "01000", "01000", "01000",
        ],
        '8' => [
            "01110", "10001", "10001", "01110", "10001", "10001", "01110",
        ],
        '9' => [
            "01110", "10001", "10001", "01111", "00001", "00010", "01100",
        ],
        ' ' => ["00000"; 7],
        '.' | '…' => [
            "00000", "00000", "00000", "00000", "00000", "01100", "01100",
        ],
        ',' => [
            "00000", "00000", "00000", "00000", "01100", "00100", "01000",
        ],
        ':' => [
            "00000", "01100", "01100", "00000", "01100", "01100", "00000",
        ],
        ';' => [
            "00000", "01100", "01100", "00000", "01100", "00100", "01000",
        ],
        '-' | '−' | '–' | '·' => [
            "00000", "00000", "00000", "11111", "00000", "00000", "00000",
        ],
        '+' => [
            "00000", "00100", "00100", "11111", "00100", "00100", "00000",
        ],
        '%' => [
            "11000", "11001", "00010", "00100", "01000", "10011", "00011",
        ],
        '/' => [
            "00000", "00001", "00010", "00100", "01000", "10000", "00000",
        ],
        '(' => [
            "00010", "00100", "01000", "01000", "01000", "00100", "00010",
        ],
        ')' => [
            "01000", "00100", "00010", "00010", "00010", "00100", "01000",
        ],
        '$' => [
            "00100", "01111", "10100", "01110", "00101", "11110", "00100",
        ],
        '\'' => [
            "00100", "00100", "01000", "00000", "00000", "00000", "00000",
        ],
        '#' => [
            "01010", "01010", "11111", "01010", "11111", "01010", "01010",
        ],
        '=' => [
            "00000", "00000", "11111", "00000", "11111", "00000", "00000",
        ],
        '!' => [
            "00100", "00100", "00100", "00100", "00100", "00000", "00100",
        ],
        '_' => [
            "00000", "00000", "00000", "00000", "00000", "00000", "11111",
        ],
        '*' => [
            "00000", "00100", "10101", "01110", "10101", "00100", "00000",
        ],
        '<' => [
            "00010", "00100", "01000", "10000", "01000", "00100", "00010",
        ],
        '>' => [
            "01000", "00100", "00010", "00001", "00010", "00100", "01000",
        ],
        _ => [
            "01110", "10001", "00001", "00010", "00100", "00000", "00100",
        ], // '?'
    };
    let mut g = [0u8; 7];
    for (i, r) in rows.iter().enumerate() {
        g[i] = u8::from_str_radix(r, 2).unwrap_or(0);
    }
    g
}

fn raster(w: &Wrapped) -> Vec<u8> {
    let (wi, hi) = (W as i32, H as i32);
    let mut px = vec![idx(C::Bg); (W * H) as usize];
    let mut fill = |x: i32, y: i32, rw: i32, rh: i32, c: u8| {
        for yy in y.max(0)..(y + rh).min(hi) {
            for xx in x.max(0)..(x + rw).min(wi) {
                px[(yy * wi + xx) as usize] = c;
            }
        }
    };
    for op in layout(w) {
        match op {
            Op::Rect(x, y, rw, rh, c) => fill(x, y, rw, rh, idx(c)),
            Op::Text(x, y, sc, c, text) => {
                for (i, ch) in text.chars().enumerate() {
                    let g = glyph(ch);
                    let gx = x + i as i32 * 6 * sc;
                    for (row, bits) in g.iter().enumerate() {
                        for col in 0..5 {
                            if bits & (0b10000 >> col) != 0 {
                                fill(gx + col * sc, y + row as i32 * sc, sc, sc, idx(c));
                            }
                        }
                    }
                }
            }
        }
    }
    px
}

fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (n, t) in table.iter_mut().enumerate() {
        let mut c = n as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
        *t = c;
    }
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c = table[((c ^ u32::from(b)) & 0xFF) as usize] ^ (c >> 8);
    }
    c ^ 0xFFFF_FFFF
}

struct Bits {
    out: Vec<u8>,
    acc: u32,
    n: u32,
}

impl Bits {
    /// Writes `len` bits of `v`, least significant first.
    fn put(&mut self, v: u32, len: u32) {
        for i in 0..len {
            self.acc |= ((v >> i) & 1) << self.n;
            self.n += 1;
            if self.n == 8 {
                self.out.push(self.acc as u8);
                self.acc = 0;
                self.n = 0;
            }
        }
    }
    /// Writes a Huffman code (most significant bit first).
    fn code(&mut self, v: u32, len: u32) {
        for i in (0..len).rev() {
            self.put((v >> i) & 1, 1);
        }
    }
    fn finish(mut self) -> Vec<u8> {
        if self.n > 0 {
            self.out.push(self.acc as u8);
        }
        self.out
    }
}

fn lit(b: &mut Bits, v: u32) {
    match v {
        0..=143 => b.code(0x30 + v, 8),
        144..=255 => b.code(0x190 + v - 144, 9),
        256..=279 => b.code(v - 256, 7),
        _ => b.code(0xC0 + v - 280, 8),
    }
}

const LEN_BASE: [u32; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u32; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];

/// Deflate with one fixed-Huffman block; repeated bytes become
/// distance-1 matches. Flat images compress well with this alone.
pub fn deflate_rle(data: &[u8]) -> Vec<u8> {
    let mut b = Bits {
        out: Vec::new(),
        acc: 0,
        n: 0,
    };
    b.put(1, 1); // final block
    b.put(1, 2); // fixed Huffman
    let mut i = 0;
    while i < data.len() {
        if i > 0 && data[i] == data[i - 1] {
            let mut run = 0;
            while i + run < data.len() && data[i + run] == data[i - 1] && run < 258 {
                run += 1;
            }
            if run >= 3 {
                let k = LEN_BASE
                    .iter()
                    .rposition(|&x| x as usize <= run)
                    .unwrap_or(0);
                lit(&mut b, 257 + k as u32);
                b.put(run as u32 - LEN_BASE[k], LEN_EXTRA[k]);
                b.code(0, 5); // distance code 0 = distance 1
                i += run;
                continue;
            }
        }
        lit(&mut b, u32::from(data[i]));
        i += 1;
    }
    lit(&mut b, 256);
    b.finish()
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in data.chunks(5552) {
        for &x in chunk {
            a += u32::from(x);
            b += a;
        }
        a %= 65_521;
        b %= 65_521;
    }
    (b << 16) | a
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let mut c = kind.to_vec();
    c.extend_from_slice(data);
    out.extend_from_slice(&c);
    out.extend_from_slice(&crc32(&c).to_be_bytes());
}

/// The share card as PNG (1200×630, 8-bit palette). The pixel font has
/// Latin letters, digits and common symbols only.
pub fn render_png(w: &Wrapped) -> Vec<u8> {
    let px = raster(w);
    let mut raw = Vec::with_capacity(px.len() + H as usize);
    for row in px.chunks(W as usize) {
        raw.push(0); // filter: none
        raw.extend_from_slice(row);
    }
    let mut z = vec![0x78, 0x01];
    z.extend(deflate_rle(&raw));
    z.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&W.to_be_bytes());
    ihdr.extend_from_slice(&H.to_be_bytes());
    ihdr.extend_from_slice(&[8, 3, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    let plte: Vec<u8> = PALETTE.iter().flat_map(|p| p.1).collect();
    chunk(&mut out, b"PLTE", &plte);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

// ---------- CSV ----------

/// One CSV cell. Text that a spreadsheet could read as a formula
/// (`= + - @`, tab, CR) gets a leading `'`; cells with commas, quotes or
/// line breaks are quoted (RFC 4180).
pub fn csv_cell(s: &str) -> String {
    let mut v = s.to_owned();
    if v.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        v.insert(0, '\'');
    }
    if v.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", v.replace('"', "\"\""))
    } else {
        v
    }
}

pub fn csv_row(cells: &[String]) -> String {
    let mut s = cells
        .iter()
        .map(|c| csv_cell(c))
        .collect::<Vec<_>>()
        .join(",");
    s.push_str("\r\n");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_round_trip_and_periods() {
        for s in ["1970-01-01", "2000-02-29", "2026-11-28", "2026-12-31"] {
            assert_eq!(fmt_day(parse_day(s).unwrap()), s);
        }
        assert_eq!(parse_day("2026-02-30"), None);
        assert_eq!(parse_day("2026-13-01"), None);
        // 2026-11-28 is a Saturday: its ISO week is Mon 23 … Sun 29.
        let d = parse_day("2026-11-28").unwrap();
        let (a, b) = period_bounds(PeriodKind::Week, d).unwrap();
        assert_eq!(
            (fmt_day(a).as_str(), fmt_day(b).as_str()),
            ("2026-11-23", "2026-11-29")
        );
        let (a, b) = period_bounds(PeriodKind::Month, parse_day("2024-02-10").unwrap()).unwrap();
        assert_eq!(
            (fmt_day(a).as_str(), fmt_day(b).as_str()),
            ("2024-02-01", "2024-02-29")
        );
    }

    #[test]
    fn csv_cells_are_formula_safe() {
        assert_eq!(csv_cell("=HYPERLINK(\"x\")"), "\"'=HYPERLINK(\"\"x\"\")\"");
        assert_eq!(csv_cell("+1"), "'+1");
        assert_eq!(csv_cell("@sum"), "'@sum");
        assert_eq!(csv_cell("-2"), "'-2");
        assert_eq!(csv_cell("a,b"), "\"a,b\"");
        assert_eq!(csv_cell("plain"), "plain");
        assert_eq!(csv_row(&["a".into(), "1".into()]), "a,1\r\n");
    }

    #[test]
    fn adler_and_crc_match_known_values() {
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b"IEND"), 0xAE42_6082);
    }
}
