import { useMemo, useState } from "react";
import type { GraphEdge, GraphNode } from "../api";
import { Status, filtersOf, navigate, useApp, useAsync, useLoc } from "../app";
import type { Key } from "../i18n";

const LANES = ["user_message", "request", "tool_call", "file_version", "error_cluster", "compaction"] as const;
const EDGE_KINDS = ["request_tool", "read", "write", "produced_error", "temporal", "inferred_dependency", "retry_of"] as const;
const MAX_NODES = 400;
const COL = 34;
const ROW = 64;
const PAD = 120;

function label(n: GraphNode): string {
  switch (n.kind) {
    case "tool_call":
      return `${n.name ?? "tool"}${n.failed ? " ✗" : ""}`;
    case "file_version":
      return `${(n.file ?? "").slice(0, 8)} v${n.version ?? "?"}`;
    case "error_cluster":
      return n.error_class ?? "error";
    case "request":
      return "request";
    default:
      return n.kind.replace("_", " ");
  }
}

/** Behavior Graph: tool calls, requests, file versions and error clusters of
 * one session, laid out by time in lanes per node kind. Every edge says
 * whether it was observed or inferred. Click a node for its evidence and a
 * jump to the same event in the session timeline. */
export function Graph() {
  const { api, t } = useApp();
  const tk = (k: string) => t(k as Key);
  const loc = useLoc();
  const f = filtersOf(loc);
  const sessions = useAsync(() => api.sessions({ agent: f.agent, limit: 500 }), [f.agent]);
  // Default: the session with the most events (the newest may have none).
  const busiest = [...(sessions.data?.items ?? [])].sort((a, b) => b.events - a.events)[0]?.session_id;
  const session = f.session ?? busiest ?? "";
  const [lanes, setLanes] = useState<Set<string>>(new Set(LANES));
  const [edges, setEdges] = useState<Set<string>>(new Set(EDGE_KINDS.filter((k) => k !== "temporal")));
  const [inferred, setInferred] = useState(true);
  const [cyclesOnly, setCyclesOnly] = useState(false);
  const [collapse, setCollapse] = useState(false);
  const [sel, setSel] = useState<string | null>(null);
  const toggle = (set: Set<string>, k: string, fn: (s: Set<string>) => void) => {
    const n = new Set(set);
    if (n.has(k)) n.delete(k);
    else n.add(k);
    fn(n);
  };

  return (
    <>
      <h1>{t("nav_graph")}</h1>
      <p className="muted small">{t("graph_intro")}</p>
      <section className="card">
        <div className="toolbar">
          <label className="small">
            {t("col_session")}{" "}
            <select value={session} onChange={(e) => navigate("/graph", { session: e.target.value })}>
              {(sessions.data?.items ?? []).map((s) => (
                <option key={s.session_id} value={s.session_id}>{s.session_id}</option>
              ))}
            </select>
          </label>
          <label className="small"><input type="checkbox" checked={cyclesOnly} onChange={(e) => setCyclesOnly(e.target.checked)} /> {t("graph_cycles_only")}</label>
          <label className="small"><input type="checkbox" checked={collapse} onChange={(e) => setCollapse(e.target.checked)} /> {t("graph_collapse")}</label>
          <label className="small"><input type="checkbox" checked={inferred} onChange={(e) => setInferred(e.target.checked)} /> {t("graph_show_inferred")}</label>
        </div>
        <fieldset className="toolbar small" aria-label={t("graph_nodes")}>
          <span className="muted">{t("graph_nodes")}:</span>
          {LANES.map((k) => (
            <label key={k}><input type="checkbox" checked={lanes.has(k)} onChange={() => toggle(lanes, k, setLanes)} /> {tk(`gn_${k}`)}</label>
          ))}
        </fieldset>
        <fieldset className="toolbar small" aria-label={t("graph_edges")}>
          <span className="muted">{t("graph_edges")}:</span>
          {EDGE_KINDS.map((k) => (
            <label key={k}><input type="checkbox" checked={edges.has(k)} onChange={() => toggle(edges, k, setEdges)} /> <span className={`ek ek-${k}`}>{tk(`ge_${k}`)}</span></label>
          ))}
        </fieldset>
      </section>
      {session ? (
        <Loaded
          session={session}
          lanes={lanes}
          edgeKinds={edges}
          inferred={inferred}
          cyclesOnly={cyclesOnly}
          collapse={collapse}
          sel={sel}
          setSel={setSel}
        />
      ) : (
        <p className="muted">{t("noData")}</p>
      )}
    </>
  );
}

type Opts = {
  lanes: Set<string>;
  edgeKinds: Set<string>;
  inferred: boolean;
  cyclesOnly: boolean;
  collapse: boolean;
  sel: string | null;
  setSel: (s: string | null) => void;
};

function Loaded(p: Opts & { session: string }) {
  const { api } = useApp();
  const g = useAsync(() => api.graph(p.session), [p.session]);
  return (
    <Status a={g}>
      {(d) => <Body {...p} nodes={d.nodes} edges={d.edges} cycles={d.summary.cycles} summary={d.summary} />}
    </Status>
  );
}

type BodyProps = {
  nodes: GraphNode[];
  edges: GraphEdge[];
  cycles: { evidence?: string[]; states: number; visits: number; involves_failure: boolean }[];
  lanes: Set<string>;
  edgeKinds: Set<string>;
  inferred: boolean;
  cyclesOnly: boolean;
  collapse: boolean;
  sel: string | null;
  setSel: (s: string | null) => void;
  session: string;
  summary: { nodes: Record<string, number>; edges: Record<string, number>; distinct_states: number; limitations: string[] };
};

function Body(p: BodyProps) {
  const { t } = useApp();
  const tk = (k: string) => t(k as Key);
  const view = useMemo(() => {
    const cycleEv = new Set(p.cycles.flatMap((c) => c.evidence ?? []));
    // Collapse file versions: one node per file.
    const alias = new Map<string, string>();
    let nodes = p.nodes.filter((n) => p.lanes.has(n.kind));
    if (p.collapse) {
      const firstOfFile = new Map<string, GraphNode>();
      const kept: GraphNode[] = [];
      for (const n of nodes) {
        if (n.kind === "file_version" && n.file) {
          const f = firstOfFile.get(n.file);
          if (f) {
            alias.set(n.id, f.id);
            f.evidence = [...new Set([...f.evidence, ...n.evidence])];
            continue;
          }
          const copy = { ...n, evidence: [...n.evidence] };
          firstOfFile.set(n.file, copy);
          kept.push(copy);
        } else kept.push(n);
      }
      nodes = kept;
    }
    if (p.cyclesOnly) nodes = nodes.filter((n) => n.evidence.some((e) => cycleEv.has(e)));
    const truncated = nodes.length > MAX_NODES;
    nodes = nodes.slice(0, MAX_NODES);
    const pos = new Map<string, { x: number; y: number }>();
    nodes.forEach((n, i) => pos.set(n.id, { x: PAD + i * COL, y: 30 + LANES.indexOf(n.kind as (typeof LANES)[number]) * ROW }));
    const seen = new Set<string>();
    const es = p.edges
      .map((e) => ({ ...e, from: alias.get(e.from) ?? e.from, to: alias.get(e.to) ?? e.to }))
      .filter((e) => p.edgeKinds.has(e.kind) && (p.inferred || e.provenance !== "inferred") && pos.has(e.from) && pos.has(e.to) && e.from !== e.to)
      .filter((e) => {
        const k = `${e.from}>${e.to}>${e.kind}`;
        if (seen.has(k)) return false;
        seen.add(k);
        return true;
      });
    return { nodes, es, pos, truncated, cycleEv };
  }, [p.nodes, p.edges, p.cycles, p.lanes, p.edgeKinds, p.inferred, p.cyclesOnly, p.collapse]);

  if (p.nodes.length === 0) return <p className="card muted">{t("graph_empty")}</p>;
  const width = PAD + Math.max(1, view.nodes.length) * COL + 40;
  const height = 30 + LANES.length * ROW;
  const selected = view.nodes.find((n) => n.id === p.sel) ?? null;

  return (
    <>
      <section className="card">
        <p className="small">
          {view.nodes.length} {t("graph_nodes").toLowerCase()} · {view.es.length} {t("graph_edges").toLowerCase()} · {p.summary.distinct_states} {t("graph_states")} · {p.cycles.length} {t("graph_cycles")}
          {view.truncated ? ` · ${t("graph_truncated")} ${MAX_NODES}` : ""}
        </p>
        <div className="scroll">
          <svg width={width} height={height} role="img" aria-label={`${t("nav_graph")}: ${view.nodes.length} nodes, ${view.es.length} edges`} className="graph">
            {LANES.map((k, i) => (
              <g key={k}>
                <line x1={0} x2={width} y1={30 + i * ROW} y2={30 + i * ROW} className="lane" />
                <text x={6} y={26 + i * ROW} className="lane-label">{tk(`gn_${k}`)}</text>
              </g>
            ))}
            {view.es.map((e, i) => {
              const a = view.pos.get(e.from)!;
              const b = view.pos.get(e.to)!;
              const my = Math.min(a.y, b.y) - 18 - (Math.abs(b.x - a.x) > COL * 3 ? 12 : 0);
              return (
                <path
                  key={i}
                  d={a.y === b.y ? `M${a.x},${a.y} Q${(a.x + b.x) / 2},${my} ${b.x},${b.y}` : `M${a.x},${a.y} L${b.x},${b.y}`}
                  className={`edge ek-${e.kind}${e.provenance === "inferred" ? " inferred" : ""}`}
                >
                  <title>{`${tk(`ge_${e.kind}`)} (${e.provenance})`}</title>
                </path>
              );
            })}
            {view.nodes.map((n) => {
              const q = view.pos.get(n.id)!;
              const inCycle = n.evidence.some((e) => view.cycleEv.has(e));
              return (
                <g
                  key={n.id}
                  transform={`translate(${q.x},${q.y})`}
                  className={`gnode gk-${n.kind}${n.failed ? " failed" : ""}${inCycle ? " cyc" : ""}${p.sel === n.id ? " sel" : ""}`}
                  onClick={() => p.setSel(n.id)}
                  tabIndex={0}
                  role="button"
                  aria-label={`${tk(`gn_${n.kind}`)}: ${label(n)}`}
                  onKeyDown={(ev) => { if (ev.key === "Enter" || ev.key === " ") p.setSel(n.id); }}
                >
                  <circle r={8} />
                  <title>{label(n)}</title>
                </g>
              );
            })}
          </svg>
        </div>
        <p className="muted small">{t("graph_legend")}</p>
      </section>

      {selected && (
        <section className="card small" aria-label={t("graph_detail")}>
          <h2>{label(selected)}</h2>
          <p>
            {tk(`gn_${selected.kind}`)} · {selected.time ?? t("unknown")}
            {selected.class ? ` · ${selected.class}` : ""}
            {view.cycleEv.size && selected.evidence.some((e) => view.cycleEv.has(e)) ? ` · ${t("graph_in_cycle")}` : ""}
          </p>
          <p>{t("graph_evidence")}: <span className="mono wrap-any">{selected.evidence.join(", ") || "—"}</span></p>
          {selected.evidence[0] && (
            <button className="btn" onClick={() => navigate(`/sessions/${encodeURIComponent(p.session)}`, { event: selected.evidence[0] })}>
              {t("graph_open_timeline")}
            </button>
          )}
        </section>
      )}

      <details className="card small">
        <summary>{t("graph_table")}</summary>
        <div className="scroll">
          <table>
            <thead><tr><th>#</th><th>{t("graph_kind")}</th><th>{t("graph_label")}</th><th>UTC</th><th>{t("graph_evidence")}</th></tr></thead>
            <tbody>
              {view.nodes.map((n, i) => (
                <tr key={n.id} className="click" onClick={() => p.setSel(n.id)}>
                  <td className="n">{i + 1}</td>
                  <td>{tk(`gn_${n.kind}`)}</td>
                  <td>{label(n)}</td>
                  <td>{n.time ?? "—"}</td>
                  <td className="mono">{n.evidence.length}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        <ul className="plain muted">{p.summary.limitations.map((l) => <li key={l}>{l}</li>)}</ul>
      </details>
    </>
  );
}
