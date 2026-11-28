import { useEffect, useMemo, useState } from "react";
import type { EventItem, SessionSummary } from "../api";
import { Status, filtersOf, navigate, useApp, useAsync, useLoc } from "../app";
import { fmtInt, fmtMs, fmtTally, fmtTime } from "../format";

type SortKey = "first" | "requests" | "total";

export function Sessions() {
  const { api, t, locale } = useApp();
  const loc = useLoc();
  const f = filtersOf(loc);
  const q = loc.params.get("q") ?? "";
  const sort = (loc.params.get("sort") as SortKey | null) ?? "first";
  const [extra, setExtra] = useState<SessionSummary[]>([]);
  const [cursor, setCursor] = useState<string | null>(null);
  const a = useAsync(() => api.sessions({ ...f, q, limit: 200 }), [f.agent, f.since, f.until, q]);
  useEffect(() => {
    setExtra([]);
    setCursor(a.data?.next_cursor ?? null);
  }, [a.data]);
  const more = async () => {
    if (!cursor) return;
    const p = await api.sessions({ ...f, q, limit: 200, cursor });
    setExtra((x) => [...x, ...p.items]);
    setCursor(p.next_cursor);
  };
  return (
    <>
      <h1>{t("nav_sessions")}</h1>
      <div className="toolbar">
        <input
          type="search"
          aria-label={t("sessions_search")}
          placeholder={t("sessions_search")}
          defaultValue={q}
          onKeyDown={(e) => e.key === "Enter" && navigate("/sessions", { q: (e.target as HTMLInputElement).value || null })}
        />
      </div>
      <Status a={a}>
        {(d) => {
          const rows = [...d.items, ...extra];
          const sorted = [...rows].sort((x, y) =>
            sort === "requests" ? y.usage.requests - x.usage.requests
            : sort === "total" ? y.usage.total.known - x.usage.total.known
            : (y.first_timestamp_utc ?? "").localeCompare(x.first_timestamp_utc ?? ""),
          );
          const th = (k: SortKey, label: string, n = false) => (
            <th className={n ? "n" : undefined} aria-sort={sort === k ? "descending" : "none"}>
              <button className="btn" style={{ padding: "0 6px" }} onClick={() => navigate("/sessions", { sort: k, q: q || null })}>{label}{sort === k ? " ▼" : ""}</button>
            </th>
          );
          return rows.length === 0 ? (
            <p className="muted">{t("noData")}</p>
          ) : (
            <>
              <div className="scroll card" style={{ padding: 0 }}>
                <table>
                  <thead>
                    <tr>
                      <th>{t("col_agent")}</th>
                      <th>{t("col_session")}</th>
                      {th("first", t("col_first"))}
                      {th("requests", t("col_requests"), true)}
                      {th("total", t("col_total"), true)}
                      <th>{t("col_models")}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {sorted.map((s) => (
                      <tr key={`${s.provider}:${s.session_id}`} className="click" tabIndex={0}
                        onClick={() => navigate(`/sessions/${encodeURIComponent(s.session_id)}`)}
                        onKeyDown={(e) => e.key === "Enter" && navigate(`/sessions/${encodeURIComponent(s.session_id)}`)}>
                        <td>{s.provider}</td>
                        <td className="mono">{s.session_id}</td>
                        <td>{fmtTime(s.first_timestamp_utc)}</td>
                        <td className="n">{fmtInt(s.usage.requests, locale)}</td>
                        <td className="n">{fmtTally(s.usage.total, t("unknown"), locale)}</td>
                        <td className="small">{s.models.join(", ")}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
              <p className="muted small">
                {rows.length} {t("shown_of")} {d.total}{" "}
                {cursor && <button className="btn" onClick={more}>{t("load_more")}</button>}
              </p>
            </>
          );
        }}
      </Status>
    </>
  );
}

export function SessionDetail({ id }: { id: string }) {
  const { api, t, locale } = useApp();
  const s = useAsync(() => api.session(id), [id]);
  const g = useAsync(() => api.graph(id), [id]);
  return (
    <>
      <div className="toolbar">
        <button className="btn" onClick={() => navigate("/sessions")}>← {t("back")}</button>
        <h1 className="mono" style={{ fontSize: 16 }}>{id}</h1>
      </div>
      <Status a={s}>
        {(d) => (
          <>
            <section className="kpis">
              <div className="card kpi"><span className="muted small">{t("col_agent")}</span><span className="v">{d.session.provider}</span></div>
              <div className="card kpi"><span className="muted small">{t("kpi_requests")}</span><span className="v">{fmtInt(d.session.usage.requests, locale)}</span></div>
              <div className="card kpi"><span className="muted small">{t("kpi_total")}</span><span className="v">{fmtTally(d.session.usage.total, t("unknown"), locale)}</span></div>
              {d.timeline && (
                <>
                  <div className="card kpi"><span className="muted small">{t("span")}</span><span className="v">{fmtMs(d.timeline.span_ms, t("unknown"))}</span></div>
                  <div className="card kpi"><span className="muted small">{t("tool_wall")}</span><span className="v">{fmtMs(d.timeline.tool_wall_ms)}</span></div>
                  <div className="card kpi"><span className="muted small">{t("tool_work")}</span><span className="v">{fmtMs(d.timeline.tool_work_ms)}</span></div>
                  <div className="card kpi"><span className="muted small">{t("unpaired")}</span><span className="v">{d.timeline.unpaired_calls}</span></div>
                </>
              )}
            </section>
            <div className="toolbar">
              <button className="btn" onClick={() => navigate("/profiler", { session: id })}>{t("open_profiler")}</button>
              <button className="btn" onClick={() => navigate("/waste", { session: id })}>{t("open_waste")}</button>
            </div>
            <Family id={id} parent={d.session.parent_session_id} />
            {d.timeline && d.timeline.idle_gaps.length > 0 && (
              <p className="muted small">
                {t("idle_gaps")}: {d.timeline.idle_gaps.map((x) => fmtMs(x.end_ms - x.start_ms)).join(", ")}
              </p>
            )}
          </>
        )}
      </Status>
      <section className="card">
        <h2>{t("graph_title")}</h2>
        <Status a={g}>
          {(gr) => (
            <>
              <p className="small">
                {gr.summary.distinct_states} {t("graph_states")} · {gr.summary.cycles.length} {t("graph_cycles")} ·{" "}
                <span className="muted">{Object.entries(gr.summary.nodes).map(([k, v]) => `${k} ${v}`).join(" · ")}</span>
              </p>
              {gr.summary.cycles.length === 0 ? (
                <p className="muted small">{t("graph_none")}</p>
              ) : (
                <ul className="plain small">
                  {gr.summary.cycles.map((c, i) => (
                    <li key={i}>{c.states} states / {c.visits} visits · {fmtTime(c.first_time)} → {fmtTime(c.last_time)}{c.involves_failure ? " · ✗" : ""}</li>
                  ))}
                </ul>
              )}
            </>
          )}
        </Status>
      </section>
      <Replay id={id} />
    </>
  );
}

/** Parent and child sessions (subagents), from observed parent links. */
function Family({ id, parent }: { id: string; parent: string | null }) {
  const { api, t } = useApp();
  const all = useAsync(() => api.sessions({ limit: 500 }), []);
  const children = (all.data?.items ?? []).filter((x) => x.parent_session_id === id);
  if (!parent && children.length === 0) return null;
  const link = (sid: string) => (
    <a key={sid} href="#" className="mono" onClick={(e) => { e.preventDefault(); navigate(`/sessions/${encodeURIComponent(sid)}`); }}>{sid}</a>
  );
  return (
    <section className="card small" aria-label={t("family")}>
      {parent && <p>{t("parent_session")}: {link(parent)}</p>}
      {children.length > 0 && (
        <p>
          {t("child_sessions")} ({children.length}):{" "}
          {children.map((c, i) => <span key={c.session_id}>{i > 0 ? ", " : ""}{link(c.session_id)}</span>)}
        </p>
      )}
    </section>
  );
}

function Replay({ id }: { id: string }) {
  const { api, t } = useApp();
  const ev = useAsync(() => api.events(id), [id]);
  const items: EventItem[] = useMemo(() => ev.data?.items ?? [], [ev.data]);
  const [pos, setPos] = useState(0);
  const [playing, setPlaying] = useState(false);
  const target = useLoc().params.get("event");
  useEffect(() => {
    if (!target) return;
    const i = items.findIndex((e) => e.event_id === target);
    if (i >= 0) setPos(i);
  }, [target, items]);
  useEffect(() => {
    if (!playing) return;
    const h = setInterval(() => setPos((p) => {
      if (p + 1 >= items.length) { setPlaying(false); return p; }
      return p + 1;
    }), 600);
    return () => clearInterval(h);
  }, [playing, items.length]);
  useEffect(() => {
    document.getElementById(`ev-${pos}`)?.scrollIntoView({ block: "nearest" });
  }, [pos]);
  return (
    <section className="card" aria-labelledby="replay-h"
      onKeyDown={(e) => {
        if (e.key === "ArrowRight") setPos((p) => Math.min(items.length - 1, p + 1));
        if (e.key === "ArrowLeft") setPos((p) => Math.max(0, p - 1));
      }}>
      <h2 id="replay-h">{t("replay")}</h2>
      <p className="muted small">{t("replay_note")}</p>
      <div className="toolbar">
        <button className="btn" onClick={() => setPos((p) => Math.max(0, p - 1))} aria-label={t("step_back")}>◀</button>
        <button className="btn primary" onClick={() => setPlaying(!playing)}>{playing ? t("pause") : t("play")}</button>
        <button className="btn" onClick={() => setPos((p) => Math.min(items.length - 1, p + 1))} aria-label={t("step_fwd")}>▶</button>
        <span className="muted small" aria-live="polite">{items.length ? `${pos + 1} / ${items.length}${ev.data && ev.data.total > items.length ? ` (${ev.data.total})` : ""}` : ""}</span>
      </div>
      <Status a={ev}>
        {() => (
          <div className="scroll" style={{ maxHeight: 360 }}>
            <table>
              <thead><tr><th>#</th><th>UTC</th><th>{t("type")}</th><th>{t("tool")}</th><th>{t("status")}</th></tr></thead>
              <tbody>
                {items.map((e, i) => (
                  <tr id={`ev-${i}`} key={e.event_id} className={`click ev-row${i === pos ? " current" : ""}`} onClick={() => setPos(i)} aria-current={i === pos ? "step" : undefined}>
                    <td className="n">{i + 1}</td>
                    <td className="small">{fmtTime(e.time)}</td>
                    <td className="small">{e.type}</td>
                    <td className="small">{e.tool_name ?? ""}{e.tool_class ? ` · ${e.tool_class}` : ""}</td>
                    <td className="small">
                      {e.is_error === true ? <span className="err">✗ {t("failed")}{e.error_class ? ` (${e.error_class})` : ""}</span> : e.is_error === false ? `✓ ${t("ok")}` : ""}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </Status>
    </section>
  );
}
