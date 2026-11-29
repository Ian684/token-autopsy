import { useState } from "react";
import type { ExplainResponse, Finding } from "../api";
import { LevelPill, Status, filtersOf, navigate, useApp, useAsync, useLoc } from "../app";
import { fmtInt, fmtTime } from "../format";

const RULES = ["R01", "R02", "R03", "R04", "R05", "R06", "R09"];

export function Waste() {
  const { api, t, locale } = useApp();
  const loc = useLoc();
  const f = { ...filtersOf(loc), session: loc.params.get("session") ?? undefined };
  const min = loc.params.get("min") ?? "medium";
  const rule = loc.params.get("rule") ?? "";
  const selected = loc.params.get("finding");
  const a = useAsync(() => api.findings({ ...f, min_confidence: min, rule }), [f.agent, f.since, f.until, f.session, min, rule]);
  const set = (k: string, v: string | null) => navigate("/waste", { min, rule: rule || null, session: f.session ?? null, finding: selected, [k]: v });
  return (
    <>
      <h1>{t("nav_waste")}</h1>
      <div className="toolbar">
        <label className="small">
          {t("min_confidence")}{" "}
          <select value={min} onChange={(e) => set("min", e.target.value)}>
            <option value="low">{t("low")}</option>
            <option value="medium">{t("medium")}</option>
            <option value="high">{t("high")}</option>
          </select>
        </label>
        <label className="small">
          {t("rule")}{" "}
          <select value={rule} onChange={(e) => set("rule", e.target.value || null)}>
            <option value="">{t("all_rules")}</option>
            {RULES.map((r) => <option key={r} value={r}>{r}</option>)}
          </select>
        </label>
        {f.session && <button className="btn" onClick={() => set("session", null)}>✕ <span className="mono">{f.session}</span></button>}
      </div>
      <p className="muted small">{t("findings_note")}</p>
      <Status a={a}>
        {(d) => {
          const cur = d.items.find((x) => x.finding_id === selected) ?? null;
          return (
            <div className="split">
              <section className="card scroll" style={{ padding: 0 }} aria-label="Findings">
                {d.items.length === 0 ? (
                  <p className="muted" style={{ padding: 12 }}>{t("noData")}</p>
                ) : (
                  <table>
                    <thead><tr><th>{t("rule")}</th><th>{t("confidence")}</th><th>{t("severity")}</th><th>{t("col_session")}</th><th>UTC</th><th>{t("label")}</th></tr></thead>
                    <tbody>
                      {d.items.map((x) => (
                        <tr key={x.finding_id} tabIndex={0} className={`click${x.finding_id === selected ? " sel" : ""}`}
                          onClick={() => set("finding", x.finding_id)} onKeyDown={(e) => e.key === "Enter" && set("finding", x.finding_id)}>
                          <td><b>{x.rule_id}</b> <span className="small muted">{x.rule_name}</span></td>
                          <td><LevelPill level={x.confidence_level} /></td>
                          <td><LevelPill level={x.severity} /></td>
                          <td className="mono small">{x.session_id.slice(0, 18)}</td>
                          <td className="small">{fmtTime(x.time_window[0])}</td>
                          <td className="small">{x.feedback ?? "—"}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                )}
                <p className="muted small" style={{ padding: "0 12px" }}>
                  {d.summary.findings} · {Object.entries(d.summary.by_rule).map(([k, v]) => `${k} ${v}`).join(" · ")} · ~{fmtInt(d.summary.estimated_context_tokens_union, locale)} tokens
                </p>
              </section>
              <aside className="card panel" aria-label={t("evidence")}>
                {cur ? <Evidence key={cur.finding_id} f={cur} onLabelled={a.reload} /> : <p className="muted">{t("select_finding")}</p>}
              </aside>
            </div>
          );
        }}
      </Status>
    </>
  );
}

function Evidence({ f, onLabelled }: { f: Finding; onLabelled: () => void }) {
  const { api, t, locale } = useApp();
  const [lines, setLines] = useState<ExplainResponse | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const label = async (l: string) => {
    setBusy(true);
    setErr(null);
    try {
      await api.label(f.finding_id, l);
      onLabelled();
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  const explain = async () => {
    setErr(null);
    try {
      setLines(await api.explain(f.finding_id));
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
    }
  };
  return (
    <>
      <h2>{f.rule_id} {f.rule_name}</h2>
      <p className="small">
        {t("confidence")} <LevelPill level={f.confidence_level} /> · {t("severity")} <LevelPill level={f.severity} />
        <br />
        <button className="btn" style={{ marginTop: 6 }} onClick={() => navigate(`/sessions/${encodeURIComponent(f.session_id)}`)}>
          <span className="mono">{f.session_id}</span>
        </button>
      </p>
      <h3 className="small">{t("evidence")}</h3>
      <ul className="plain small">{f.evidence.map((e, i) => <li key={i}>{e}</li>)}</ul>
      {f.counterevidence.length > 0 && (
        <>
          <h3 className="small">{t("counterevidence")}</h3>
          <ul className="plain small">{f.counterevidence.map((e, i) => <li key={i}>{e}</li>)}</ul>
        </>
      )}
      <p className="small"><b>{t("basis")}:</b> {f.confidence_basis}</p>
      {f.impact.estimated_context_tokens !== null && (
        <p className="small"><b>{t("impact")}:</b> ~{fmtInt(f.impact.estimated_context_tokens, locale)}</p>
      )}
      <h3 className="small">{t("limitations")}</h3>
      <ul className="plain small muted">{f.limitations.map((e, i) => <li key={i}>{e}</li>)}</ul>
      <h3 className="small">{t("label")}</h3>
      <div className="toolbar">
        {(["accept", "reject", "ignore"] as const).map((l) => (
          <button key={l} className="btn" disabled={busy} aria-pressed={f.feedback === l} onClick={() => label(l)}>{t(l)}</button>
        ))}
      </div>
      <p className="small muted">docs/research/labeling-rubric.md</p>
      <div className="toolbar" style={{ marginTop: 8 }}>
        <button className="btn" onClick={explain}>{t("show_lines")}</button>
      </div>
      {err && <p className="err" role="alert">{err}</p>}
      {lines && (
        <div style={{ marginTop: 8 }}>
          <p className="small muted">{t("lines_notice")}</p>
          <table className="small">
            <tbody>
              {lines.events.map((r) => (
                <tr key={r.event_id}>
                  <td className="small">{fmtTime(r.time).slice(11)}</td>
                  <td className={`role-${r.role}`}>{t(`role_${r.role}` as const)}</td>
                  <td className="mono" style={{ wordBreak: "break-word" }}>{r.shown}</td>
                </tr>
              ))}
            </tbody>
          </table>
          {lines.omitted_middle_events > 0 && <p className="small muted">… {lines.omitted_middle_events} …</p>}
        </div>
      )}
    </>
  );
}
