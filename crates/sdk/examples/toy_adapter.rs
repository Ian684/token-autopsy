//! Example converter: a made-up "toy agent" log to AIR JSONL.
//!
//! Toy log format, one request per line (comma-separated):
//! `timestamp,session,model,input,cached_input,output`
//! where `input` INCLUDES `cached_input` (as some providers report it) and
//! an empty field means "not reported".
//!
//! Run: `cargo run -p token-autopsy-sdk --example toy_adapter -- toy.log > out/toy.air.jsonl`
//! then `token-autopsy scan --agent air --path out --allow`.

use token_autopsy_sdk::{
    AirRecord, AirWriter, EventType, LogConverter, Provider, convert, event, usage,
};

#[derive(Default)]
pub struct ToyConverter {
    seen_sessions: std::collections::BTreeSet<String>,
    n: u64,
}

fn num(s: &str) -> Result<Option<u64>, String> {
    if s.trim().is_empty() {
        Ok(None) // not reported: unknown, never 0
    } else {
        s.trim()
            .parse()
            .map(Some)
            .map_err(|e| format!("{s:?}: {e}"))
    }
}

impl LogConverter for ToyConverter {
    fn name(&self) -> &str {
        "toy-agent/1"
    }
    fn convert_line(&mut self, line: &str, out: &mut Vec<AirRecord>) -> Result<(), String> {
        if line.starts_with('#') {
            return Ok(());
        }
        let f: Vec<&str> = line.split(',').collect();
        let [ts, session, model, input, cached, output] = f[..] else {
            return Err(format!("expected 6 fields, got {}", f.len()));
        };
        if self.seen_sessions.insert(session.to_owned()) {
            let mut e = event(
                Provider::Other,
                session,
                &format!("{session}:start"),
                EventType::SessionStart,
            );
            e.timestamp_utc = Some(ts.to_owned());
            out.push(AirRecord::Event(Box::new(e)));
        }
        self.n += 1;
        let mut u = usage(Provider::Other, session, &format!("{session}:{}", self.n));
        u.timestamp_utc = Some(ts.to_owned());
        u.model = Some(model.to_owned());
        let (input, cached) = (num(input)?, num(cached)?);
        // Split "input including cached" into mutually exclusive parts, only
        // when both are known. The toy format has no cache writes: the
        // converter knows that from the format spec, so 0 is correct here.
        u.input_cache_read = cached;
        u.input_uncached = match (input, cached) {
            (Some(i), Some(c)) if i >= c => Some(i - c),
            (Some(_), Some(_)) => return Err("cached input larger than input".into()),
            _ => None,
        };
        u.input_cache_write = Some(0);
        u.output_total = num(output)?;
        out.push(AirRecord::Usage(Box::new(u)));
        Ok(())
    }
}

fn main() {
    let path = std::env::args().nth(1).expect("usage: toy_adapter FILE");
    let text = std::fs::read_to_string(path).expect("read input");
    let mut w = AirWriter::new(std::io::stdout().lock());
    let (lines, records, failed) =
        convert(&mut ToyConverter::default(), &text, &mut w).expect("write");
    eprintln!("{lines} lines, {records} AIR records, {failed} failed");
}
