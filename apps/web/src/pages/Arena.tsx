import { useEffect, useState } from "react";
import type { ArmStats, Comparison, Dist, RunResult, RunStatus } from "../api";
import { Status, navigate, useApp, useAsync, useLoc } from "../app";
import type { Key } from "../i18n";
import { fmtInt } from "../format";

const pct = (x: number | null) => (x === null ? "n/a" : `${Math.round(x * 100)}%`);
const STATUS_COLOR: Record<RunStatus, string> = {
  succeeded: "var(--accent)",
  failed: "var(--danger)",
  unverified: "var(--muted)",
  censored: "var(--c-write)",
  cancelled: "var(--line)",
  error: "var(--danger)",
};

export function Arena() {
  const { api, t } = useApp();
  const loc = useLoc();
  const list = useAsync(() => api.experiments(), []);
  const batch = loc.params.get("batch") ?? "";
  useEffect(() => {
    const last = list.data?.items.at(-1)?.batch_id;
    if (!batch && last) navigate("/arena", { batch: last });
  }, [list.data, batch]);
  return (
    <>
      <h1>{t("nav_arena")}</h1>
      <p className="muted small">{t("arena_intro")}</p>
      <Launch onDone={(id) => { list.reload(); navigate("/arena", { batch: id }); }} />
      <Status a={list}>
        {(l) =>
          l.items.length === 0 ? (
            <p className="card">{t("no_batches")}</p>
          ) : (
            <div className="toolbar">
              <label className="small">
                {t("batch")}{" "}
                <select value={batch} onChange={(e) => navigate("/arena", { batch: e.target.value })}>
                  {l.items.map((b) => (
                    <option key={b.batch_id} value={b.batch_id}>
                      {b.batch_id} · {b.runner} · {b.runs} {t("runs").toLowerCase()} · {b.status}
                    </option>
                  ))}
                </select>
              </label>
            </div>
          )
        }
      </Status>
      {batch && <Detail id={batch} />}
    </>
  );
}

/** Registered manifests: plan preview, free replay, and import of runs the
 * user executed by hand (session IDs only; the browser never sends paths). */
function Launch({ onDone }: { onDone: (batch: string) => void }) {
  const { api, t, data } = useApp();
  const a = useAsync(() => api.manifests(), []);
  const [sel, setSel] = useState("");
  const [lines, setLines] = useState("");
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState<string | null>(null);
  const items = a.data?.items ?? [];
  const m = items.find((x) => x.manifest_id === sel) ?? items[0];
  if (!a.data || items.length === 0 || !m) return null;
  const run = async (f: () => Promise<{ batch_id: string }>, ok: (r: { batch_id: string }) => string) => {
    setBusy(true);
    setMsg(null);
    try {
      const r = await f();
      setMsg(ok(r));
      onDone(r.batch_id);
    } catch (e) {
      setMsg(`${t("error")}: ${e instanceof Error ? e.message : String(e)}`);
    } finally {
      setBusy(false);
    }
  };
  const parsed = lines
    .split("\n")
    .map((l) => l.trim())
    .filter(Boolean)
    .map((l) => {
      const [arm_id, session_id] = l.split(/\s+/, 2);
      return { arm_id: arm_id ?? "", session_id: session_id ?? "" };
    });
  const lim = m.manifest.limits;
  return (
    <section className="card small wrap-any" aria-label={t("registered")}>
      <h2>{t("registered")}</h2>
      <label>
        {t("manifest")}{" "}
        <select value={m.manifest_id} onChange={(e) => setSel(e.target.value)}>
          {items.map((x) => (
            <option key={x.manifest_id} value={x.manifest_id}>{x.manifest_id}</option>
          ))}
        </select>
      </label>
      <p>
        {m.manifest.arms.map((x) => `${x.arm_id} (${x.role}): ${x.strategy}`).join(" · ")}
      </p>
      <p>
        {m.manifest.repeats} × {m.manifest.arms.length} = {m.runs_planned} {t("runs").toLowerCase()} · {m.manifest.order} · seed {m.manifest.seed} · {t("schedule")}: <span className="mono">{m.schedule_preview.join(" ")}{m.runs_planned > m.schedule_preview.length ? " …" : ""}</span>
      </p>
      <p>
        {t("limits")}: tokens/run {lim.max_tokens_per_run ?? "—"} · wall s/run {lim.max_wall_s_per_run ?? "—"} · batch {lim.max_total_tokens ?? "—"}
      </p>
      <div className="toolbar">
        <button className="btn" disabled={busy || !m.replay_available} onClick={() => run(() => api.replayManifest(m.manifest_id), (r) => `${t("replay_done")} ${r.batch_id}`)}>
          {t("run_replay")}
        </button>
        <span className="muted">{m.replay_available ? t("replay_free") : t("replay_unavailable")}</span>
      </div>
      <details>
        <summary>{t("import_manual")}</summary>
        <p className="muted">{t("import_help")}</p>
        <textarea aria-label={t("import_manual")} rows={4} value={lines} onChange={(e) => setLines(e.target.value)} placeholder={"A 0193b1…\nB 0193b2…"} style={{ width: "100%" }} />
        <button className="btn" disabled={busy || parsed.length === 0 || data === "DEMO"} onClick={() => run(() => api.importRuns(m.manifest_id, parsed), (r) => `${t("import_done")} ${r.batch_id}`)}>
          {t("import_run")} ({parsed.length})
        </button>
        {data === "DEMO" && <span className="muted"> {t("import_demo")}</span>}
      </details>
      {msg && <p role="status">{msg}</p>}
    </section>
  );
}
function Detail({ id }: { id: string }) {
  const { api, t } = useApp();
  const a = useAsync(() => api.experiment(id), [id]);
  return (
    <Status a={a}>
      {(d) => {
        const m = d.manifest.manifest;
        return (
          <>
            <section className="card small wrap-any">
              <p>
                <b>{m.experiment_id}</b> · {t("runner")}: <b>{d.runner}</b> · {m.task.task_id} @ <span className="mono">{m.task.baseline}</span> · {m.agent.name}
                {m.agent.model ? ` / ${m.agent.model}` : ""} · spec <span className="mono">{d.manifest.spec_id}</span>
              </p>
              {m.hypothesis && <p>{t("hypothesis")}: {m.hypothesis}</p>}
              <p>
                {m.repeats} × {m.arms.length} · {m.order} · seed {m.seed} · {t("quality_gate")}: ≤ {Math.round(m.quality_gate.non_inferiority_margin * 100)} pt
                {m.quality_gate.pre_registered ? " (pre-registered)" : " (not pre-registered)"}
              </p>
              <ul className="plain">
                {m.arms.map((x) => (
                  <li key={x.arm_id}>
                    <b>{x.arm_id}</b> ({x.role}): {x.strategy}
                  </li>
                ))}
              </ul>
            </section>
            {d.comparisons.map((c, i) => ("error" in c ? <p key={i} className="err">{c.error}</p> : <CompareCard key={i} c={c} runs={d.runs} />))}
            <RunsTable runs={d.runs} />
          </>
        );
      }}
    </Status>
  );
}

function distText(d: Dist, locale: string) {
  if (d.median === null) return "n/a";
  return `${fmtInt(Math.round(d.median), locale)} [${fmtInt(Math.round(d.q1 ?? 0), locale)}–${fmtInt(Math.round(d.q3 ?? 0), locale)}] n=${d.n}`;
}

function CompareCard({ c, runs }: { c: Comparison; runs: RunResult[] }) {
  const { t, locale } = useApp();
  const arms: ArmStats[] = [c.baseline, c.candidate];
  const vkey = `v_${c.verdict}` as Key;
  return (
    <section className="card" aria-label={`${c.baseline.arm_id} vs ${c.candidate.arm_id}`}>
      <h2>
        {c.baseline.arm_id} vs {c.candidate.arm_id}
      </h2>
      <div className="scroll">
        <table>
          <thead>
            <tr>
              <th>{t("arm")}</th>
              <th className="n">{t("runs")}</th>
              <th>{t("success_rate")}</th>
              <th>{t("tokens_per_run")}</th>
              <th>{t("tokens_to_acc")}</th>
              <th className="n">{t("wall_time")}</th>
              <th className="n">{t("regressions")}</th>
            </tr>
          </thead>
          <tbody>
            {arms.map((s) => (
              <tr key={s.arm_id}>
                <td>
                  <b>{s.arm_id}</b>{" "}
                  <span className="small muted">
                    {Object.entries(s.status_counts)
                      .map(([k, v]) => `${k} ${v}`)
                      .join(", ")}
                  </span>
                </td>
                <td className="n">{s.runs}</td>
                <td>
                  {s.successes}/{s.runs} = {pct(s.success_rate)}
                  {s.success_ci95 && <span className="small muted"> ({t("ci95")} {pct(s.success_ci95[0])}–{pct(s.success_ci95[1])})</span>}
                </td>
                <td>{distText(s.tokens_total, locale)}</td>
                <td>{distText(s.tokens_to_acceptance, locale)}</td>
                <td className="n">{s.wall_ms.median === null ? "n/a" : `${Math.round(s.wall_ms.median / 1000)} s`}</td>
                <td className="n">{s.regressions}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <Strip arms={arms.map((s) => s.arm_id)} runs={runs} />
      <p>
        {t("delta_tokens")}: <b>{c.median_tokens_delta === null ? "n/a" : `${c.median_tokens_delta > 0 ? "+" : ""}${fmtInt(Math.round(c.median_tokens_delta), locale)}`}</b>
        {c.delta_ci95 ? (
          <span className="small">
            {" "}
            ({t("ci95")} {fmtInt(Math.round(c.delta_ci95[0]), locale)} … {fmtInt(Math.round(c.delta_ci95[1]), locale)}, bootstrap {c.bootstrap_resamples})
          </span>
        ) : (
          <span className="small muted"> ({t("exploratory")})</span>
        )}
      </p>
      <p>
        {t("savings")}:{" "}
        {c.savings_ratio === null ? (
          <span className="muted">{t("savings_na")}</span>
        ) : (
          <>
            <b>{(c.savings_ratio * 100).toFixed(1)}%</b>
            {c.runner !== "live" && <span className="small muted"> — {t("savings_replay")}</span>}
          </>
        )}
      </p>
      <p>
        {t("verdict")}: <span className={`pill ${c.verdict === "verified_improvement" ? "lv-high" : c.verdict === "quality_not_maintained" ? "lv-low" : "lv-medium"}`}>{t(vkey)}</span>
      </p>
      {c.reasons.length > 0 && (
        <ul className="plain small muted">
          {c.reasons.map((r, i) => (
            <li key={i}>– {r}</li>
          ))}
        </ul>
      )}
    </section>
  );
}

/** One dot per run, by known tokens; colour and shape show the status. */
function Strip({ arms, runs }: { arms: string[]; runs: RunResult[] }) {
  const { locale } = useApp();
  const shown = runs.filter((r) => arms.includes(r.arm_id) && r.status !== "cancelled" && r.status !== "error");
  if (shown.length === 0) return null;
  const max = Math.max(...shown.map((r) => r.tokens_known), 1);
  const W = 600, row = 28, pad = 40;
  const H = arms.length * row + 24;
  const x = (v: number) => pad + (v / max) * (W - pad - 10);
  return (
    <div className="chart">
      <svg viewBox={`0 0 ${W} ${H}`} role="img" aria-label={`known tokens per run for ${arms.join(" and ")}; table above has the numbers`}>
        {arms.map((a, i) => (
          <text key={a} x={pad - 8} y={i * row + 18} textAnchor="end" fontSize="12" fill="var(--fg)">
            {a}
          </text>
        ))}
        <line x1={pad} x2={W - 10} y1={H - 18} y2={H - 18} stroke="var(--line)" />
        <text x={pad} y={H - 4} fontSize="10" fill="var(--muted)">0</text>
        <text x={W - 10} y={H - 4} fontSize="10" fill="var(--muted)" textAnchor="end">{fmtInt(max, locale)}</text>
        {shown.map((r) => {
          const cy = arms.indexOf(r.arm_id) * row + 14;
          const cx = x(r.tokens_known);
          const label = `${r.arm_id}${r.repeat + 1}: ${r.status}, ${fmtInt(r.tokens_known, locale)} tokens`;
          return r.status === "succeeded" ? (
            <circle key={r.seq} cx={cx} cy={cy} r="5" fill={STATUS_COLOR[r.status]} fillOpacity="0.7"><title>{label}</title></circle>
          ) : (
            <rect key={r.seq} x={cx - 5} y={cy - 5} width="10" height="10" fill="none" stroke={STATUS_COLOR[r.status]} strokeWidth="2"><title>{label}</title></rect>
          );
        })}
      </svg>
      <p className="small muted">● succeeded · □ failed / unverified / censored</p>
    </div>
  );
}

function RunsTable({ runs }: { runs: RunResult[] }) {
  const { t, locale } = useApp();
  return (
    <section className="card scroll" aria-label={t("all_runs")}>
      <h2>{t("all_runs")}</h2>
      <table>
        <thead>
          <tr>
            <th className="n">#</th>
            <th>{t("arm")}</th>
            <th>{t("status")}</th>
            <th className="n">tokens</th>
            <th className="n">{t("tokens_to_acc")}</th>
            <th className="n">req</th>
            <th className="n">{t("regressions")}</th>
            <th>{t("progress_bounds")}</th>
            <th>note</th>
          </tr>
        </thead>
        <tbody>
          {runs.map((r) => (
            <tr key={r.seq}>
              <td className="n">{r.seq + 1}</td>
              <td>
                {r.arm_id}
                {r.repeat + 1}
              </td>
              <td className={r.status === "failed" || r.status === "error" ? "err" : undefined}>{r.status}</td>
              <td className="n">{fmtInt(r.tokens_known, locale)}</td>
              <td className="n">{r.tokens_to_acceptance === null ? "—" : fmtInt(r.tokens_to_acceptance, locale)}</td>
              <td className="n">
                {r.requests}
                {r.unknown_requests ? ` (+${r.unknown_requests} ?)` : ""}
              </td>
              <td className="n">{r.regressions}</td>
              <td>{r.final_lower === null ? t("unknown") : `${pct(r.final_lower)} – ${pct(r.final_upper)}`}</td>
              <td className="small muted">{r.censored_by ?? r.note}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  );
}
