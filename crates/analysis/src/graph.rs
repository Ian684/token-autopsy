//! State-aware behaviour graph (AGENTS.md §6.2).
//!
//! Nodes are tool calls, model requests, file versions, error clusters, user
//! messages and compactions. Every edge has a kind, a provenance (`observed`
//! when the log states it, `inferred` when derived) and the event IDs it rests
//! on. File versions advance only when an edit/write tool *reports success*.
//! A file's content state is tracked as a stack of edit fingerprints, where an
//! exact reverse edit pops the stack. A shell command may also change files
//! without the graph seeing it; that is a stated limitation, and no fake
//! version is created for it.
//!
//! State cycles: after every successful edit/write and every exec result, the
//! session is in an observable state (workspace content state, last outcome).
//! Consecutive observations form a transition graph, and its strongly connected
//! components (Kosaraju, iterative) with more than one state are places where the session
//! went back to a state it had already been in. Because transitions come from
//! one ordered sequence, every such component is confirmed by the time series.
//! It is a candidate for review, not a verdict.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use petgraph::algo::kosaraju_scc;
use petgraph::graph::{DiGraph, NodeIndex};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::diagnose::DiagEvent;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NodeKind {
    ToolCall {
        name: String,
        class: String,
        failed: Option<bool>,
    },
    Request {
        request_id: String,
    },
    FileVersion {
        file: String,
        version: u32,
    },
    ErrorCluster {
        error_class: String,
    },
    UserMessage,
    Compaction,
}

#[derive(Debug, Clone, Serialize)]
pub struct Node {
    pub id: String,
    #[serde(flatten)]
    pub kind: NodeKind,
    pub time: Option<String>,
    pub evidence: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeKind {
    RequestTool,
    Read,
    Write,
    ProducedError,
    Temporal,
    /// A call read a file version that an earlier call wrote.
    InferredDependency,
    /// Same target fingerprint as an earlier call.
    RetryOf,
}

#[derive(Debug, Clone, Serialize)]
pub struct Edge {
    pub kind: EdgeKind,
    pub provenance: &'static str,
    pub evidence: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Cycle {
    /// Distinct states in the strongly connected component.
    pub states: usize,
    /// Observations that landed in these states.
    pub visits: usize,
    pub first_time: Option<String>,
    pub last_time: Option<String>,
    /// Event IDs of the observations (edit/write results and exec results).
    pub evidence: Vec<String>,
    /// Whether the cycle involved a failing outcome.
    pub involves_failure: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Summary {
    pub nodes: BTreeMap<String, usize>,
    pub edges: BTreeMap<String, usize>,
    pub observations: usize,
    pub distinct_states: usize,
    pub cycles: Vec<Cycle>,
    pub limitations: Vec<&'static str>,
}

pub struct BehaviorGraph {
    pub graph: DiGraph<Node, Edge>,
    pub summary: Summary,
}

fn sv(p: &Value, k: &str) -> Option<String> {
    p.get(k).and_then(Value::as_str).map(str::to_owned)
}

fn short(fp: &str) -> String {
    fp.chars().take(8).collect()
}

fn h(parts: &[&str]) -> String {
    let mut s = Sha256::new();
    for p in parts {
        s.update(p.as_bytes());
        s.update([0]);
    }
    s.finalize()
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect()
}

struct PendingCall {
    node: NodeIndex,
    class: String,
    path: Option<String>,
    edit: Option<(String, String)>,
    content: Option<String>,
    event: String,
}

/// Builds the graph for one session from its events in observed order.
pub fn build(events: &[DiagEvent]) -> BehaviorGraph {
    let mut g: DiGraph<Node, Edge> = DiGraph::new();
    let mut requests: HashMap<String, NodeIndex> = HashMap::new();
    let mut errors: HashMap<String, NodeIndex> = HashMap::new();
    // path → (version number, node, event that wrote it)
    let mut versions: HashMap<String, (u32, NodeIndex, Option<String>)> = HashMap::new();
    let mut by_call_id: HashMap<String, PendingCall> = HashMap::new();
    // Call event id → node, for O(1) writer lookup (no O(n²) scans).
    let mut call_nodes: HashMap<String, NodeIndex> = HashMap::new();
    let mut last_by_target: HashMap<String, (NodeIndex, String)> = HashMap::new();
    let mut prev_step: Option<(NodeIndex, String)> = None;
    // Content state per path: stack of (edit_fp, reverse_fp), or a written content fp.
    let mut path_state: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    let mut last_outcome = "none".to_owned();
    // (state key, event id, time, failing)
    let mut observations: Vec<(String, String, Option<String>, bool)> = Vec::new();

    let edge = |g: &mut DiGraph<Node, Edge>, a, b, kind, provenance, evidence: Vec<String>| {
        g.add_edge(
            a,
            b,
            Edge {
                kind,
                provenance,
                evidence,
            },
        );
    };
    let temporal = |g: &mut DiGraph<Node, Edge>,
                    n: NodeIndex,
                    ev: &str,
                    prev: &mut Option<(NodeIndex, String)>| {
        if let Some((p, pev)) = prev.take() {
            edge(
                g,
                p,
                n,
                EdgeKind::Temporal,
                "observed",
                vec![pev, ev.to_owned()],
            );
        }
        *prev = Some((n, ev.to_owned()));
    };
    let workspace = |ps: &BTreeMap<String, Vec<(String, String)>>| -> String {
        // A file whose edits were all undone is back in its original state:
        // an empty stack must fingerprint like no entry at all.
        let parts: Vec<String> = ps
            .iter()
            .filter(|(_, st)| !st.is_empty())
            .map(|(p, st)| {
                format!(
                    "{p}={}",
                    st.iter()
                        .map(|(e, _)| e.as_str())
                        .collect::<Vec<_>>()
                        .join(",")
                )
            })
            .collect();
        h(&[&parts.join(";")])
    };
    let version_node = |g: &mut DiGraph<Node, Edge>,
                        versions: &mut HashMap<String, (u32, NodeIndex, Option<String>)>,
                        path: &str|
     -> (NodeIndex, Option<String>) {
        let e = versions.entry(path.to_owned()).or_insert_with(|| {
            let n = g.add_node(Node {
                id: format!("file:{}@0", short(path)),
                kind: NodeKind::FileVersion {
                    file: short(path),
                    version: 0,
                },
                time: None,
                evidence: vec![],
            });
            (0, n, None)
        });
        (e.1, e.2.clone())
    };

    for e in events {
        let p = &e.payload;
        match e.event_type.as_str() {
            "TOOL_CALL" => {
                let name = sv(p, "tool_name").unwrap_or_default();
                let class = sv(p, "tool_class").unwrap_or_else(|| "other".into());
                let n = g.add_node(Node {
                    id: format!("call:{}", e.event_id),
                    kind: NodeKind::ToolCall {
                        name,
                        class: class.clone(),
                        failed: None,
                    },
                    time: e.timestamp_utc.clone(),
                    evidence: vec![e.event_id.clone()],
                });
                call_nodes.insert(e.event_id.clone(), n);
                if let Some(rid) = &e.request_id {
                    let r = *requests.entry(rid.clone()).or_insert_with(|| {
                        g.add_node(Node {
                            id: format!("req:{}", short(&h(&[rid]))),
                            kind: NodeKind::Request {
                                request_id: short(&h(&[rid])),
                            },
                            time: e.timestamp_utc.clone(),
                            evidence: vec![],
                        })
                    });
                    edge(
                        &mut g,
                        r,
                        n,
                        EdgeKind::RequestTool,
                        "observed",
                        vec![e.event_id.clone()],
                    );
                }
                temporal(&mut g, n, &e.event_id, &mut prev_step);
                if let Some(t) = sv(p, "target_fp") {
                    if let Some((prev, pev)) = last_by_target.get(&t) {
                        edge(
                            &mut g,
                            *prev,
                            n,
                            EdgeKind::RetryOf,
                            "inferred",
                            vec![pev.clone(), e.event_id.clone()],
                        );
                    }
                    last_by_target.insert(t, (n, e.event_id.clone()));
                }
                let path = sv(p, "path_fp");
                if let Some(path) = &path
                    && matches!(class.as_str(), "read" | "edit")
                {
                    let (v, writer) = version_node(&mut g, &mut versions, path);
                    edge(
                        &mut g,
                        v,
                        n,
                        EdgeKind::Read,
                        "observed",
                        vec![e.event_id.clone()],
                    );
                    if let Some(w) = writer
                        && let Some(&wn) = call_nodes.get(&w)
                    {
                        edge(
                            &mut g,
                            wn,
                            n,
                            EdgeKind::InferredDependency,
                            "inferred",
                            vec![w, e.event_id.clone()],
                        );
                    }
                }
                if let Some(id) = &e.tool_call_id {
                    by_call_id.insert(
                        id.clone(),
                        PendingCall {
                            node: n,
                            class,
                            path,
                            edit: sv(p, "edit_fp").zip(sv(p, "reverse_edit_fp")),
                            content: sv(p, "content_fp"),
                            event: e.event_id.clone(),
                        },
                    );
                }
            }
            "TOOL_RESULT" => {
                let Some(c) = e.tool_call_id.as_ref().and_then(|id| by_call_id.remove(id)) else {
                    continue;
                };
                let failed = p.get("is_error").and_then(Value::as_bool);
                if let NodeKind::ToolCall { failed: f, .. } = &mut g[c.node].kind {
                    *f = failed;
                }
                g[c.node].evidence.push(e.event_id.clone());
                if failed == Some(true)
                    && let Some(sig) = sv(p, "error_sig")
                {
                    let class = sv(p, "error_class").unwrap_or_else(|| "other".into());
                    let en = *errors.entry(sig.clone()).or_insert_with(|| {
                        g.add_node(Node {
                            id: format!("err:{}", short(&sig)),
                            kind: NodeKind::ErrorCluster { error_class: class },
                            time: e.timestamp_utc.clone(),
                            evidence: vec![],
                        })
                    });
                    edge(
                        &mut g,
                        c.node,
                        en,
                        EdgeKind::ProducedError,
                        "observed",
                        vec![e.event_id.clone()],
                    );
                }
                // Successful edit/write: new file version and new content state.
                if matches!(c.class.as_str(), "edit" | "write")
                    && failed != Some(true)
                    && let Some(path) = &c.path
                {
                    let (prev_v, _) = versions
                        .get(path)
                        .map(|(v, n, _)| (*v, *n))
                        .unwrap_or((0, NodeIndex::end()));
                    let next = if versions.contains_key(path) {
                        prev_v + 1
                    } else {
                        1
                    };
                    if !versions.contains_key(path) {
                        version_node(&mut g, &mut versions, path);
                    }
                    let vn = g.add_node(Node {
                        id: format!("file:{}@{next}", short(path)),
                        kind: NodeKind::FileVersion {
                            file: short(path),
                            version: next,
                        },
                        time: e.timestamp_utc.clone(),
                        evidence: vec![c.event.clone(), e.event_id.clone()],
                    });
                    edge(
                        &mut g,
                        c.node,
                        vn,
                        EdgeKind::Write,
                        "observed",
                        vec![c.event.clone(), e.event_id.clone()],
                    );
                    versions.insert(path.clone(), (next, vn, Some(c.event.clone())));
                    let st = path_state.entry(path.clone()).or_default();
                    if let Some(cfp) = &c.content {
                        *st = vec![(format!("content:{cfp}"), String::new())];
                    } else if let Some((fwd, rev)) = &c.edit {
                        if st.last().is_some_and(|(_, last_rev)| last_rev == fwd) {
                            st.pop(); // exact undo of the previous edit
                        } else {
                            st.push((fwd.clone(), rev.clone()));
                        }
                    } else {
                        st.push((format!("opaque:{}", c.event), String::new()));
                    }
                    let key = format!("{}|{last_outcome}", workspace(&path_state));
                    observations.push((
                        key,
                        e.event_id.clone(),
                        e.timestamp_utc.clone(),
                        last_outcome.starts_with("err"),
                    ));
                } else if c.class == "exec" {
                    last_outcome = match failed {
                        Some(true) => format!(
                            "err:{}",
                            sv(p, "error_sig").unwrap_or_else(|| "unknown".into())
                        ),
                        Some(false) => "ok".into(),
                        None => "unknown".into(),
                    };
                    let key = format!("{}|{last_outcome}", workspace(&path_state));
                    observations.push((
                        key,
                        e.event_id.clone(),
                        e.timestamp_utc.clone(),
                        failed == Some(true),
                    ));
                }
            }
            "USER_REQUEST" | "COMPACTION" => {
                let n = g.add_node(Node {
                    id: format!(
                        "{}:{}",
                        if e.event_type == "USER_REQUEST" {
                            "user"
                        } else {
                            "compaction"
                        },
                        e.event_id
                    ),
                    kind: if e.event_type == "USER_REQUEST" {
                        NodeKind::UserMessage
                    } else {
                        NodeKind::Compaction
                    },
                    time: e.timestamp_utc.clone(),
                    evidence: vec![e.event_id.clone()],
                });
                temporal(&mut g, n, &e.event_id, &mut prev_step);
            }
            _ => {}
        }
    }

    // State-transition graph and its strongly connected components.
    let mut st: DiGraph<String, ()> = DiGraph::new();
    let mut idx: HashMap<String, NodeIndex> = HashMap::new();
    let mut visits: HashMap<NodeIndex, Vec<usize>> = HashMap::new();
    let mut prev: Option<NodeIndex> = None;
    for (i, (key, _, _, _)) in observations.iter().enumerate() {
        let n = *idx
            .entry(key.clone())
            .or_insert_with(|| st.add_node(key.clone()));
        visits.entry(n).or_default().push(i);
        if let Some(p) = prev
            && p != n
        {
            st.update_edge(p, n, ());
        }
        prev = Some(n);
    }
    let mut cycles = Vec::new();
    // Kosaraju uses an iterative DFS: no recursion depth limit on long sessions.
    for comp in kosaraju_scc(&st) {
        if comp.len() < 2 {
            continue;
        }
        let mut obs: Vec<usize> = comp
            .iter()
            .flat_map(|n| visits.get(n).cloned().unwrap_or_default())
            .collect();
        obs.sort_unstable();
        cycles.push(Cycle {
            states: comp.len(),
            visits: obs.len(),
            first_time: obs.first().and_then(|&i| observations[i].2.clone()),
            last_time: obs.last().and_then(|&i| observations[i].2.clone()),
            evidence: obs.iter().map(|&i| observations[i].1.clone()).collect(),
            involves_failure: obs.iter().any(|&i| observations[i].3),
        });
    }
    cycles.sort_by(|a, b| a.first_time.cmp(&b.first_time));

    let mut nodes: BTreeMap<String, usize> = BTreeMap::new();
    for n in g.node_weights() {
        let k = match n.kind {
            NodeKind::ToolCall { .. } => "tool_call",
            NodeKind::Request { .. } => "request",
            NodeKind::FileVersion { .. } => "file_version",
            NodeKind::ErrorCluster { .. } => "error_cluster",
            NodeKind::UserMessage => "user_message",
            NodeKind::Compaction => "compaction",
        };
        *nodes.entry(k.into()).or_default() += 1;
    }
    let mut edges: BTreeMap<String, usize> = BTreeMap::new();
    for e in g.edge_weights() {
        *edges
            .entry(format!("{:?}/{}", e.kind, e.provenance).to_lowercase())
            .or_default() += 1;
    }
    BehaviorGraph {
        summary: Summary {
            nodes,
            edges,
            observations: observations.len(),
            distinct_states: st.node_count(),
            cycles,
            limitations: vec![
                "Files changed by shell commands are invisible; only edit/write tools create versions.",
                "Edits without a logged result are not applied to the state.",
                "A state cycle shows the session returned to an earlier observed state; whether that was wasteful needs review.",
            ],
        },
        graph: g,
    }
}

impl BehaviorGraph {
    pub fn to_json(&self) -> Value {
        let nodes: Vec<&Node> = self.graph.node_weights().collect();
        let edges: Vec<Value> = self
            .graph
            .edge_indices()
            .filter_map(|e| {
                let (a, b) = self.graph.edge_endpoints(e)?;
                let w = &self.graph[e];
                Some(serde_json::json!({
                    "from": self.graph[a].id, "to": self.graph[b].id,
                    "kind": w.kind, "provenance": w.provenance, "evidence": w.evidence,
                }))
            })
            .collect();
        serde_json::json!({ "summary": self.summary, "nodes": nodes, "edges": edges })
    }

    /// Graphviz DOT. Labels contain only tool names, classes, short salted
    /// fingerprints and version numbers; all text is escaped.
    pub fn to_dot(&self) -> String {
        let esc = |s: &str| {
            s.replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace(['\n', '\r'], " ")
        };
        let mut s = String::from(
            "digraph behavior {\n  rankdir=LR;\n  node [fontname=\"monospace\" fontsize=10];\n",
        );
        for i in self.graph.node_indices() {
            let n = &self.graph[i];
            let (label, shape, color) = match &n.kind {
                NodeKind::ToolCall {
                    name,
                    class,
                    failed,
                } => (
                    format!(
                        "{name}\\n{class}{}",
                        if *failed == Some(true) { " ✗" } else { "" }
                    ),
                    "box",
                    if *failed == Some(true) {
                        "#d1242f"
                    } else {
                        "#2f6db5"
                    },
                ),
                NodeKind::Request { request_id } => {
                    (format!("request {request_id}"), "ellipse", "#5b6170")
                }
                NodeKind::FileVersion { file, version } => {
                    (format!("file {file}\\nv{version}"), "note", "#3f8f6b")
                }
                NodeKind::ErrorCluster { error_class } => {
                    (format!("error\\n{error_class}"), "octagon", "#d1242f")
                }
                NodeKind::UserMessage => ("user message".into(), "cds", "#7a4fb0"),
                NodeKind::Compaction => ("compaction".into(), "hexagon", "#9aa0a6"),
            };
            let _ = writeln!(
                s,
                "  n{} [label=\"{}\" shape={shape} color=\"{color}\"];",
                i.index(),
                esc(&label).replace("\\\\n", "\\n")
            );
        }
        for e in self.graph.edge_indices() {
            let Some((a, b)) = self.graph.edge_endpoints(e) else {
                continue;
            };
            let w = &self.graph[e];
            let style = if w.provenance == "inferred" {
                "dashed"
            } else {
                "solid"
            };
            let _ = writeln!(
                s,
                "  n{} -> n{} [label=\"{}\" style={style}];",
                a.index(),
                b.index(),
                esc(&format!("{:?}", w.kind).to_lowercase())
            );
        }
        s.push_str("}\n");
        s
    }
}
