import { useState } from "react";
import type { PromptAuditResponse } from "../api";
import { LevelPill, useApp } from "../app";
import { fmtInt } from "../format";

export function Prompt() {
  const { api, t, locale } = useApp();
  const [text, setText] = useState("");
  const [res, setRes] = useState<PromptAuditResponse | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [showPreview, setShowPreview] = useState(false);
  const run = async () => {
    setBusy(true);
    setErr(null);
    try {
      setRes(await api.promptAudit(text));
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  const a = res?.audit;
  return (
    <>
      <h1>{t("nav_prompt")}</h1>
      <p className="muted small">{t("prompt_intro")}</p>
      <textarea
        aria-label={t("nav_prompt")}
        value={text}
        onChange={(e) => setText(e.target.value)}
        rows={10}
        spellCheck={false}
        className="mono"
        style={{ width: "100%", background: "var(--bg)", color: "var(--fg)", border: "1px solid var(--line)", borderRadius: 6, padding: 8 }}
      />
      <div className="toolbar">
        <button className="btn primary" disabled={busy || !text.trim()} onClick={run}>{t("prompt_run")}</button>
      </div>
      {err && <p className="err" role="alert">{err}</p>}
      {a && (
        <>
          <section className="kpis">
            <div className="card kpi"><span className="muted small">{t("est_tokens")}</span><span className="v">~{fmtInt(a.estimated_tokens, locale)}</span></div>
            <div className="card kpi"><span className="muted small">{t("lines_word")}</span><span className="v">{fmtInt(a.lines, locale)}</span></div>
            <div className="card kpi"><span className="muted small">{t("issues")}</span><span className="v">{a.issues.length}</span></div>
            <div className="card kpi"><span className="muted small">{t("removable")}</span><span className="v">{a.removable_lines.length} (~{a.removable_estimated_tokens})</span></div>
          </section>
          <section className="card">
            <h2>{t("issues")}</h2>
            {a.issues.length === 0 ? (
              <p className="muted small">{t("no_issues")}</p>
            ) : (
              <ul className="plain">
                {a.issues.map((i, k) => (
                  <li key={k} style={{ marginBottom: 10 }}>
                    <b>{i.kind}</b> <LevelPill level={i.confidence_level} /> <span className="small muted">L{i.lines.join(", L")}{i.similarity !== null ? ` · ${i.similarity.toFixed(2)}` : ""}</span>
                    {i.excerpt.map((e, j) => <div key={j} className="mono small">“{e}”</div>)}
                    {i.counterevidence.map((c, j) => <div key={j} className="small muted">– {c}</div>)}
                    <div className="small">→ {i.recommendation}</div>
                  </li>
                ))}
              </ul>
            )}
          </section>
          <section className="card scroll">
            <h2>{t("sections")}</h2>
            <table>
              <thead><tr><th>#</th><th>{t("sections")}</th><th className="n">{t("est_tokens")}</th></tr></thead>
              <tbody>
                {[...a.sections].sort((x, y) => y.estimated_tokens - x.estimated_tokens).map((s) => (
                  <tr key={s.line}><td className="small">L{s.line}</td><td>{s.heading}</td><td className="n">~{fmtInt(s.estimated_tokens, locale)}</td></tr>
                ))}
              </tbody>
            </table>
          </section>
          {a.removable_lines.length > 0 && (
            <section className="card">
              <button className="btn" aria-expanded={showPreview} onClick={() => setShowPreview(!showPreview)}>{t("preview")}</button>
              {showPreview && <pre className="mono small" style={{ whiteSpace: "pre-wrap" }}>{res?.compacted_preview}</pre>}
            </section>
          )}
          <ul className="plain small muted">{a.limitations.map((l, i) => <li key={i}>{l}</li>)}</ul>
        </>
      )}
    </>
  );
}
