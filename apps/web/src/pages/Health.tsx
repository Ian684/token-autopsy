import { useState } from "react";
import { Status, useApp, useAsync } from "../app";
import { fmtInt } from "../format";
import { DataSettings } from "./DataSettings";

export function Health() {
  const { api, t, locale, data } = useApp();
  const a = useAsync(() => api.capabilities(), []);
  const [scan, setScan] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const rescan = async () => {
    setBusy(true);
    try {
      const r = await api.rescan();
      setScan(`${t("rescan_done")}: ${r.files} files, +${r.report.usage_inserted} requests, +${r.report.events_inserted} events, ${r.failures} failures`);
      a.reload();
    } catch (e) {
      setScan(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <>
      <h1>{t("nav_health")}</h1>
      <Status a={a}>
        {(c) => {
          const d = c.import_diagnostics;
          const agents = Object.keys(c.capabilities);
          const caps = [...new Set(agents.flatMap((a) => Object.keys(c.capabilities[a] ?? {})))];
          return (
            <>
              <section className="kpis">
                <div className="card kpi"><span className="muted small">{t("sources")}</span><span className="v">{fmtInt(c.sources, locale)}</span></div>
                <div className="card kpi"><span className="muted small">{t("records")}</span><span className="v">{fmtInt(d.records, locale)}</span></div>
                <div className="card kpi"><span className="muted small">{t("corrupt")}</span><span className="v">{fmtInt(d.corrupt_lines, locale)}</span></div>
                <div className="card kpi"><span className="muted small">{t("oversized")}</span><span className="v">{fmtInt(d.oversized_lines, locale)}</span></div>
                <div className="card kpi"><span className="muted small">{t("repeats")}</span><span className="v">{fmtInt(d.duplicate_records, locale)}</span></div>
                <div className="card kpi"><span className="muted small">{t("unknown_kinds")}</span><span className="v">{fmtInt(Object.values(d.unknown_types).reduce((s, x) => s + x, 0), locale)}</span></div>
              </section>
              <section className="card">
                <h2>{t("versions")}</h2>
                <p className="small mono">
                  token-autopsy {c.version} · AIR {c.air_schema} · DB schema v{c.db_schema_version} · rules {c.rule_version} ·{" "}
                  {Object.entries(c.adapters).map(([k, v]) => `${k} ${v}`).join(" · ")}
                </p>
                <p className="small"><b>{t("network")}:</b> {c.network}</p>
              </section>
              <section className="card scroll">
                <h2>{t("capabilities")}</h2>
                <table>
                  <thead><tr><th /> {agents.map((a) => <th key={a}>{a}</th>)}</tr></thead>
                  <tbody>
                    {caps.map((k) => (
                      <tr key={k}><td className="small">{k}</td>{agents.map((a) => <td key={a} className="small">{c.capabilities[a]?.[k] ?? "—"}</td>)}</tr>
                    ))}
                  </tbody>
                </table>
              </section>
              <section className="card">
                <h2>{t("authorized")}</h2>
                {c.authorized_roots.length === 0 ? <p className="muted small">{t("none")}</p> : (
                  <ul className="plain small mono">{c.authorized_roots.map((r, i) => <li key={i}>{r.provider}: {r.path}</li>)}</ul>
                )}
                <div className="toolbar">
                  <button className="btn primary" onClick={rescan} disabled={busy || data === "DEMO"}>{t("rescan")}</button>
                  {data === "DEMO" && <span className="muted small">{t("rescan_demo")}</span>}
                </div>
                {scan && <p className="small" role="status">{scan}</p>}
              </section>
            </>
          );
        }}
      </Status>
      <DataSettings />
    </>
  );
}
