import { useEffect } from "react";
import type { ProgressSeries } from "../api";
import { Status, navigate, useApp, useAsync, useLoc } from "../app";
import { fmtInt, fmtMs, fmtTime } from "../format";

const pctx = (x: number) => `${Math.round(x * 100)}%`;

export function Progress() {
  const { api, t } = useApp();
  const loc = useLoc();
  const specs = useAsync(() => api.specs(), []);
  const sessions = useAsync(() => api.sessions({ limit: 500 }), []);
  const spec = loc.params.get("spec") ?? "";
  const session = loc.params.get("session") ?? "";
  const set = (k: string, v: string) => navigate("/progress", { spec, session: session || null, [k]: v || null });
  useEffect(() => {
    const first = specs.data?.items[0]?.spec_id;
    if (!spec && first) navigate("/progress", { spec: first, session: session || null });
  }, [specs.data, spec, session]);
  return (
    <>
      <h1>{t("nav_progress")}</h1>
      <Status a={specs}>
        {(s) =>
          s.items.length === 0 ? (
            <p className="card">{t("no_specs")}</p>
          ) : (
            <div className="toolbar">
              <label className="small">
                {t("spec")}{" "}
                <select value={spec} onChange={(e) => set("spec", e.target.value)}>
                  {s.items.map((x) => <option key={x.spec_id} value={x.spec_id}>{x.spec_id}</option>)}
                </select>
              </label>
              <label className="small">
                {t("session_for_observed")}{" "}
                <select value={session} onChange={(e) => set("session", e.target.value)}>
                  <option value="">—</option>
                  {(sessions.data?.items ?? []).map((x) => <option key={x.session_id} value={x.session_id}>{x.session_id}</option>)}
                </select>
              </label>
            </div>
          )
        }
      </Status>
      {spec && <Report spec={spec} session={session} />}
    </>
  );
}

function Report({ spec, session }: { spec: string; session: string }) {
  const { api, t, locale } = useApp();
  const a = useAsync(() => api.progress(spec, session || null), [spec, session]);
  return (
    <Status a={a}>
      {(d) => (
        <>
          <p className="muted small">{d.definition}. {d.note}</p>
          <section className="card scroll">
            <table>
              <thead><tr><th>{t("check")}</th><th>{t("weight")}</th><th>observe</th></tr></thead>
              <tbody>
                {d.spec.checks.map((c) => (
                  <tr key={c.check_id}>
                    <td><b>{c.check_id}</b> <span className="small muted">{c.description}</span></td>
                    <td>{c.weight}{c.required ? ` · ${t("required")}` : ""}</td>
                    <td className="mono small">{c.observe?.command ?? "—"}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </section>
          {d.observed ? (
            <>
              <Stream title={`${t("stream_observed")} · ${d.observed.session}`} s={d.observed.series} session={d.observed.session} />
              <section className="kpis">
                <div className="card kpi">
                  <span className="muted small">{t("tokens_to_acc")}</span>
                  <span className="v">{d.observed.tokens.tokens_to_acceptance === null ? t("not_accepted") : fmtInt(d.observed.tokens.tokens_to_acceptance, locale)}</span>
                </div>
                <div className="card kpi">
                  <span className="muted small">{t("time_first_pass")}</span>
                  <span className="v">{d.observed.time.time_to_first_pass_ms === null ? t("unknown") : fmtMs(d.observed.time.time_to_first_pass_ms)}</span>
                </div>
                <div className="card kpi">
                  <span className="muted small">{t("time_acceptance")}</span>
                  <span className="v">{d.observed.time.time_to_acceptance_ms === null ? t("not_accepted") : fmtMs(d.observed.time.time_to_acceptance_ms)}</span>
                </div>
                <div className="card kpi">
                  <span className="muted small">{t("recoveries")}</span>
                  <span className="v">
                    {d.observed.time.recoveries.length}
                    {d.observed.time.median_recovery_ms !== null ? ` · ${t("median")} ${fmtMs(d.observed.time.median_recovery_ms)}` : ""}
                    {d.observed.time.unrecovered_regressions ? ` · ${d.observed.time.unrecovered_regressions} ${t("unrecovered")}` : ""}
                  </span>
                </div>
                <div className="card kpi">
                  <span className="muted small">{t("kpi_total")}</span>
                  <span className="v">{fmtInt(d.observed.tokens.tokens_total, locale)}{d.observed.tokens.unknown_requests_total ? ` + ${d.observed.tokens.unknown_requests_total} ${t("unknown").toLowerCase()}` : ""}</span>
                </div>
              </section>
              <section className="card">
                <h2>{t("stalls_title")}</h2>
                {d.observed.stalls.length === 0 ? (
                  <p className="muted small">{t("no_stalls")}</p>
                ) : (
                  <ul className="plain small">
                    {d.observed.stalls.map((x, i) => (
                      <li key={i}>
                        {fmtTime(x.from)} → {fmtTime(x.to)} · {pctx(x.lower)}–{pctx(x.upper)} · {x.observations}× · {fmtInt(x.tokens, locale)} tokens / {x.requests} req · {x.confidence_level}
                        <ul className="plain muted">{x.counterevidence.map((c, j) => <li key={j}>{c}</li>)}</ul>
                      </li>
                    ))}
                  </ul>
                )}
              </section>
            </>
          ) : (
            <p className="muted small">{t("pick_session")}</p>
          )}
          <Stream title={t("stream_runner")} s={d.runner} />
          <Stream title={t("stream_manual")} s={d.manual} />
        </>
      )}
    </Status>
  );
}

/** One progress stream. With `session` (observed stream), each point links
 * to its event in the session replay. */
function Stream({ title, s, session }: { title: string; s: ProgressSeries; session?: string }) {
  const { t } = useApp();
  const n = s.points.length;
  const W = 600, H = 120, pad = 30;
  const x = (i: number) => pad + (n <= 1 ? 0 : (i / (n - 1)) * (W - pad - 10));
  const y = (v: number) => H - 10 - v * (H - 20);
  const path = (key: "lower" | "upper") =>
    s.points.map((p, i) => `${i === 0 ? "M" : "L"}${x(i).toFixed(1)},${y(p[key]).toFixed(1)}${i + 1 < n ? ` H${x(i + 1).toFixed(1)}` : ""}`).join(" ");
  return (
    <section className="card">
      <h2>{title}</h2>
      {n === 0 ? (
        <p className="muted small">{t("no_results")}</p>
      ) : (
        <>
          <p className="small">
            {t("progress_bounds")}: <b>{pctx(s.final_lower)} – {pctx(s.final_upper)}</b> · {t("accepted_at")}: {s.accepted_at ? fmtTime(s.accepted_at) : t("not_accepted")} · {t("regressions")}: {s.regressions}
            {s.flaky_suspects.length > 0 && ` · ${t("flaky")}: ${s.flaky_suspects.join(", ")}`}
          </p>
          <div className="chart">
            <svg viewBox={`0 0 ${W} ${H}`} role="img" aria-label={`${title}: ${pctx(s.final_lower)}–${pctx(s.final_upper)}`}>
              {[0, 0.5, 1].map((g) => (
                <g key={g}>
                  <line x1={pad} x2={W} y1={y(g)} y2={y(g)} stroke="var(--line)" />
                  <text x={pad - 4} y={y(g) + 4} textAnchor="end" fontSize="10" fill="var(--muted)">{pctx(g)}</text>
                </g>
              ))}
              <path d={path("upper")} fill="none" stroke="var(--c-read)" strokeWidth="2" strokeDasharray="5 3" />
              <path d={path("lower")} fill="none" stroke="var(--accent)" strokeWidth="2.5" />
              {s.points.map((p, i) => p.regression && <circle key={i} cx={x(i)} cy={y(p.lower)} r="4" fill="var(--danger)"><title>regression</title></circle>)}
            </svg>
          </div>
          <div className="scroll">
            <table>
              <thead><tr><th>UTC</th><th>{t("check")}</th><th>{t("result")}</th><th className="n">{t("progress_bounds")}</th>{session && <th />}</tr></thead>
              <tbody>
                {s.points.map((p, i) => (
                  <tr key={i}>
                    <td className="small">{fmtTime(p.at)}</td>
                    <td>{p.check_id}</td>
                    <td>{p.passed === true ? `✓ ${t("pass")}` : p.passed === false ? <span className="err">✗ {t("fail")}</span> : `? ${t("unknown")}`}{p.regression ? <b className="err"> ↓ {t("regressions")}</b> : null}</td>
                    <td className="n">{pctx(p.lower)} – {pctx(p.upper)}</td>
                    {session && (
                      <td>
                        <a href="#" onClick={(e) => { e.preventDefault(); navigate(`/sessions/${encodeURIComponent(session)}`, { event: p.evidence }); }}>{t("open_event")}</a>
                      </td>
                    )}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </>
      )}
    </section>
  );
}
