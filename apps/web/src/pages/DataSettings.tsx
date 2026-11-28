import { useState } from "react";
import type { PurgePlan, PurgeScope } from "../api";
import { Status, useApp, useAsync } from "../app";
import { fmtInt } from "../format";

type Kind = "agent" | "session" | "before" | "all" | "everything";

/** Retention, purge (preview → delete exactly that) and rebuild. Only
 * Token Autopsy's own rows change; log files are never touched. */
export function DataSettings() {
  const { api, t, locale, data } = useApp();
  const s = useAsync(() => api.settings(), []);
  const demo = data === "DEMO";
  const [days, setDays] = useState("");
  const [kind, setKind] = useState<Kind>("before");
  const [value, setValue] = useState("");
  const [plan, setPlan] = useState<PurgePlan | null>(null);
  const [msg, setMsg] = useState<string | null>(null);
  const [rebuild, setRebuild] = useState<{ imported_files: number; missing_files: number } | null>(null);
  const [busy, setBusy] = useState(false);

  const scope = (): PurgeScope => {
    if (kind === "all") return { all: true };
    if (kind === "everything") return { everything: true };
    if (kind === "agent") return { agent: value || "codex" };
    if (kind === "session") return { session_id: value };
    return { before: value };
  };
  const act = async (f: () => Promise<string | void>) => {
    setBusy(true);
    setMsg(null);
    try {
      const m = await f();
      if (m) setMsg(m);
    } catch (e) {
      setMsg(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="card" aria-label={t("set_title")}>
      <h2>{t("set_title")}</h2>
      <p className="muted small">{t("set_intro")}</p>
      <Status a={s}>
        {(d) => (
          <>
            <p className="small">
              {fmtInt(d.sessions, locale)} {t("set_sessions")} · {fmtInt(d.events, locale)} {t("set_events")} · {fmtInt(d.requests, locale)} {t("set_requests")} · {t("network")}: {d.network} · {t("set_telemetry")}: {d.telemetry}
            </p>

            <h3>{t("set_retention")}</h3>
            <p className="small">
              {d.retention_days === null ? t("set_keep_all") : `${t("set_keep")} ${d.retention_days} ${t("set_days")}`}
            </p>
            <div className="toolbar">
              <label className="small">
                {t("set_days_label")} <input type="number" min={1} max={36500} value={days} onChange={(e) => setDays(e.target.value)} style={{ width: "7em" }} />
              </label>
              <button className="btn" disabled={busy || demo || !days} onClick={() => act(async () => { await api.setSettings(Number(days)); s.reload(); return t("set_saved"); })}>
                {t("set_save")}
              </button>
              <button className="btn" disabled={busy || demo || d.retention_days === null} onClick={() => act(async () => { await api.setSettings(null); s.reload(); return t("set_saved"); })}>
                {t("set_keep_all_btn")}
              </button>
            </div>

            <h3>{t("set_purge")}</h3>
            <div className="toolbar">
              <label className="small">
                {t("set_scope")}{" "}
                <select value={kind} onChange={(e) => { setKind(e.target.value as Kind); setPlan(null); setValue(""); }}>
                  <option value="before">{t("set_scope_before")}</option>
                  <option value="agent">{t("set_scope_agent")}</option>
                  <option value="session">{t("set_scope_session")}</option>
                  <option value="all">{t("set_scope_all")}</option>
                  <option value="everything">{t("set_scope_everything")}</option>
                </select>
              </label>
              {kind === "before" && <input aria-label={t("set_scope_before")} type="date" value={value} onChange={(e) => { setValue(e.target.value); setPlan(null); }} />}
              {kind === "agent" && (
                <select aria-label={t("set_scope_agent")} value={value || "codex"} onChange={(e) => { setValue(e.target.value); setPlan(null); }}>
                  <option value="codex">codex</option>
                  <option value="claude">claude</option>
                  <option value="air">air</option>
                </select>
              )}
              {kind === "session" && <input aria-label={t("set_scope_session")} value={value} onChange={(e) => { setValue(e.target.value); setPlan(null); }} />}
              <button className="btn" disabled={busy || demo} onClick={() => act(async () => { setPlan((await api.purge(scope())).plan ?? null); })}>
                {t("set_preview")}
              </button>
            </div>
            {plan && (
              <div className="card small" role="region" aria-label={t("set_preview")}>
                <p>
                  {t("set_will_delete")}: {plan.counts.sessions} {t("set_sessions")}, {plan.counts.events} {t("set_events")}, {plan.counts.usage} {t("set_requests")}
                  {plan.counts.cursors_forgotten ? `, ${plan.counts.cursors_forgotten} ${t("set_cursors")}` : ""}
                  {kind === "everything" ? `, ${plan.counts.labels} ${t("set_labels")}, ${plan.counts.acceptance_specs} ${t("set_specs")}, ${plan.counts.experiment_batches} ${t("set_batches")}, ${plan.counts.authorized_folders} ${t("set_folders")}` : ""}
                </p>
                <ul className="plain muted">{plan.notes.map((n) => <li key={n}>{n}</li>)}</ul>
                <button
                  className="btn danger"
                  disabled={busy}
                  onClick={() =>
                    act(async () => {
                      const r = await api.purge(scope(), plan.confirm_token);
                      setPlan(null);
                      s.reload();
                      return `${t("set_deleted")}: ${r.deleted?.usage ?? 0} ${t("set_requests")}, ${r.deleted?.events ?? 0} ${t("set_events")}`;
                    })
                  }
                >
                  {t("set_delete_exactly")}
                </button>
              </div>
            )}

            <h3>{t("set_rebuild")}</h3>
            <p className="muted small">{t("set_rebuild_help")}</p>
            <div className="toolbar">
              <button className="btn" disabled={busy || demo} onClick={() => act(async () => { setRebuild(await api.rebuild(false)); })}>{t("set_preview")}</button>
              {rebuild && (
                <>
                  <span className="small">
                    {rebuild.imported_files} {t("set_files")}
                    {rebuild.missing_files > 0 ? ` · ${rebuild.missing_files} ${t("set_missing")}` : ""}
                  </span>
                  <button className="btn danger" disabled={busy} onClick={() => act(async () => { const r = await api.rebuild(true); setRebuild(null); s.reload(); return `${t("set_rebuilt")}: ${r.files ?? 0} ${t("set_files")}`; })}>
                    {t("set_rebuild_now")}
                  </button>
                </>
              )}
            </div>
            {demo && <p className="muted small">{t("set_demo")}</p>}
            {msg && <p className="small" role="status">{msg}</p>}
          </>
        )}
      </Status>
    </section>
  );
}
