//! Token attribution (AGENTS.md §6.1).
//!
//! The only additive unit is the *known, mutually exclusive usage of one model
//! request*. Requests are placed in a tree root → session → turn → [agent] →
//! request. Each request has exactly one parent, so nothing is counted twice.
//! `value` (inclusive) = `self_value` + sum of children's `value`, at every node.
//!
//! Two kinds of "unknown" are kept apart:
//! * unknown **attribution** — the request's turn is not known. It still has
//!   width and sits under an explicit `(unattributed)` frame.
//! * unknown **measurement** — the chosen metric is missing for a request. It
//!   has no width; it is counted in `unknown_requests` at every ancestor.

use std::collections::BTreeMap;

use serde::Serialize;
use token_autopsy_air::Usage;

pub mod category;
pub mod diagnose;
pub mod flamegraph;
pub mod graph;
pub mod measures;
pub mod pricing;
pub mod progress;
pub mod prompt;
pub mod timeline;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Metric {
    Total,
    InputTotal,
    InputUncached,
    CacheRead,
    CacheWrite,
    Output,
}

impl Metric {
    pub fn of(self, u: &Usage) -> Option<u64> {
        match self {
            Metric::Total => u.total(),
            Metric::InputTotal => u.input_total(),
            Metric::InputUncached => u.input_uncached,
            Metric::CacheRead => u.input_cache_read,
            Metric::CacheWrite => u.input_cache_write,
            Metric::Output => u.output_total,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Metric::Total => "total tokens",
            Metric::InputTotal => "input tokens",
            Metric::InputUncached => "uncached input tokens",
            Metric::CacheRead => "cache-read tokens",
            Metric::CacheWrite => "cache-write tokens",
            Metric::Output => "output tokens",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameKind {
    Root,
    /// A user-defined task above sessions (P3-05).
    Task,
    Session,
    Turn,
    Unattributed,
    Agent,
    Request,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Frame {
    pub kind: FrameKind,
    pub name: String,
    /// Exclusive known value (only requests have one).
    pub self_value: u64,
    /// Inclusive known value.
    pub value: u64,
    /// Requests in this subtree whose metric is unknown (zero width).
    pub unknown_requests: u64,
    /// Requests in this subtree.
    pub requests: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_timestamp_utc: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Frame>,
}

impl Frame {
    fn new(kind: FrameKind, name: impl Into<String>) -> Self {
        Frame {
            kind,
            name: name.into(),
            self_value: 0,
            value: 0,
            unknown_requests: 0,
            requests: 0,
            request_key: None,
            first_timestamp_utc: None,
            children: vec![],
        }
    }

    /// Recomputes inclusive values bottom-up and sorts children by time.
    fn finish(&mut self) {
        for c in &mut self.children {
            c.finish();
        }
        self.children.sort_by(|a, b| {
            a.first_timestamp_utc
                .cmp(&b.first_timestamp_utc)
                .then(a.name.cmp(&b.name))
        });
        let (v, unk, req) = self.children.iter().fold((0, 0, 0), |acc, c| {
            (
                acc.0 + c.value,
                acc.1 + c.unknown_requests,
                acc.2 + c.requests,
            )
        });
        if self.kind != FrameKind::Request {
            self.value = self.self_value + v;
            self.unknown_requests = unk;
            self.requests = req;
            self.first_timestamp_utc = self
                .children
                .iter()
                .filter_map(|c| c.first_timestamp_utc.clone())
                .min();
        }
    }

    /// Checks `value == self_value + Σ children.value` at every node.
    pub fn is_conserved(&self) -> bool {
        let sum: u64 = self.children.iter().map(|c| c.value).sum();
        self.value == self.self_value + sum && self.children.iter().all(Frame::is_conserved)
    }

    pub fn walk<'a>(&'a self, depth: usize, f: &mut impl FnMut(&'a Frame, usize)) {
        f(self, depth);
        for c in &self.children {
            c.walk(depth + 1, f);
        }
    }

    pub fn depth(&self) -> usize {
        1 + self.children.iter().map(Frame::depth).max().unwrap_or(0)
    }
}

pub const UNATTRIBUTED: &str = "(unattributed)";
pub const NO_TASK: &str = "(no task)";

/// Puts session frames under task frames (task → session → turn → request).
/// `task_of` maps a session frame name (`provider:session_id`) to a task;
/// sessions without one go under an explicit `(no task)` frame. Values are
/// only regrouped, so the tree stays conserved.
pub fn group_by_task(mut root: Frame, task_of: &dyn Fn(&str) -> Option<String>) -> Frame {
    let mut tasks: BTreeMap<String, Frame> = BTreeMap::new();
    for s in std::mem::take(&mut root.children) {
        let t = task_of(&s.name).unwrap_or_else(|| NO_TASK.to_owned());
        tasks
            .entry(t.clone())
            .or_insert_with(|| Frame::new(FrameKind::Task, t))
            .children
            .push(s);
    }
    root.children = tasks.into_values().collect();
    root.finish();
    root
}

/// Builds the attribution tree. Every request lands in exactly one leaf.
pub fn build_tree(usages: &[Usage], metric: Metric, root_name: &str) -> Frame {
    build_tree_by(usages, &|u| metric.of(u), root_name)
}

/// Same tree for any additive per-request measure (`None` = unknown), e.g.
/// cost in micro-USD or inferred active time (see `measures`).
pub fn build_tree_by(
    usages: &[Usage],
    measure: &dyn Fn(&Usage) -> Option<u64>,
    root_name: &str,
) -> Frame {
    // session -> turn -> agent -> requests, with BTreeMaps for determinism.
    type Agents<'a> = BTreeMap<Option<&'a str>, Vec<&'a Usage>>;
    let mut sessions: BTreeMap<(&str, &str), BTreeMap<Option<&str>, Agents>> = BTreeMap::new();
    for u in usages {
        sessions
            .entry((u.provider.as_str(), u.session_id.as_str()))
            .or_default()
            .entry(u.turn_id.as_deref())
            .or_default()
            .entry(u.agent_id.as_deref())
            .or_default()
            .push(u);
    }

    let mut root = Frame::new(FrameKind::Root, root_name);
    for ((provider, sid), turns) in sessions {
        let mut s = Frame::new(FrameKind::Session, format!("{provider}:{sid}"));
        for (turn, agents) in turns {
            let mut t = match turn {
                Some(id) => Frame::new(FrameKind::Turn, short_turn(id)),
                None => Frame::new(FrameKind::Unattributed, UNATTRIBUTED),
            };
            for (agent, reqs) in agents {
                let leaves = reqs.into_iter().map(|u| request_frame(u, measure(u)));
                match agent {
                    None => t.children.extend(leaves),
                    Some(a) => {
                        let mut af = Frame::new(FrameKind::Agent, a.to_owned());
                        af.children.extend(leaves);
                        t.children.push(af);
                    }
                }
            }
            s.children.push(t);
        }
        root.children.push(s);
    }
    root.finish();
    root
}

fn short_turn(id: &str) -> String {
    let id = id.strip_prefix("prompt:").unwrap_or(id);
    id.chars().take(12).collect()
}

fn request_frame(u: &Usage, v: Option<u64>) -> Frame {
    let mut f = Frame::new(
        FrameKind::Request,
        u.model.as_deref().unwrap_or("unknown model"),
    );
    f.self_value = v.unwrap_or(0);
    f.value = f.self_value;
    f.unknown_requests = u64::from(v.is_none());
    f.requests = 1;
    f.request_key = Some(u.request_key.clone());
    f.first_timestamp_utc = u.timestamp_utc.clone();
    f
}

/// Reconciliation row: the tree total must equal the plain sum of the metric.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Reconciliation {
    pub tree_known: u64,
    pub direct_known: u64,
    pub tree_unknown_requests: u64,
    pub direct_unknown_requests: u64,
    pub requests: u64,
    pub unattributed_known: u64,
    pub conserved: bool,
}

pub fn reconcile(tree: &Frame, usages: &[Usage], metric: Metric) -> Reconciliation {
    reconcile_by(tree, usages, &|u| metric.of(u))
}

pub fn reconcile_by(
    tree: &Frame,
    usages: &[Usage],
    measure: &dyn Fn(&Usage) -> Option<u64>,
) -> Reconciliation {
    let mut direct_known = 0;
    let mut direct_unknown = 0;
    for u in usages {
        match measure(u) {
            Some(v) => direct_known += v,
            None => direct_unknown += 1,
        }
    }
    let mut unattributed_known = 0;
    tree.walk(0, &mut |f, _| {
        if f.kind == FrameKind::Unattributed {
            unattributed_known += f.value;
        }
    });
    Reconciliation {
        tree_known: tree.value,
        direct_known,
        tree_unknown_requests: tree.unknown_requests,
        direct_unknown_requests: direct_unknown,
        requests: tree.requests,
        unattributed_known,
        conserved: tree.is_conserved()
            && tree.value == direct_known
            && tree.unknown_requests == direct_unknown
            && tree.requests == usages.len() as u64,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn grouping_by_task_keeps_conservation() {
        use token_autopsy_air::{Provider, SourceMode, SourceRef};
        let u = |k: &str, sid: &str, v: u64| Usage {
            request_key: k.into(),
            provider: Provider::Codex,
            session_id: sid.into(),
            agent_id: None,
            turn_id: None,
            timestamp_utc: None,
            model: None,
            input_uncached: Some(v),
            input_cache_read: Some(0),
            input_cache_write: Some(0),
            output_total: Some(0),
            reasoning_subset: None,
            raw_total: None,
            cache_write_1h: None,
            speed: None,
            inference_geo: None,
            source_mode: SourceMode::Delta,
            source_ref: SourceRef {
                source_id: "s".into(),
                record_offset: None,
                record_id: None,
                digest: None,
            },
            quality_flags: vec![],
        };
        let us = vec![u("a", "s1", 10), u("b", "s2", 20), u("c", "s3", 30)];
        let tree = build_tree(&us, Metric::Total, "all");
        let g = group_by_task(tree, &|name| {
            (name != "codex:s3").then(|| "fix-login".to_owned())
        });
        assert!(g.is_conserved());
        assert_eq!(g.value, 60);
        let names: Vec<(&str, u64)> = g
            .children
            .iter()
            .map(|c| (c.name.as_str(), c.value))
            .collect();
        assert_eq!(names, vec![("(no task)", 30), ("fix-login", 30)]);
        assert!(g.children.iter().all(|c| c.kind == FrameKind::Task));
        assert!(reconcile(&g, &us, Metric::Total).conserved);
    }

    use super::*;
    use token_autopsy_air::{Provider, SourceMode, SourceRef};

    /// Small deterministic PRNG so the property test needs no extra crate.
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            self.0 >> 33
        }
        fn opt(&mut self, max: u64) -> Option<u64> {
            if self.next() % 7 == 0 {
                None
            } else {
                Some(self.next() % max)
            }
        }
    }

    fn random_usages(seed: u64, n: usize) -> Vec<Usage> {
        let mut r = Lcg(seed);
        (0..n)
            .map(|i| Usage {
                request_key: format!("k{i}"),
                provider: if r.next() % 2 == 0 {
                    Provider::Codex
                } else {
                    Provider::ClaudeCode
                },
                session_id: format!("s{}", r.next() % 4),
                agent_id: if r.next() % 5 == 0 {
                    Some(format!("a{}", r.next() % 2))
                } else {
                    None
                },
                turn_id: if r.next() % 6 == 0 {
                    None
                } else {
                    Some(format!("t{}", r.next() % 5))
                },
                timestamp_utc: Some(format!("2026-11-01T00:{:02}:00Z", r.next() % 60)),
                model: Some("m".into()),
                input_uncached: r.opt(10_000),
                input_cache_read: r.opt(100_000),
                input_cache_write: r.opt(5_000),
                output_total: r.opt(4_000),
                reasoning_subset: None,
                raw_total: None,
                cache_write_1h: None,
                speed: None,
                inference_geo: None,
                source_mode: SourceMode::Delta,
                source_ref: SourceRef {
                    source_id: "x".into(),
                    record_offset: None,
                    record_id: None,
                    digest: None,
                },
                quality_flags: vec![],
            })
            .collect()
    }

    #[test]
    fn conservation_holds_for_random_inputs_and_every_metric() {
        let metrics = [
            Metric::Total,
            Metric::InputTotal,
            Metric::InputUncached,
            Metric::CacheRead,
            Metric::CacheWrite,
            Metric::Output,
        ];
        for seed in 0..200 {
            let us = random_usages(seed, (seed as usize % 60) + 1);
            for m in metrics {
                let tree = build_tree(&us, m, "all");
                let rec = reconcile(&tree, &us, m);
                assert!(rec.conserved, "seed {seed} metric {m:?}: {rec:?}");
            }
        }
    }

    #[test]
    fn unattributed_and_unknown_are_kept_apart() {
        let mut us = random_usages(7, 3);
        us[0].turn_id = None;
        us[0].output_total = Some(10);
        us[0].input_uncached = Some(1);
        us[0].input_cache_read = Some(2);
        us[0].input_cache_write = Some(3);
        us[1].output_total = None;
        let tree = build_tree(&us, Metric::Total, "all");
        let rec = reconcile(&tree, &us, Metric::Total);
        assert!(rec.conserved);
        assert!(rec.unattributed_known >= 16);
        assert!(rec.tree_unknown_requests >= 1);
    }

    #[test]
    fn empty_input_gives_empty_conserved_tree() {
        let tree = build_tree(&[], Metric::Total, "all");
        assert_eq!(tree.value, 0);
        assert!(reconcile(&tree, &[], Metric::Total).conserved);
    }
}
