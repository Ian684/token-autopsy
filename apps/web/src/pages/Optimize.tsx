import { useState } from "react";
import type { OptimizePlan } from "../api";
import { Status, useApp, useAsync } from "../app";
import type { Key } from "../i18n";
import { fmtInt } from "../format";

/** Optimization Lab: rule-based instruction patches (estimates only),
 * preview of the patched text, verification status from the Arena, and the
 * measured Pareto front of evaluated arms. Nothing is written to disk here. */
export function Optimize() {
  const { api, t, locale } = useApp();
  const [text, setText] = useState("");
  const [session, setSession] = useState("");
  const [plan, setPlan] = useState<OptimizePlan | null>(null);
  const [picked, setPicked] = useState<string[]>([]);
  const [preview, setPreview] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const sessions = useAsync(() => api.sessions({ limit: 500 }), []);
  const pareto = useAsync(() => api.pareto(), []);

  const find = async () => {
    setBusy(true);
    setErr(null);
    setPreview(null);
    setPicked([]);
    try {
      setPlan(await api.optimizePlan(text, session || undefined));
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  const show = async () => {
    setErr(null);
    try {
      setPreview((await api.optimizePreview(text, picked, session || undefined)).text);
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
    }
  };
  const toggle = (id: string) => setPicked((p) => (p.includes(id) ? p.filter((x) => x !== id) : [...p, id]));

  return (
    <>
      <h1>{t("nav_optimize")}</h1>
      <p className="muted small">{t("opt_intro")}</p>
      <section className="card">
        <textarea aria-label={t("nav_optimize")} rows={8} style={{ width: "100%" }} value={text} onChange={(e) => setText(e.target.value)} placeholder="# AGENTS.md …" />
        <div className="toolbar">
          <label className="small">
            {t("opt_findings_from")}{" "}
            <select value={session} onChange={(e) => setSession(e.target.value)}>
              <option value="">{t("filter_all")}</option>
              {(sessions.data?.items ?? []).map((x) => (
                <option key={x.session_id} value={x.session_id}>{x.session_id}</option>
              ))}
            </select>
          </label>
          <button className="btn" disabled={busy || !text.trim()} onClick={find}>{t("opt_find")}</button>
        </div>
        {err && <p className="err" role="alert">{err}</p>}
      </section>

      {plan && (
        <>
          <p className="muted small">{plan.note}</p>
          {plan.candidates.length === 0 ? (
            <p className="card">{t("opt_none")}</p>
          ) : (
            plan.candidates.map((p) => {
              const v = plan.verification[p.patch_id];
              return (
                <section className="card small wrap-any" key={p.patch_id} aria-label={p.title}>
                  <label>
                    <input type="checkbox" checked={picked.includes(p.patch_id)} onChange={() => toggle(p.patch_id)} /> <b>{p.title}</b> <span className="mono muted">{p.patch_id}</span>
                  </label>
                  <p>{p.rationale}</p>
                  <p>{t("hypothesis")}: {p.hypothesis}</p>
                  <p>
                    {t("opt_affected")}: ~{fmtInt(p.estimated_affected_tokens, locale)} · {t("opt_size")}: {p.instruction_token_delta > 0 ? "+" : ""}
                    {p.instruction_token_delta}
                  </p>
                  <p>
                    {t("opt_verification")}:{" "}
                    {v?.status === "tested" && v.verdict ? (
                      <span className="pill lv-medium">{t(`v_${v.verdict}` as Key)} ({v.runner})</span>
                    ) : (
                      <span className="pill lv-low">{t("opt_not_tested")}</span>
                    )}
                  </p>
                  <p className="muted">{t("opt_protected")}: {p.must_not_change.join(", ")}</p>
                  <pre className="mono scroll">{p.diff}</pre>
                </section>
              );
            })
          )}
          {plan.candidates.length > 0 && (
            <section className="card">
              <h2>{t("opt_front")}</h2>
              <div className="scroll">
                <table>
                  <thead>
                    <tr><th>{t("opt_combo")}</th><th className="n">{t("opt_affected")}</th><th className="n">{t("opt_size")}</th></tr>
                  </thead>
                  <tbody>
                    {plan.combinations.filter((c) => c.pareto).map((c) => (
                      <tr key={c.patch_ids.join("+")}>
                        <td className="mono small">{c.patch_ids.join(" + ")}</td>
                        <td className="n">~{fmtInt(c.estimated_affected_tokens, locale)}</td>
                        <td className="n">{c.instruction_token_delta > 0 ? "+" : ""}{c.instruction_token_delta}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
              <button className="btn" disabled={picked.length === 0} onClick={show}>{t("opt_preview")} ({picked.length})</button>
              <p className="muted small">{t("opt_apply_cli")}</p>
              {preview !== null && <pre className="mono scroll" aria-label={t("opt_preview")}>{preview}</pre>}
            </section>
          )}
        </>
      )}

      <section className="card">
        <h2>{t("opt_measured")}</h2>
        <Status a={pareto}>
          {(d) =>
            d.items.length === 0 ? (
              <p className="muted small">{t("no_batches")}</p>
            ) : (
              <div className="scroll">
                <table>
                  <thead>
                    <tr><th></th><th>{t("batch")}</th><th>{t("arm")}</th><th>{t("runner")}</th><th className="n">{t("runs")}</th><th className="n">{t("success_rate")}</th><th className="n">{t("tokens_per_run")}</th></tr>
                  </thead>
                  <tbody>
                    {d.items.map((p) => (
                      <tr key={`${p.batch_id}:${p.arm_id}`}>
                        <td>{p.pareto ? <span title="Pareto">★</span> : ""}</td>
                        <td className="small mono">{p.batch_id}</td>
                        <td>{p.arm_id}</td>
                        <td>{p.runner}</td>
                        <td className="n">{p.runs}</td>
                        <td className="n">{p.success_rate === null ? "n/a" : `${Math.round(p.success_rate * 100)}%`}</td>
                        <td className="n">{p.median_tokens === null ? "n/a" : fmtInt(Math.round(p.median_tokens), locale)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
                <p className="muted small">{t("opt_measured_note")}</p>
              </div>
            )
          }
        </Status>
      </section>
    </>
  );
}
