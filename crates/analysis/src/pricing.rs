//! API-equivalent cost estimates (AGENTS.md §5.3).
//!
//! * Prices are decimal strings in a versioned JSON table with a source and
//!   date. They are parsed to integer micro-USD per million tokens. Costs are
//!   summed exactly in femto-USD (`u128`), so no floating point is involved.
//! * A request is priced only when every input is known: model in the
//!   table, every token part, the 5-minute/1-hour cache-write split, a priced
//!   speed and a known region. Anything else is N/A with a reason.
//! * This is a list-price estimate. It is not subscription spend and not a quota.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use token_autopsy_air::Usage;

pub const BUILTIN_TABLE: &str = include_str!("../assets/pricing/claude-2026-11.json");

/// Micro-USD per million tokens.
type Rate = u64;

#[derive(Debug, Clone, PartialEq)]
struct Rates {
    input: Rate,
    output: Rate,
    cache_read: Rate,
    cache_write_5m: Rate,
    cache_write_1h: Rate,
}

#[derive(Debug, Clone, PartialEq)]
struct ModelPrice {
    base: Rates,
    long_prompt: Option<(u64, Rates)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PriceTable {
    models: BTreeMap<String, ModelPrice>,
    /// Multiplier in thousandths (1.1 → 1100).
    geo_permille: BTreeMap<String, u64>,
    priced_speeds: Vec<String>,
    pub sources: Vec<String>,
    pub notes: Vec<String>,
}

#[derive(Deserialize)]
struct RawRates {
    input: String,
    output: String,
    cache_read: String,
    cache_write_5m: String,
    cache_write_1h: String,
}

#[derive(Deserialize)]
struct RawLong {
    over_input_tokens: u64,
    #[serde(flatten)]
    rates: RawRates,
}

#[derive(Deserialize)]
struct RawModel {
    model: String,
    #[serde(flatten)]
    rates: RawRates,
    long_prompt: Option<RawLong>,
}

#[derive(Deserialize)]
struct RawTable {
    schema: String,
    currency: String,
    unit: String,
    source: String,
    verified_on: String,
    #[serde(default)]
    notes: Vec<String>,
    models: Vec<RawModel>,
    #[serde(default)]
    geo_multipliers: BTreeMap<String, String>,
    #[serde(default)]
    priced_speeds: Vec<String>,
}

/// Parses a non-negative decimal with at most `scale` fraction digits into an
/// integer scaled by 10^scale. Rejects anything else (no rounding).
pub fn parse_decimal(s: &str, scale: u32) -> Result<u64, String> {
    let s = s.trim();
    let (int, frac) = s.split_once('.').unwrap_or((s, ""));
    let digits = |x: &str| !x.is_empty() && x.bytes().all(|c| c.is_ascii_digit());
    if !digits(int) || (!frac.is_empty() && !digits(frac)) || s.ends_with('.') {
        return Err(format!("not a decimal: {s:?}"));
    }
    if frac.len() > scale as usize {
        return Err(format!("too many decimal places: {s:?}"));
    }
    let mult = 10u64.pow(scale);
    let i: u64 = int.parse().map_err(|_| format!("out of range: {s:?}"))?;
    let f: u64 = if frac.is_empty() {
        0
    } else {
        frac.parse::<u64>().map_err(|e| e.to_string())? * 10u64.pow(scale - frac.len() as u32)
    };
    i.checked_mul(mult)
        .and_then(|v| v.checked_add(f))
        .ok_or_else(|| format!("out of range: {s:?}"))
}

fn rates(r: &RawRates) -> Result<Rates, String> {
    Ok(Rates {
        input: parse_decimal(&r.input, 6)?,
        output: parse_decimal(&r.output, 6)?,
        cache_read: parse_decimal(&r.cache_read, 6)?,
        cache_write_5m: parse_decimal(&r.cache_write_5m, 6)?,
        cache_write_1h: parse_decimal(&r.cache_write_1h, 6)?,
    })
}

impl PriceTable {
    pub fn builtin() -> Self {
        Self::from_json(BUILTIN_TABLE).expect("built-in price table is valid")
    }

    pub fn from_json(s: &str) -> Result<Self, String> {
        let raw: RawTable = serde_json::from_str(s).map_err(|e| format!("price table: {e}"))?;
        if raw.schema != "token-autopsy-prices/1"
            || raw.currency != "USD"
            || raw.unit != "per_million_tokens"
        {
            return Err("price table: unsupported schema, currency or unit (need token-autopsy-prices/1, USD, per_million_tokens)".into());
        }
        let mut models = BTreeMap::new();
        for m in &raw.models {
            let base = rates(&m.rates).map_err(|e| format!("{}: {e}", m.model))?;
            let long_prompt = match &m.long_prompt {
                Some(l) => Some((
                    l.over_input_tokens,
                    rates(&l.rates).map_err(|e| format!("{}: {e}", m.model))?,
                )),
                None => None,
            };
            models.insert(m.model.clone(), ModelPrice { base, long_prompt });
        }
        let mut geo_permille = BTreeMap::new();
        for (k, v) in &raw.geo_multipliers {
            geo_permille.insert(k.clone(), parse_decimal(v, 3)?);
        }
        Ok(PriceTable {
            models,
            geo_permille,
            priced_speeds: raw.priced_speeds,
            sources: vec![format!("{} (verified {})", raw.source, raw.verified_on)],
            notes: raw.notes,
        })
    }

    /// Adds or replaces models from another table (e.g. a user-supplied one).
    pub fn merge(&mut self, other: PriceTable) {
        self.models.extend(other.models);
        self.geo_permille.extend(other.geo_permille);
        for s in other.priced_speeds {
            if !self.priced_speeds.contains(&s) {
                self.priced_speeds.push(s);
            }
        }
        self.sources.extend(other.sources);
        self.notes.extend(other.notes);
    }

    pub fn has_model(&self, model: &str) -> bool {
        self.models.contains_key(model)
    }

    /// Cost of one request in femto-USD, or why it cannot be priced.
    pub fn price(&self, u: &Usage) -> Result<u128, &'static str> {
        let model = u.model.as_deref().ok_or("unknown_model")?;
        let mp = self.models.get(model).ok_or("no_price_for_model")?;
        if let Some(s) = &u.speed
            && !self.priced_speeds.iter().any(|p| p == s)
        {
            return Err("unpriced_speed");
        }
        let geo = match &u.inference_geo {
            None => 1000,
            Some(g) => *self.geo_permille.get(g).ok_or("unpriced_inference_geo")?,
        };
        let (uncached, read, write, out) = (
            u.input_uncached.ok_or("incomplete_usage")?,
            u.input_cache_read.ok_or("incomplete_usage")?,
            u.input_cache_write.ok_or("incomplete_usage")?,
            u.output_total.ok_or("incomplete_usage")?,
        );
        let w1h = if write == 0 {
            0
        } else {
            u.cache_write_1h.ok_or("cache_ttl_split_unknown")?
        };
        let w5m = write.checked_sub(w1h).ok_or("cache_ttl_split_unknown")?;
        let prompt = uncached + read + write;
        let r = match &mp.long_prompt {
            Some((threshold, long)) if prompt > *threshold => long,
            _ => &mp.base,
        };
        let pico: u128 = [
            (uncached, r.input),
            (read, r.cache_read),
            (w5m, r.cache_write_5m),
            (w1h, r.cache_write_1h),
            (out, r.output),
        ]
        .iter()
        .map(|&(t, rate)| u128::from(t) * u128::from(rate))
        .sum();
        Ok(pico * u128::from(geo)) // pico-USD × permille = femto-USD
    }
}

/// Formats femto-USD as dollars with 6 decimals (round half up).
pub fn format_usd(femto: u128) -> String {
    let micro = (femto + 500_000_000) / 1_000_000_000;
    format!("{}.{:06}", micro / 1_000_000, micro % 1_000_000)
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ModelCost {
    pub requests: u64,
    pub usd: String,
    #[serde(skip)]
    femto: u128,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct CostSummary {
    pub basis: &'static str,
    /// Sum over priced requests only. Read together with `coverage`.
    pub usd: String,
    /// "none" (nothing priced: `usd` is meaningless), "partial" or "complete".
    pub coverage: &'static str,
    pub priced_requests: u64,
    pub unpriced_requests: u64,
    pub unpriced_reasons: BTreeMap<String, u64>,
    pub by_model: BTreeMap<String, ModelCost>,
    /// Requests priced at the base rate because no region was reported.
    pub geo_not_reported: u64,
    pub sources: Vec<String>,
    pub notes: Vec<String>,
    #[serde(skip)]
    pub femto_usd: u128,
}

pub fn summarize(table: &PriceTable, usages: &[Usage]) -> CostSummary {
    let mut s = CostSummary {
        basis: "API-equivalent list price estimate (not subscription spend, not quota)",
        sources: table.sources.clone(),
        notes: table.notes.clone(),
        ..Default::default()
    };
    for u in usages {
        match table.price(u) {
            Ok(f) => {
                s.priced_requests += 1;
                s.femto_usd += f;
                if u.inference_geo.is_none() {
                    s.geo_not_reported += 1;
                }
                let m = s
                    .by_model
                    .entry(u.model.clone().unwrap_or_default())
                    .or_default();
                m.requests += 1;
                m.femto += f;
            }
            Err(reason) => {
                s.unpriced_requests += 1;
                *s.unpriced_reasons.entry(reason.to_owned()).or_default() += 1;
            }
        }
    }
    s.usd = format_usd(s.femto_usd);
    s.coverage = match (s.priced_requests, s.unpriced_requests) {
        (0, _) => "none",
        (_, 0) => "complete",
        _ => "partial",
    };
    for m in s.by_model.values_mut() {
        m.usd = format_usd(m.femto);
    }
    s
}

impl CostSummary {
    /// Human text that never shows an unpriced total as $0.
    pub fn display(&self) -> String {
        match self.coverage {
            "none" => "N/A".to_owned(),
            "partial" => format!(
                "${} (partial: {} requests N/A)",
                self.usd, self.unpriced_requests
            ),
            _ => format!("${}", self.usd),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use token_autopsy_air::{Provider, SourceMode, SourceRef};

    fn u(model: &str, parts: [Option<u64>; 4], w1h: Option<u64>) -> Usage {
        Usage {
            request_key: "k".into(),
            provider: Provider::ClaudeCode,
            session_id: "s".into(),
            agent_id: None,
            turn_id: None,
            timestamp_utc: None,
            model: Some(model.into()),
            input_uncached: parts[0],
            input_cache_read: parts[1],
            input_cache_write: parts[2],
            output_total: parts[3],
            reasoning_subset: None,
            raw_total: None,
            cache_write_1h: w1h,
            speed: Some("standard".into()),
            inference_geo: Some("global".into()),
            source_mode: SourceMode::Snapshot,
            source_ref: SourceRef {
                source_id: "x".into(),
                record_offset: None,
                record_id: None,
                digest: None,
            },
            quality_flags: vec![],
        }
    }

    #[test]
    fn decimals_parse_exactly() {
        assert_eq!(parse_decimal("4", 6), Ok(4_000_000));
        assert_eq!(parse_decimal("0.20", 6), Ok(200_000));
        assert_eq!(parse_decimal("0.125", 6), Ok(125_000));
        assert_eq!(parse_decimal("1.1", 3), Ok(1100));
        for bad in ["", ".5", "5.", "-1", "1e3", "0.1234567", "abc", "1.2.3"] {
            assert!(parse_decimal(bad, 6).is_err(), "{bad}");
        }
    }

    #[test]
    fn hand_computed_costs() {
        let t = PriceTable::builtin();
        // Opus 5.5: 10×4 + 5000×0.20 + 500×5 + 1500×8 + 400×20 = 23540 µUSD... per million → $0.023540
        let opus = u(
            "claude-opus-5-5",
            [Some(10), Some(5000), Some(2000), Some(400)],
            Some(1500),
        );
        assert_eq!(format_usd(t.price(&opus).unwrap()), "0.023540");
        // US-only region: ×1.1 → $0.025894
        let mut us = opus.clone();
        us.inference_geo = Some("us".into());
        assert_eq!(format_usd(t.price(&us).unwrap()), "0.025894");
        // Haiku 5.5 long prompt (150k > 100k): 150000×0.50 + 1000×2.50 → $0.077500
        let long = u(
            "claude-haiku-5-5",
            [Some(150_000), Some(0), Some(0), Some(1000)],
            None,
        );
        assert_eq!(format_usd(t.price(&long).unwrap()), "0.077500");
        // Haiku 5.5 short: 1000×0.10 + 100×0.50 → $0.000150
        let short = u(
            "claude-haiku-5-5",
            [Some(1000), Some(0), Some(0), Some(100)],
            None,
        );
        assert_eq!(format_usd(t.price(&short).unwrap()), "0.000150");
        // Exactly at the threshold stays on the base card.
        let edge = u(
            "claude-haiku-5-5",
            [Some(100_000), Some(0), Some(0), Some(0)],
            None,
        );
        assert_eq!(format_usd(t.price(&edge).unwrap()), "0.010000");
    }

    #[test]
    fn unknowns_are_never_priced() {
        let t = PriceTable::builtin();
        let base = u(
            "claude-opus-5-5",
            [Some(1), Some(1), Some(10), Some(1)],
            Some(4),
        );
        let cases: Vec<(Usage, &str)> = vec![
            (
                u("gpt-unknown", [Some(1), Some(1), Some(0), Some(1)], None),
                "no_price_for_model",
            ),
            (
                Usage {
                    model: None,
                    ..base.clone()
                },
                "unknown_model",
            ),
            (
                Usage {
                    speed: Some("fast".into()),
                    ..base.clone()
                },
                "unpriced_speed",
            ),
            (
                Usage {
                    inference_geo: Some("eu".into()),
                    ..base.clone()
                },
                "unpriced_inference_geo",
            ),
            (
                Usage {
                    input_cache_read: None,
                    ..base.clone()
                },
                "incomplete_usage",
            ),
            (
                Usage {
                    cache_write_1h: None,
                    ..base.clone()
                },
                "cache_ttl_split_unknown",
            ),
            (
                Usage {
                    cache_write_1h: Some(11),
                    ..base.clone()
                },
                "cache_ttl_split_unknown",
            ),
        ];
        for (usage, reason) in cases {
            assert_eq!(t.price(&usage), Err(reason));
        }
        // A zero write needs no split.
        assert!(
            t.price(&u(
                "claude-opus-5-5",
                [Some(1), Some(1), Some(0), Some(1)],
                None
            ))
            .is_ok()
        );
    }

    #[test]
    fn summary_separates_priced_and_unpriced_and_user_tables_merge() {
        let mut t = PriceTable::builtin();
        let a = u(
            "claude-opus-5-5",
            [Some(10), Some(5000), Some(2000), Some(400)],
            Some(1500),
        );
        let b = u(
            "my-model",
            [Some(1_000_000), Some(0), Some(0), Some(0)],
            None,
        );
        let s = summarize(&t, &[a.clone(), b.clone()]);
        assert_eq!(
            (s.priced_requests, s.unpriced_requests, s.usd.as_str()),
            (1, 1, "0.023540")
        );
        assert_eq!(s.display(), "$0.023540 (partial: 1 requests N/A)");
        assert_eq!(summarize(&t, std::slice::from_ref(&b)).display(), "N/A");
        assert_eq!(s.unpriced_reasons.get("no_price_for_model"), Some(&1));
        let user = r#"{"schema":"token-autopsy-prices/1","currency":"USD","unit":"per_million_tokens",
            "source":"my own rate card","verified_on":"2026-11-27",
            "models":[{"model":"my-model","input":"1.5","output":"3","cache_read":"0.15","cache_write_5m":"0","cache_write_1h":"0"}],
            "geo_multipliers":{},"priced_speeds":[]}"#;
        t.merge(PriceTable::from_json(user).unwrap());
        let s = summarize(&t, &[a, b]);
        assert_eq!((s.priced_requests, s.usd.as_str()), (2, "1.523540"));
        assert_eq!(s.display(), "$1.523540");
        assert_eq!(s.sources.len(), 2);
        assert!(PriceTable::from_json(&user.replace("USD", "EUR")).is_err());
    }
}
