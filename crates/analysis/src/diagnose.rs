//! Waste Detection Engine, rules R01–R06 (AGENTS.md §6.3).
//!
//! Every finding carries evidence (event IDs plus observed facts),
//! counter-evidence, a confidence *level* with its basis (a statement about
//! evidence, not a probability), a separate severity, an impact that is
//! explicitly estimated and never called "savings", and limitations. Rules
//! abstain when key data is missing instead of guessing.
//!
//! "State-aware" means a repeat only counts when nothing that could change
//! the outcome happened in between: no compaction (new context epoch), no
//! write to the relevant file, an identical result fingerprint, and, for
//! failure loops, the same error signature. Each of these can be switched
//! off in [`Config`] for the E5 ablation.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use token_autopsy_air::{Usage, parse_rfc3339_ms};

pub const RULE_VERSION: &str = "0.3";

/// Thresholds are configurable starting points, not validated constants (§6.3).
#[derive(Debug, Clone, Serialize)]
pub struct Config {
    pub min_repeats: usize,
    pub window_ms: i64,
    pub window_events: usize,
    pub fail_loop_min: usize,
    pub storm_min: usize,
    pub poll_gap_ms: i64,
    pub bloat_min_requests: usize,
    pub bloat_min_tokens: u64,
    pub bloat_growth: f64,
    // Ablation switches (E5).
    pub use_epoch: bool,
    pub use_write_tracking: bool,
    pub use_result_fp: bool,
    pub use_error_sig: bool,
    /// Raise R03/R04 from medium to high confidence when the behaviour
    /// graph shows a state cycle over the same steps (P4-11).
    pub use_graph_evidence: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            min_repeats: 3,
            window_ms: 30 * 60_000,
            window_events: 100,
            fail_loop_min: 3,
            storm_min: 3,
            poll_gap_ms: 60_000,
            bloat_min_requests: 5,
            bloat_min_tokens: 150_000,
            bloat_growth: 2.0,
            use_epoch: true,
            use_write_tracking: true,
            use_result_fp: true,
            use_error_sig: true,
            use_graph_evidence: true,
        }
    }
}

/// One stored event, as the rules need it.
#[derive(Debug, Clone)]
pub struct DiagEvent {
    pub event_id: String,
    pub event_type: String,
    pub timestamp_utc: Option<String>,
    pub tool_call_id: Option<String>,
    pub request_id: Option<String>,
    pub payload: Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, Serialize)]
pub struct Impact {
    /// Rough context contribution of the redundant tool results (bytes / 4).
    /// Not provider accounting, and not a saving.
    pub estimated_context_tokens: Option<u64>,
    pub estimated: bool,
    pub unknown: bool,
    pub basis: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct Finding {
    pub finding_id: String,
    pub rule_id: &'static str,
    pub rule_name: &'static str,
    pub rule_version: &'static str,
    pub session_id: String,
    pub event_ids: Vec<String>,
    /// Events judged redundant (a subset of `event_ids`); used for impact union.
    pub redundant_event_ids: Vec<String>,
    pub evidence: Vec<String>,
    pub counterevidence: Vec<String>,
    pub time_window: (Option<String>, Option<String>),
    pub severity: Level,
    pub confidence_level: Level,
    pub confidence_basis: String,
    pub impact: Impact,
    pub recommendation_id: &'static str,
    pub limitations: Vec<String>,
}

#[derive(Debug, Clone, Default)]
struct Call {
    pos: usize,
    call_event: String,
    result_event: Option<String>,
    ts: Option<String>,
    ts_ms: Option<i64>,
    name: String,
    class: String,
    target: Option<String>,
    path: Option<String>,
    edit_fp: Option<String>,
    rev_fp: Option<String>,
    content_fp: Option<String>,
    result_fp: Option<String>,
    failed: Option<bool>,
    error_sig: Option<String>,
    error_class: Option<String>,
    bytes: Option<u64>,
    /// A shell command that may change files (scripts, redirection, file
    /// cmdlets): invisible as an edit, so it counts as a possible write.
    may_write: bool,
    /// Salted file-name fingerprints a writing shell command mentions.
    mentions: Vec<String>,
    /// Salted fingerprint of the read file's name.
    name_fp: Option<String>,
    /// Exit code 1 of this command means "no match" (rg, grep, findstr).
    exit1_ok: bool,
    /// Position of the result event, to tell a retry from a parallel call.
    result_pos: Option<usize>,
    /// The harness cut the output short; its original size in tokens.
    truncated_tokens: Option<u64>,
    /// The command only printed whole files.
    plain_read: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Marker {
    Compaction,
    UserRequest,
}

struct Session {
    calls: Vec<Call>,
    /// (position in the event stream, marker)
    markers: Vec<(usize, Marker, Option<i64>)>,
}

fn sv(p: &Value, k: &str) -> Option<String> {
    p.get(k).and_then(Value::as_str).map(str::to_owned)
}

fn build_session(events: &[DiagEvent]) -> Session {
    let mut calls: Vec<Call> = Vec::new();
    let mut by_id: HashMap<String, usize> = HashMap::new();
    let mut markers = Vec::new();
    for (pos, e) in events.iter().enumerate() {
        let ts_ms = e.timestamp_utc.as_deref().and_then(parse_rfc3339_ms);
        match e.event_type.as_str() {
            "TOOL_CALL" => {
                let p = &e.payload;
                let c = Call {
                    pos,
                    call_event: e.event_id.clone(),
                    ts: e.timestamp_utc.clone(),
                    ts_ms,
                    name: sv(p, "tool_name").unwrap_or_default(),
                    class: sv(p, "tool_class").unwrap_or_else(|| "other".into()),
                    target: sv(p, "target_fp"),
                    path: sv(p, "path_fp"),
                    edit_fp: sv(p, "edit_fp"),
                    rev_fp: sv(p, "reverse_edit_fp"),
                    content_fp: sv(p, "content_fp"),
                    may_write: p.get("may_write").and_then(Value::as_bool) == Some(true),
                    exit1_ok: p.get("exit1_ok").and_then(Value::as_bool) == Some(true),
                    mentions: p
                        .get("mentions")
                        .and_then(Value::as_array)
                        .map(|a| {
                            a.iter()
                                .filter_map(|v| v.as_str().map(str::to_owned))
                                .collect()
                        })
                        .unwrap_or_default(),
                    name_fp: sv(p, "name_fp"),
                    plain_read: p.get("plain_read").and_then(Value::as_bool) == Some(true),
                    ..Default::default()
                };
                if let Some(id) = &e.tool_call_id {
                    by_id.insert(id.clone(), calls.len());
                }
                calls.push(c);
            }
            "TOOL_RESULT" => {
                if let Some(i) = e.tool_call_id.as_ref().and_then(|id| by_id.get(id)) {
                    let c = &mut calls[*i];
                    let p = &e.payload;
                    c.result_event = Some(e.event_id.clone());
                    c.result_pos = Some(pos);
                    if p.get("truncated").and_then(Value::as_bool) == Some(true) {
                        c.truncated_tokens = p.get("original_tokens").and_then(Value::as_u64);
                    }
                    c.result_fp = sv(p, "result_fp");
                    c.failed = p.get("is_error").and_then(Value::as_bool);
                    if c.exit1_ok && p.get("exit_code").and_then(Value::as_i64) == Some(1) {
                        // A search that found nothing did not fail.
                        c.failed = Some(false);
                    }
                    c.error_sig = sv(p, "error_sig");
                    c.error_class = sv(p, "error_class");
                    c.bytes = p.get("result_bytes").and_then(Value::as_u64);
                }
            }
            "COMPACTION" => markers.push((pos, Marker::Compaction, ts_ms)),
            "USER_REQUEST" => markers.push((pos, Marker::UserRequest, ts_ms)),
            _ => {}
        }
    }
    Session { calls, markers }
}

fn finding_id(rule: &str, session: &str, ids: &[String]) -> String {
    let mut h = Sha256::new();
    h.update(rule.as_bytes());
    h.update([0]);
    h.update(session.as_bytes());
    for i in ids {
        h.update([0]);
        h.update(i.as_bytes());
    }
    h.finalize()
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn est_tokens(calls: &[&Call]) -> Impact {
    let bytes: Option<u64> = calls.iter().map(|c| c.bytes).sum();
    Impact {
        estimated_context_tokens: bytes.map(|b| b.div_ceil(4)),
        estimated: true,
        unknown: bytes.is_none(),
        basis: "result bytes / 4 of the redundant calls; not provider accounting",
    }
}

fn markers_between(s: &Session, a: usize, b: usize, kind: Marker) -> usize {
    let start = s.markers.partition_point(|m| m.0 <= a);
    s.markers[start..]
        .iter()
        .take_while(|m| m.0 < b)
        .filter(|(_, k, _)| *k == kind)
        .count()
}

#[allow(clippy::too_many_arguments)]
fn make(
    rule_id: &'static str,
    rule_name: &'static str,
    session: &str,
    members: &[&Call],
    redundant: &[&Call],
    evidence: Vec<String>,
    counter: Vec<String>,
    severity: Level,
    confidence: Level,
    basis: String,
    recommendation_id: &'static str,
    limitations: Vec<String>,
) -> Finding {
    let mut ids: Vec<String> = Vec::new();
    for c in members {
        ids.push(c.call_event.clone());
        if let Some(r) = &c.result_event {
            ids.push(r.clone());
        }
    }
    let redundant_ids = redundant
        .iter()
        .flat_map(|c| [Some(c.call_event.clone()), c.result_event.clone()])
        .flatten()
        .collect();
    Finding {
        finding_id: finding_id(rule_id, session, &ids),
        rule_id,
        rule_name,
        rule_version: RULE_VERSION,
        session_id: session.to_owned(),
        event_ids: ids,
        redundant_event_ids: redundant_ids,
        evidence,
        counterevidence: counter,
        time_window: (
            members.first().and_then(|c| c.ts.clone()),
            members.last().and_then(|c| c.ts.clone()),
        ),
        severity,
        confidence_level: confidence,
        confidence_basis: basis,
        impact: est_tokens(redundant),
        recommendation_id,
        limitations,
    }
}

/// Anchor the window at the first call. A chain of short gaps must not
/// keep a finding alive across unrelated work. Positions are in log order.
fn within_window(first: &Call, current: &Call, cfg: &Config) -> bool {
    current.pos - first.pos <= cfg.window_events
        && match (first.ts_ms, current.ts_ms) {
            (Some(a), Some(b)) => (0..=cfg.window_ms).contains(&b.saturating_sub(a)),
            _ => true,
        }
}

/// R01 (reads) and R02 (commands/searches): identical repeats with no state change.
fn repeats(s: &Session, sid: &str, cfg: &Config, out: &mut Vec<Finding>) {
    for (rule_id, rule_name, classes, rec) in [
        ("R01", "repeated_read", &["read"][..], "reuse_previous_read"),
        (
            "R02",
            "repeated_command",
            &["exec", "search"][..],
            "reuse_previous_result",
        ),
    ] {
        // State tokens.
        let mut epoch = 0usize;
        let mut global_writes = 0usize;
        // Writes through shell commands: the path is unknown, so they count
        // for every file.
        let mut shell_writes = 0usize;
        let mut name_writes: HashMap<String, usize> = HashMap::new();
        let mut path_writes: HashMap<String, usize> = HashMap::new();
        let mut groups: HashMap<String, (String, Vec<usize>)> = HashMap::new();
        let mut done: Vec<Vec<usize>> = Vec::new();
        let mut marker_i = 0;
        for (ci, c) in s.calls.iter().enumerate() {
            while marker_i < s.markers.len() && s.markers[marker_i].0 < c.pos {
                if cfg.use_epoch && s.markers[marker_i].1 == Marker::Compaction {
                    epoch += 1;
                }
                marker_i += 1;
            }
            if matches!(c.class.as_str(), "edit" | "write") {
                if cfg.use_write_tracking {
                    global_writes += 1;
                    if let Some(p) = &c.path {
                        *path_writes.entry(p.clone()).or_default() += 1;
                    }
                }
                continue;
            }
            let shell_write = cfg.use_write_tracking && c.class == "exec" && c.may_write;
            if !classes.contains(&c.class.as_str()) || c.failed == Some(true) {
                if shell_write {
                    global_writes += 1;
                    shell_writes += 1;
                    for n in &c.mentions {
                        *name_writes.entry(n.clone()).or_default() += 1;
                    }
                }
                continue;
            }
            let Some(target) = &c.target else {
                if shell_write {
                    global_writes += 1;
                    shell_writes += 1;
                    for n in &c.mentions {
                        *name_writes.entry(n.clone()).or_default() += 1;
                    }
                }
                continue;
            };
            let writes = if rule_id == "R01" {
                // A shell write counts for this file when it names the file,
                // or for any file when the read's content is not known
                // (identical known content means nothing changed it).
                let unknown = !cfg.use_result_fp || c.result_fp.is_none();
                (if unknown { shell_writes } else { 0 })
                    + c.name_fp
                        .as_ref()
                        .and_then(|n| name_writes.get(n))
                        .copied()
                        .unwrap_or(0)
                    + c.path
                        .as_ref()
                        .and_then(|p| path_writes.get(p))
                        .copied()
                        .unwrap_or(0)
            } else {
                global_writes
            };
            let result = if cfg.use_result_fp {
                c.result_fp.clone().unwrap_or_else(|| "?".into())
            } else {
                "*".into()
            };
            let state = format!("{epoch}|{writes}|{result}");
            let entry = groups
                .entry(target.clone())
                .or_insert_with(|| (state.clone(), vec![]));
            let within = entry
                .1
                .first()
                .is_none_or(|&f| within_window(&s.calls[f], c, cfg));
            if entry.0 != state || !within {
                let old = std::mem::take(&mut entry.1);
                if !old.is_empty() {
                    done.push(old);
                }
                entry.0 = state;
            }
            entry.1.push(ci);
            // Counted after grouping: the command's own write changes the
            // state for the next run.
            if shell_write {
                global_writes += 1;
                shell_writes += 1;
                for n in &c.mentions {
                    *name_writes.entry(n.clone()).or_default() += 1;
                }
            }
        }
        done.extend(
            groups
                .into_values()
                .map(|(_, v)| v)
                .filter(|v| !v.is_empty()),
        );
        done.sort();
        for g in done.into_iter().filter(|g| g.len() >= cfg.min_repeats) {
            // Dispatch order can differ from completion order. Only requests
            // started after an equivalent result arrived could have reused it.
            let Some((ready, anchor)) = g
                .iter()
                .filter_map(|&i| s.calls[i].result_pos.map(|pos| (pos, i)))
                .min()
            else {
                continue;
            };
            let split = g.partition_point(|&i| s.calls[i].pos <= ready);
            let later = &g[split..];
            if later.is_empty() || 1 + later.len() < cfg.min_repeats {
                continue;
            }
            let members: Vec<&Call> = std::iter::once(&s.calls[anchor])
                .chain(later.iter().map(|&i| &s.calls[i]))
                .collect();
            let unknown_result = members.iter().any(|c| c.result_fp.is_none());
            let mut evidence = vec![format!(
                "{} identical {} calls (same salted target fingerprint)",
                members.len(),
                members[0].name
            )];
            let mut checks = vec![];
            if cfg.use_epoch {
                checks.push("no compaction between them");
            }
            if cfg.use_write_tracking {
                checks.push(if rule_id == "R01" {
                    "no write to this file between them (edit tools or shell commands that may write)"
                } else {
                    "no file write between them (edit tools or shell commands that may write)"
                });
            }
            if cfg.use_result_fp && !unknown_result {
                checks.push("identical result fingerprint each time");
            }
            if !checks.is_empty() {
                evidence.push(format!("state unchanged: {}", checks.join(", ")));
            }
            evidence
                .push("A result for this target was recorded before each flagged repeat.".into());
            let mut counter = vec![];
            if split > 1 {
                counter.push(format!("{} overlapping call(s) excluded from the count and impact because no matching result was available yet.", split - 1));
            }
            let mut conf = if unknown_result || !cfg.use_result_fp {
                Level::Medium
            } else {
                Level::High
            };
            let basis = if conf == Level::High {
                "all repeats observed with identical target and result fingerprints and no state change between".to_owned()
            } else {
                "result fingerprint missing for some repeats; content equality not confirmed"
                    .to_owned()
            };
            // Polling: spaced identical runs with nothing else in between.
            // Consecutive indices rule out intervening tool calls without
            // scanning the session again for every pair.
            if rule_id == "R02"
                && later.iter().enumerate().all(|(n, &i)| i == anchor + n + 1)
                && members.windows(2).all(|w| {
                    w[0].ts_ms
                        .zip(w[1].ts_ms)
                        .is_some_and(|(a, b)| b.saturating_sub(a) >= cfg.poll_gap_ms)
                })
            {
                counter.push(
                    "runs are spaced out with nothing in between: may be deliberate polling".into(),
                );
                conf = Level::Low;
            }
            let user_between = markers_between(
                s,
                members[0].pos,
                members[members.len() - 1].pos,
                Marker::UserRequest,
            );
            if user_between > 0 {
                counter.push(format!(
                    "{user_between} user message(s) in between: the request may have changed"
                ));
                conf = conf.min(Level::Medium);
            }
            let severity = if members.len() >= 5 {
                Level::Medium
            } else {
                Level::Low
            };
            out.push(make(
                rule_id,
                rule_name,
                sid,
                &members,
                &members[1..],
                evidence,
                counter,
                severity,
                conf,
                basis,
                rec,
                vec!["Log order establishes when a result was recorded. It cannot prove the agent saw it or that reuse was appropriate.".into()],
            ));
        }
    }
}

/// R03: edit → run → same error, repeatedly.
fn failure_loops(s: &Session, sid: &str, cfg: &Config, out: &mut Vec<Finding>) {
    // Per command target: current run of same-signature failures.
    struct Run {
        sig: String,
        members: Vec<usize>,
        edits_between: Vec<usize>,
        last_pos: usize,
        last_ms: Option<i64>,
    }
    let mut runs: HashMap<String, Run> = HashMap::new();
    let mut finished: Vec<Run> = Vec::new();
    for (ci, c) in s.calls.iter().enumerate() {
        if c.class != "exec" {
            continue;
        }
        let Some(target) = c.target.clone() else {
            continue;
        };
        match c.failed {
            Some(true) => {
                let sig = if cfg.use_error_sig {
                    match &c.error_sig {
                        Some(sg) => sg.clone(),
                        None => continue, // abstain: cannot tell if it is the same error
                    }
                } else {
                    "*".into()
                };
                let edits_since = |from: usize| -> usize {
                    s.calls
                        .iter()
                        .filter(|e| {
                            e.pos > from
                                && e.pos < c.pos
                                && matches!(e.class.as_str(), "edit" | "write")
                        })
                        .count()
                };
                // Attempts hours or days apart, or across a compaction, belong
                // to separate pieces of work, not one loop.
                let close = |r: &Run| {
                    let in_time = match (r.last_ms, c.ts_ms) {
                        (Some(a), Some(b)) => b - a <= cfg.window_ms,
                        _ => true,
                    };
                    in_time
                        && (!cfg.use_epoch
                            || markers_between(s, r.last_pos, c.pos, Marker::Compaction) == 0)
                };
                match runs.get_mut(&target) {
                    Some(r) if r.sig == sig && close(r) && edits_since(r.last_pos) > 0 => {
                        r.edits_between.push(edits_since(r.last_pos));
                        r.members.push(ci);
                        r.last_pos = c.pos;
                        r.last_ms = c.ts_ms;
                    }
                    Some(r) if r.sig == sig && close(r) => {
                        // Rerun without any change: a retry, not a fix attempt (R06 territory).
                        r.last_pos = c.pos;
                        r.last_ms = c.ts_ms;
                    }
                    _ => {
                        if let Some(old) = runs.insert(
                            target,
                            Run {
                                sig,
                                members: vec![ci],
                                edits_between: vec![],
                                last_pos: c.pos,
                                last_ms: c.ts_ms,
                            },
                        ) {
                            finished.push(old);
                        }
                    }
                }
            }
            Some(false) => {
                if let Some(old) = runs.remove(&target) {
                    finished.push(old);
                }
            }
            None => {}
        }
    }
    finished.extend(runs.into_values());
    finished.sort_by_key(|r| r.members[0]);
    for r in finished
        .into_iter()
        .filter(|r| r.members.len() >= cfg.fail_loop_min)
    {
        let members: Vec<&Call> = r.members.iter().map(|&i| &s.calls[i]).collect();
        let class = members[0]
            .error_class
            .clone()
            .unwrap_or_else(|| "unknown".into());
        let evidence = vec![
            format!("{} runs of the same command failed", members.len()),
            if cfg.use_error_sig {
                format!("same normalized error signature every time (class: {class})")
            } else {
                "error signature not compared (ablation)".into()
            },
            format!("edits between attempts: {:?}", r.edits_between),
        ];
        let mut counter = vec![];
        let user_between = markers_between(
            s,
            members[0].pos,
            members[members.len() - 1].pos,
            Marker::UserRequest,
        );
        let mut conf = if cfg.use_error_sig {
            Level::High
        } else {
            Level::Medium
        };
        if user_between > 0 {
            counter.push(format!(
                "{user_between} user message(s) in between: new information may have arrived"
            ));
            conf = Level::Medium;
        }
        out.push(make(
            "R03",
            "failure_loop",
            sid,
            &members,
            &members[1..],
            evidence,
            counter,
            if members.len() >= 4 {
                Level::High
            } else {
                Level::Medium
            },
            conf,
            "same command, same error signature, with edits between each attempt and no success"
                .into(),
            "rediagnose_before_next_edit",
            vec![
                "Edits are observed, but whether each one tested a new hypothesis is not visible."
                    .into(),
            ],
        ));
    }
}

/// R04: a change is undone (A→B→A).
fn oscillations(s: &Session, sid: &str, _cfg: &Config, out: &mut Vec<Finding>) {
    let mut edits: Vec<usize> = Vec::new();
    let mut contents: HashMap<String, Vec<usize>> = HashMap::new();
    let mut reverts: BTreeMap<String, Vec<(usize, usize)>> = BTreeMap::new(); // path → (original, revert)
    for (ci, c) in s.calls.iter().enumerate() {
        if !matches!(c.class.as_str(), "edit" | "write") || c.failed == Some(true) {
            continue;
        }
        let Some(path) = c.path.clone() else { continue };
        if let Some(fwd) = &c.edit_fp
            && let Some(&orig) = edits.iter().rev().find(|&&e| {
                s.calls[e].path.as_ref() == Some(&path) && s.calls[e].rev_fp.as_ref() == Some(fwd)
            })
        {
            reverts.entry(path.clone()).or_default().push((orig, ci));
        }
        if let Some(cfp) = &c.content_fp {
            let prior = contents.entry(path.clone()).or_default();
            if let Some(&orig) = prior
                .iter()
                .rev()
                .find(|&&p| s.calls[p].content_fp.as_ref() == Some(cfp))
            {
                let changed_between = s.calls[orig + 1..ci].iter().any(|e| {
                    e.path.as_ref() == Some(&path) && matches!(e.class.as_str(), "edit" | "write")
                });
                if changed_between {
                    reverts.entry(path.clone()).or_default().push((orig, ci));
                }
            }
            prior.push(ci);
        }
        edits.push(ci);
    }
    for (_, pairs) in reverts {
        let mut idx: BTreeSet<usize> = BTreeSet::new();
        for (a, b) in &pairs {
            idx.insert(*a);
            idx.insert(*b);
        }
        let members: Vec<&Call> = idx.iter().map(|&i| &s.calls[i]).collect();
        let redundant: Vec<&Call> = pairs.iter().map(|(_, b)| &s.calls[*b]).collect();
        let user_between = pairs
            .iter()
            .map(|(a, b)| markers_between(s, s.calls[*a].pos, s.calls[*b].pos, Marker::UserRequest))
            .sum::<usize>();
        let mut counter = vec![];
        let mut conf = if pairs.len() >= 2 {
            Level::High
        } else {
            Level::Medium
        };
        if user_between > 0 {
            counter.push(format!("{user_between} user message(s) between change and undo: the requirement may have changed"));
            conf = Level::Low;
        }
        out.push(make(
            "R04",
            "edit_oscillation",
            sid,
            &members,
            &redundant,
            vec![
                format!("{} change(s) to one file were later undone exactly", pairs.len()),
                "undo detected by matching the reverse edit fingerprint or a return to an earlier content fingerprint".into(),
            ],
            counter,
            if pairs.len() >= 2 { Level::Medium } else { Level::Low },
            conf,
            if pairs.len() >= 2 {
                "the same file returned to an earlier state more than once".into()
            } else {
                "a single exact undo; may be a deliberate experiment or rollback".into()
            },
            "decide_before_editing",
            vec!["Edits made through shell commands are not seen; only edit/write tools are.".into()],
        ));
    }
}

/// R05: input context keeps growing within one context epoch (heuristic, low confidence).
fn context_bloat(s: &Session, sid: &str, usages: &[Usage], cfg: &Config, out: &mut Vec<Finding>) {
    let compactions: Vec<i64> = s
        .markers
        .iter()
        .filter(|m| m.1 == Marker::Compaction)
        .filter_map(|m| m.2)
        .collect();
    let mut rows: Vec<(i64, &Usage)> = usages
        .iter()
        .filter(|u| u.agent_id.is_none())
        .filter_map(|u| {
            u.timestamp_utc
                .as_deref()
                .and_then(parse_rfc3339_ms)
                .map(|t| (t, u))
        })
        .collect();
    rows.sort_by_key(|r| r.0);
    let mut epochs: Vec<Vec<(i64, &Usage)>> = vec![vec![]];
    for r in rows {
        let new_epoch = epochs.last().and_then(|e| e.last()).is_some_and(|prev| {
            (cfg.use_epoch && compactions.iter().any(|&c| c > prev.0 && c <= r.0))
                || prev.1.model != r.1.model
        });
        if new_epoch {
            epochs.push(vec![]);
        }
        epochs.last_mut().expect("non-empty").push(r);
    }
    for e in epochs {
        let sizes: Vec<u64> = e.iter().filter_map(|(_, u)| u.input_total()).collect();
        if sizes.len() < cfg.bloat_min_requests {
            continue;
        }
        let (first, peak) = (sizes[0], *sizes.iter().max().expect("non-empty"));
        if peak < cfg.bloat_min_tokens || (peak as f64) < (first.max(1) as f64) * cfg.bloat_growth {
            continue;
        }
        let jump = sizes
            .windows(2)
            .map(|w| w[1].saturating_sub(w[0]))
            .max()
            .unwrap_or(0);
        let last_ts = e.last().map(|r| r.0).unwrap_or(0);
        let compacted_later = compactions.iter().any(|&c| c > last_ts);
        let mut counter =
            vec!["long tasks grow context normally; growth alone is not waste".to_owned()];
        if compacted_later {
            counter.push("context was compacted later in the session".into());
        }
        let keys: Vec<String> = e.iter().map(|(_, u)| u.request_key.clone()).collect();
        out.push(Finding {
            finding_id: finding_id("R05", sid, &keys),
            rule_id: "R05",
            rule_name: "context_growth",
            rule_version: RULE_VERSION,
            session_id: sid.to_owned(),
            event_ids: vec![],
            redundant_event_ids: vec![],
            evidence: vec![
                format!(
                    "{} requests in one context epoch (same model, no compaction)",
                    sizes.len()
                ),
                format!(
                    "input context grew from {first} to {peak} tokens ({:.1}×)",
                    peak as f64 / first.max(1) as f64
                ),
                format!("largest single-step increase: {jump} tokens"),
            ],
            counterevidence: counter,
            time_window: (
                e.first().and_then(|r| r.1.timestamp_utc.clone()),
                e.last().and_then(|r| r.1.timestamp_utc.clone()),
            ),
            severity: if peak >= 300_000 {
                Level::Medium
            } else {
                Level::Low
            },
            confidence_level: Level::Low,
            confidence_basis:
                "heuristic on request sizes only; what filled the context is not visible".into(),
            impact: Impact {
                estimated_context_tokens: None,
                estimated: true,
                unknown: true,
                basis: "not attributable: prompt parts are not visible",
            },
            recommendation_id: "compact_or_split_task",
            limitations: vec![
                "Cannot split the prompt into its parts; this is a candidate only.".into(),
            ],
        });
    }
}

/// Slide only an unfinished failure group. Once it reaches the threshold,
/// close it as a unit so two findings cannot charge the same attempts.
fn expire_attempts(group: &mut Vec<usize>, s: &Session, current: &Call, cfg: &Config) -> bool {
    if group
        .first()
        .is_none_or(|&i| within_window(&s.calls[i], current, cfg))
    {
        return false;
    }
    if group.len() >= cfg.storm_min {
        return true;
    }
    group.retain(|&i| within_window(&s.calls[i], current, cfg));
    group.is_empty()
}

/// R06: the same tool keeps failing with no change in between.
fn failure_storms(s: &Session, sid: &str, cfg: &Config, out: &mut Vec<Finding>) {
    let mut streak: Vec<usize> = Vec::new();
    let mut key: Option<(String, Option<String>)> = None;
    let flush = |streak: &mut Vec<usize>, recovered: Option<usize>, out: &mut Vec<Finding>| {
        if streak.len() >= cfg.storm_min {
            let members: Vec<&Call> = streak.iter().map(|&i| &s.calls[i]).collect();
            let gaps: Vec<i64> = members
                .windows(2)
                .filter_map(|w| w[0].ts_ms.zip(w[1].ts_ms).map(|(a, b)| b - a))
                .collect();
            let backoff = gaps.len() >= 2 && gaps.windows(2).all(|g| g[1] > g[0]);
            let mut counter = vec![];
            let conf = match recovered {
                Some(_) if backoff => {
                    counter.push("retries were spaced with increasing delays and then succeeded: likely a transient fault with backoff".into());
                    Level::Low
                }
                Some(_) => {
                    counter.push(
                        "the tool succeeded afterwards: the failures may have been transient"
                            .into(),
                    );
                    Level::Medium
                }
                None => Level::High,
            };
            out.push(make(
                "R06",
                "tool_failure_storm",
                sid,
                &members,
                &members[1..],
                vec![
                    format!(
                        "{} consecutive failures of {} with the same error, each sent after the previous one failed",
                        members.len(),
                        members[0].name
                    ),
                    format!(
                        "error class: {}",
                        members[0]
                            .error_class
                            .clone()
                            .unwrap_or_else(|| "unknown".into())
                    ),
                    "no edit or write between the failures".into(),
                ],
                counter,
                if members.len() >= 5 {
                    Level::Medium
                } else {
                    Level::Low
                },
                conf,
                "consecutive failures of one tool without any change in between".into(),
                "stop_and_check_environment",
                vec![
                    "A failure is whatever the log marks as an error or a non-zero exit code."
                        .into(),
                ],
            ));
        }
        streak.clear();
    };
    for (ci, c) in s.calls.iter().enumerate() {
        let compacted = cfg.use_epoch
            && streak.first().is_some_and(|&first| {
                markers_between(s, s.calls[first].pos, c.pos, Marker::Compaction) > 0
            });
        if compacted || expire_attempts(&mut streak, s, c, cfg) {
            flush(&mut streak, None, out);
            key = None;
        }
        if matches!(c.class.as_str(), "edit" | "write") {
            flush(&mut streak, None, out);
            key = None;
            continue;
        }
        match c.failed {
            Some(true) => {
                // Calls sent together, before the previous failure came back,
                // are a parallel batch, not a retry: the agent could not have
                // reacted to the failure yet.
                if let Some(&prev) = streak.last()
                    && s.calls[prev].result_pos.is_none_or(|rp| c.pos < rp)
                {
                    continue;
                }
                let k = (
                    c.name.clone(),
                    if cfg.use_error_sig {
                        c.error_sig.clone().or_else(|| c.error_class.clone())
                    } else {
                        None
                    },
                );
                if key.as_ref() != Some(&k) {
                    flush(&mut streak, None, out);
                    key = Some(k);
                }
                streak.push(ci);
            }
            Some(false) if key.as_ref().is_some_and(|k| k.0 == c.name) => {
                flush(&mut streak, Some(ci), out);
                key = None;
            }
            _ => {}
        }
    }
    flush(&mut streak, None, out);
}

/// R06, non-consecutive form: the same command keeps failing with the same
/// error in one context epoch, each attempt sent after the previous failure
/// came back, with no edit or possible write in between, even though other
/// commands succeed between the attempts. The consecutive form above misses
/// this because any success resets its streak.
fn repeated_known_failures(s: &Session, sid: &str, cfg: &Config, out: &mut Vec<Finding>) {
    struct Run {
        members: Vec<usize>,
    }
    let mut runs: HashMap<(String, String), Run> = HashMap::new();
    let mut finished: Vec<Vec<usize>> = Vec::new();
    let mut marker_i = 0;
    for (ci, c) in s.calls.iter().enumerate() {
        // A compaction starts a new context: the agent may no longer know.
        let mut compacted = false;
        while marker_i < s.markers.len() && s.markers[marker_i].0 < c.pos {
            compacted |= cfg.use_epoch && s.markers[marker_i].1 == Marker::Compaction;
            marker_i += 1;
        }
        let changes_state = matches!(c.class.as_str(), "edit" | "write")
            || (cfg.use_write_tracking && c.class == "exec" && c.may_write);
        if compacted || changes_state {
            finished.extend(runs.drain().map(|(_, r)| r.members));
            if changes_state {
                continue;
            }
        }
        if c.class != "exec" {
            continue;
        }
        let Some(target) = c.target.clone() else {
            continue;
        };
        match c.failed {
            Some(true) => {
                let Some(sig) = c.error_sig.clone() else {
                    continue; // abstain: cannot tell it is the same error
                };
                let key = (target, sig);
                let fresh = match runs.get_mut(&key) {
                    Some(r) => {
                        let prev = &s.calls[*r.members.last().expect("non-empty")];
                        let after_result = prev.result_pos.is_some_and(|rp| c.pos > rp);
                        if !after_result {
                            continue; // parallel copy, not a retry
                        }
                        expire_attempts(&mut r.members, s, c, cfg)
                    }
                    None => true,
                };
                if fresh {
                    if let Some(old) = runs.remove(&key) {
                        finished.push(old.members);
                    }
                    runs.insert(key, Run { members: vec![ci] });
                } else if let Some(r) = runs.get_mut(&key) {
                    r.members.push(ci);
                }
            }
            Some(false) => {
                // The same command succeeded: whatever was wrong was fixed.
                let done: Vec<(String, String)> =
                    runs.keys().filter(|k| k.0 == target).cloned().collect();
                for k in done {
                    if let Some(r) = runs.remove(&k) {
                        finished.push(r.members);
                    }
                }
            }
            None => {}
        }
    }
    finished.extend(runs.into_values().map(|r| r.members));
    finished.sort();
    for g in finished.into_iter().filter(|g| g.len() >= cfg.storm_min) {
        let members: Vec<&Call> = g.iter().map(|&i| &s.calls[i]).collect();
        let (first, last) = (members[0].pos, members[members.len() - 1].pos);
        // Successes of other commands in between are what makes this form
        // different; without any, the consecutive form already reports it.
        let others_succeeded = s.calls[g[0] + 1..=g[g.len() - 1]]
            .iter()
            .any(|o| o.failed == Some(false));
        if !others_succeeded {
            continue;
        }
        let gaps: Vec<i64> = members
            .windows(2)
            .filter_map(|w| w[0].ts_ms.zip(w[1].ts_ms).map(|(a, b)| b - a))
            .collect();
        let mut counter = vec![];
        let mut conf = Level::High;
        if !gaps.is_empty() && gaps.iter().all(|&g| g >= cfg.poll_gap_ms) {
            counter.push(
                "attempts are a minute or more apart: may be waiting for something external (a server or job) to come up"
                    .into(),
            );
            conf = Level::Low;
        }
        let user_between = markers_between(s, first, last, Marker::UserRequest);
        if user_between > 0 {
            counter.push(format!(
                "{user_between} user message(s) in between: the user may have asked for another try"
            ));
            conf = conf.min(Level::Medium);
        }
        out.push(make(
            "R06",
            "tool_failure_storm",
            sid,
            &members,
            &members[1..],
            vec![
                format!(
                    "the same command failed {} times with the same error in one context epoch",
                    members.len()
                ),
                "each attempt was sent after the previous failure came back".into(),
                "no edit or possible write between the attempts; other commands succeeded in between"
                    .into(),
            ],
            counter,
            if members.len() >= 5 {
                Level::Medium
            } else {
                Level::Low
            },
            conf,
            "a known failure re-sent without any change that could fix it".into(),
            "stop_and_check_environment",
            vec![
                "Writes are inferred from tool names and command text; a command that changed the environment in a way not visible here can make a retry reasonable."
                    .into(),
            ],
        ));
    }
}

/// R09 thresholds: the shown part fills at least this many tokens of context
/// (about 16 KB of text), and the original was at least twice as large.
const OVERSIZED_MIN_SHOWN_TOKENS: u64 = 4_000;

/// R09: a tool output so large that the agent's own harness cut it short
/// (Codex: "truncated output", Claude Code: "Output too large"). The part
/// that was shown still entered the context, and the agent did not get what
/// it asked for in one piece. Reported per call.
fn oversized_outputs(s: &Session, sid: &str, out: &mut Vec<Finding>) {
    for c in &s.calls {
        let Some(original) = c.truncated_tokens else {
            continue;
        };
        let shown = c.bytes.map(|b| b.div_ceil(4));
        // A cut to a small limit the agent set itself (Codex
        // `max_output_tokens`), or to a short preview (Claude Code saves the
        // rest to a file), costs little: that is the agent limiting output.
        // Waste is a large shown part of a much larger output.
        let Some(shown_t) = shown else { continue };
        if shown_t < OVERSIZED_MIN_SHOWN_TOKENS || original < 2 * shown_t {
            continue;
        }
        out.push(make(
            "R09",
            "oversized_tool_output",
            sid,
            &[c],
            &[c],
            vec![
                format!(
                    "the {} output was cut short by the agent's harness: about {original} tokens originally",
                    c.name
                ),
                format!(
                    "about {shown_t} tokens of it were still added to the context (bytes / 4)"
                ),
            ],
            if c.plain_read {
                vec!["the command only printed whole files: the agent may have chosen to read them in full".into()]
            } else {
                vec![]
            },
            if original >= 50_000 { Level::Medium } else { Level::Low },
            if c.plain_read { Level::Low } else { Level::Medium },
            "the harness's own truncation marker: the output exceeded the size it will show".into(),
            "limit_tool_output",
            vec![
                "Whether the shown part was useful is not visible; a broad first look can be deliberate."
                    .into(),
            ],
        ));
    }
}

/// Runs every rule on one session.
pub fn diagnose_session(
    session_id: &str,
    events: &[DiagEvent],
    usages: &[Usage],
    cfg: &Config,
) -> Vec<Finding> {
    let s = build_session(events);
    let mut out = Vec::new();
    repeats(&s, session_id, cfg, &mut out);
    failure_loops(&s, session_id, cfg, &mut out);
    oscillations(&s, session_id, cfg, &mut out);
    context_bloat(&s, session_id, usages, cfg, &mut out);
    failure_storms(&s, session_id, cfg, &mut out);
    repeated_known_failures(&s, session_id, cfg, &mut out);
    oversized_outputs(&s, session_id, &mut out);
    if cfg.use_graph_evidence {
        corroborate_with_graph(events, &mut out);
    }
    out.sort_by(|a, b| {
        b.severity
            .cmp(&a.severity)
            .then(b.confidence_level.cmp(&a.confidence_level))
            .then(a.rule_id.cmp(b.rule_id))
    });
    out
}

/// Graph-backed evidence (P4-11): a medium-confidence failure loop (R03) or
/// edit oscillation (R04) without counter-evidence becomes high confidence
/// when the behaviour graph independently finds a state cycle (the session
/// returned to a state it had been in) over the same tool calls. Calls are
/// matched through their tool_call_id, which links the finding's calls to
/// the cycle's observed results.
fn corroborate_with_graph(events: &[DiagEvent], out: &mut [Finding]) {
    let g = crate::graph::build(events);
    if g.summary.cycles.is_empty() {
        return;
    }
    let call_of: HashMap<&str, &str> = events
        .iter()
        .filter_map(|e| e.tool_call_id.as_deref().map(|t| (e.event_id.as_str(), t)))
        .collect();
    for f in out.iter_mut() {
        if !matches!(f.rule_id, "R03" | "R04")
            || f.confidence_level != Level::Medium
            || !f.counterevidence.is_empty()
        {
            continue;
        }
        let mine: BTreeSet<&str> = f
            .event_ids
            .iter()
            .filter_map(|id| call_of.get(id.as_str()).copied())
            .collect();
        let confirmed = g.summary.cycles.iter().any(|c| {
            c.evidence
                .iter()
                .filter_map(|id| call_of.get(id.as_str()))
                .any(|t| mine.contains(t))
        });
        if confirmed {
            f.confidence_level = Level::High;
            f.evidence.push(
                "the behaviour graph independently shows a state cycle over these steps (the session returned to a state it had already been in)".into(),
            );
            f.confidence_basis
                .push_str("; confirmed by a state cycle in the behaviour graph");
        }
    }
}

/// Count-only baseline for E2: same rules without any state awareness.
pub fn naive_session(events: &[DiagEvent], usages: &[Usage], min: usize) -> BTreeSet<&'static str> {
    let s = build_session(events);
    let mut fired = BTreeSet::new();
    let count = |f: &dyn Fn(&Call) -> Option<String>| -> bool {
        let mut m: HashMap<String, usize> = HashMap::new();
        for c in &s.calls {
            if let Some(k) = f(c) {
                *m.entry(k).or_default() += 1;
            }
        }
        m.values().any(|&n| n >= min)
    };
    if count(&|c| (c.class == "read").then(|| c.path.clone()).flatten()) {
        fired.insert("R01");
    }
    if count(&|c| {
        matches!(c.class.as_str(), "exec" | "search")
            .then(|| c.target.clone())
            .flatten()
    }) {
        fired.insert("R02");
    }
    if count(&|c| {
        (c.class == "exec" && c.failed == Some(true))
            .then(|| c.target.clone())
            .flatten()
    }) {
        fired.insert("R03");
    }
    if count(&|c| {
        matches!(c.class.as_str(), "edit" | "write")
            .then(|| c.path.clone())
            .flatten()
    }) {
        fired.insert("R04");
    }
    if usages
        .iter()
        .any(|u| u.input_total().is_some_and(|t| t >= 150_000))
    {
        fired.insert("R05");
    }
    if count(&|c| (c.failed == Some(true)).then(|| c.name.clone())) {
        fired.insert("R06");
    }
    fired
}

#[derive(Debug, Clone, Serialize)]
pub struct Summary {
    pub findings: usize,
    pub by_rule: BTreeMap<String, usize>,
    pub by_confidence: BTreeMap<String, usize>,
    /// Union over redundant events, so overlapping findings are not double-counted.
    pub estimated_context_tokens_union: u64,
}

pub fn summarize(findings: &[Finding], bytes_by_event: &HashMap<String, u64>) -> Summary {
    let mut by_rule = BTreeMap::new();
    let mut by_conf = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for f in findings {
        *by_rule.entry(f.rule_id.to_owned()).or_default() += 1;
        *by_conf
            .entry(format!("{:?}", f.confidence_level).to_lowercase())
            .or_default() += 1;
        seen.extend(f.redundant_event_ids.iter().cloned());
    }
    let union: u64 = seen
        .iter()
        .filter_map(|e| bytes_by_event.get(e))
        .map(|b| b.div_ceil(4))
        .sum();
    Summary {
        findings: findings.len(),
        by_rule,
        by_confidence: by_conf,
        estimated_context_tokens_union: union,
    }
}
