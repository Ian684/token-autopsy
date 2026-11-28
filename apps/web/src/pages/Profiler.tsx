import { useMemo, useState } from "react";
import type { CategoryTotals, Filters, FlameResponse, Frame } from "../api";
import { Status, filtersOf, navigate, useApp, useAsync, useLoc } from "../app";
import { fmtInt, fmtMs, fmtTally, layoutIcicle, pct } from "../format";
import type { Key } from "../i18n";

const METRICS = ["total", "input", "input_uncached", "cache_read", "cache_write", "output", "cost", "time"] as const;
const KIND_WORD: Record<Frame["kind"], string> = { root: "all", task: "task", session: "session", turn: "turn", unattributed: "unattributed", agent: "subagent", request: "request" };

export function Profiler() {
  const { api, t } = useApp();
  const loc = useLoc();
  const f = { ...filtersOf(loc), session: loc.params.get("session") ?? undefined };
  const metric = loc.params.get("metric") ?? "total";
  const group = loc.params.get("group") === "task" ? "task" : undefined;
  const a = useAsync(() => api.flamegraph({ ...f, metric, group }), [f.agent, f.since, f.until, f.session, metric, group]);
  return (
    <>
      <h1>{t("nav_profiler")}</h1>
      <div className="toolbar">
        <label className="small">
          {t("metric")}{" "}
          <select value={metric} onChange={(e) => navigate("/profiler", { metric: e.target.value, session: f.session ?? null })}>
            {METRICS.map((m) => <option key={m} value={m}>{t(`m_${m}` as const)}</option>)}
          </select>
        </label>
        <label className="small">
          <input type="checkbox" checked={group === "task"} onChange={(e) => navigate("/profiler", { metric, session: f.session ?? null, group: e.target.checked ? "task" : null })} /> {t("group_by_task")}
        </label>
        {f.session && (
          <button className="btn" onClick={() => navigate("/profiler", { metric, session: null })}>
            ✕ <span className="mono">{f.session}</span>
          </button>
        )}
      </div>
      <Status a={a}>{(d) => <Flame d={d} />}</Status>
      <Categories f={f} />
    </>
  );
}

const CATS = ["exploration", "implementation", "verification", "recovery", "suspected_redundant", "overhead", "unknown"] as const;

/** Primary category shares: each request counted once, so they add up to the total. */
function Categories({ f }: { f: Filters }) {
  const { api, t, locale } = useApp();
  const a = useAsync(() => api.attribution(f), [f.agent, f.since, f.until, f.session]);
  return (
    <section className="card" aria-label={t("cat_title")}>
      <h2>{t("cat_title")}</h2>
      <Status a={a}>
        {(d) => {
          const total = d.total.tokens.known;
          const cat = (c: string): CategoryTotals => d.categories[c] ?? { requests: 0, tokens: { known: 0, unknown_count: 0 }, labelled_requests: 0 };
          return (
            <>
              <div className="catbar" role="img" aria-label={CATS.map((c) => `${t(`cat_${c}` as Key)} ${total ? Math.round((cat(c).tokens.known / total) * 100) : 0}%`).join(", ")}>
                {CATS.map((c) => {
                  const w = total ? (cat(c).tokens.known / total) * 100 : 0;
                  return w > 0 ? <span key={c} className={`cat-${c}`} style={{ width: `${w}%` }} title={t(`cat_${c}` as Key)} /> : null;
                })}
              </div>
              <div className="scroll">
                <table className="small">
                  <thead>
                    <tr><th>{t("cat_primary")}</th><th className="n">{t("kpi_total")}</th><th className="n">%</th><th className="n">{t("col_requests")}</th><th className="n">{t("cat_labelled")}</th></tr>
                  </thead>
                  <tbody>
                    {CATS.map((c) => {
                      const x = cat(c);
                      return (
                        <tr key={c}>
                          <td><span className={`swatch cat-${c}`} /> {t(`cat_${c}` as Key)}</td>
                          <td className="n">{fmtTally(x.tokens, t("unknown"), locale)}</td>
                          <td className="n">{total ? `${((x.tokens.known / total) * 100).toFixed(1)}%` : "n/a"}</td>
                          <td className="n">{x.requests}</td>
                          <td className="n">{x.labelled_requests}</td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </div>
              <ul className="plain muted small">{d.basis.map((b) => <li key={b}>{b}</li>)}</ul>
            </>
          );
        }}
      </Status>
    </section>
  );
}

function Flame({ d }: { d: FlameResponse }) {
  const { t, locale } = useApp();
  // Tokens as integers; cost (micro-USD) as dollars; time (ms) as a duration.
  const fv = (v: number, loc = locale) => (d.unit === "micro_usd" ? `$${(v / 1e6).toFixed(v >= 1e6 ? 2 : 4)}` : d.unit === "ms" ? fmtMs(v) : fmtInt(v, loc));
  const [path, setPath] = useState<number[]>([]);
  const [hover, setHover] = useState<Frame | null>(null);
  // Zoom root follows the path of child indexes from the tree root.
  const zoom = useMemo(() => {
    let n: Frame = d.tree;
    const trail: Frame[] = [n];
    for (const i of path) {
      const c = n.children?.[i];
      if (!c) break;
      n = c;
      trail.push(n);
    }
    return { node: n, trail };
  }, [d.tree, path]);
  const placed = useMemo(() => layoutIcicle(zoom.node, 0.002), [zoom.node]);
  const depth = Math.max(1, ...placed.map((p) => p.depth + 1));
  const total = d.tree.value;
  const rec = d.reconciliation;
  const label = (f: Frame) => `${KIND_WORD[f.kind]}: ${f.name} (${fv(f.value, locale)})`;
  const zoomInto = (target: Frame) => {
    // Find the index path from the current zoom node to target.
    const find = (n: Frame, acc: number[]): number[] | null => {
      if (n === target) return acc;
      for (const [i, c] of (n.children ?? []).entries()) {
        const r = find(c, [...acc, i]);
        if (r) return r;
      }
      return null;
    };
    const rel = find(zoom.node, []);
    if (rel && target.children?.length) setPath([...path, ...rel]);
  };
  if (total === 0 && rec.tree_unknown_requests === 0) return <p className="muted">{t("noData")}</p>;
  return (
    <>
      <section className="card">
        <nav className="crumbs" aria-label="Zoom path">
          {zoom.trail.map((f, i) => (
            <span key={i}>
              {i > 0 && "› "}
              <button onClick={() => setPath(path.slice(0, i))} aria-current={i === zoom.trail.length - 1 ? "location" : undefined}>
                {KIND_WORD[f.kind]} {f.name}
              </button>
            </span>
          ))}
        </nav>
        <p className="muted small">{t("zoom_hint")} {d.metric_label}.</p>
        <div className="icicle" style={{ height: depth * 24 }} role="group" aria-label={d.metric_label}>
          {placed.map((p, i) => (
            <button
              key={i}
              className={`${p.node.kind === "unattributed" ? "unattributed" : ""}`}
              style={{ left: `${p.x * 100}%`, width: `calc(${p.w * 100}% - 1px)`, top: p.depth * 24, background: `var(--f-${p.node.kind})` }}
              title={`${label(p.node)} · ${pct(p.node.value, total)} · ${t("self")} ${fv(p.node.self_value, locale)} · ${t("col_requests")} ${p.node.requests} · ${t("rec_unknown")} ${p.node.unknown_requests}`}
              onClick={() => zoomInto(p.node)}
              onMouseEnter={() => setHover(p.node)}
              onFocus={() => setHover(p.node)}
            >
              {p.w > 0.04 ? label(p.node) : ""}
            </button>
          ))}
        </div>
        <p className="small" aria-live="polite">
          {hover ? `${label(hover)} · ${pct(hover.value, total)} · ${t("col_requests")} ${hover.requests} · ${t("rec_unknown")} ${hover.unknown_requests}` : " "}
        </p>
      </section>
      <div className="split" style={{ gridTemplateColumns: "1fr 1fr" }}>
        <section className="card">
          <h2>{t("reconciliation")}</h2>
          <table>
            <tbody>
              <tr><td>{t("rec_tree")}</td><td className="n">{fv(rec.tree_known, locale)}</td></tr>
              <tr><td>{t("rec_direct")}</td><td className="n">{fv(rec.direct_known, locale)}</td></tr>
              <tr><td>{t("rec_unknown")}</td><td className="n">{rec.tree_unknown_requests} / {rec.direct_unknown_requests}</td></tr>
              <tr><td>{t("rec_unattributed")}</td><td className="n">{fv(rec.unattributed_known, locale)}</td></tr>
              <tr><td>{t("rec_conserved")}</td><td className="n">{rec.conserved ? `✓ ${t("yes")}` : `✗ ${t("no")}`}</td></tr>
            </tbody>
          </table>
        </section>
        <section className="card scroll">
          <h2>{zoom.node.name}</h2>
          <table>
            <thead><tr><th>{t("frame")}</th><th className="n">{t("inclusive")}</th><th className="n">{t("share")}</th><th className="n">{t("rec_unknown")}</th></tr></thead>
            <tbody>
              {(zoom.node.children ?? []).map((c, i) => (
                <tr key={i} className={c.children?.length ? "click" : undefined} onClick={() => c.children?.length && setPath([...path, i])}>
                  <td><span className="small muted">{KIND_WORD[c.kind]}</span> {c.name}</td>
                  <td className="n">{fv(c.value, locale)}</td>
                  <td className="n">{pct(c.value, total)}</td>
                  <td className="n">{c.unknown_requests}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
      </div>
    </>
  );
}
