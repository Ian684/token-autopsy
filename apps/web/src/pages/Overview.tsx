import { useState } from "react";
import type { DayUsage, UsageResponse } from "../api";
import { bucketize, type Bucket } from "../format";
import { Status, filtersOf, navigate, useApp, useAsync, useLoc } from "../app";
import { compact, fmtInt, fmtTally } from "../format";

const PARTS = [
  ["input_uncached", "kpi_uncached", "--c-uncached"],
  ["input_cache_read", "kpi_cache_read", "--c-read"],
  ["input_cache_write", "kpi_cache_write", "--c-write"],
  ["output_total", "kpi_output", "--c-output"],
] as const;

export function Overview() {
  const { api, t } = useApp();
  const loc = useLoc();
  const f = filtersOf(loc);
  const a = useAsync(() => api.usage(f), [f.agent, f.since, f.until]);
  return (
    <>
      <h1>{t("nav_overview")}</h1>
      <Status a={a}>{(d) => <Body d={d} />}</Status>
    </>
  );
}

function Body({ d }: { d: UsageResponse }) {
  const { t, locale } = useApp();
  const u = d.usage;
  const unk = t("unknown");
  const cost = d.cost;
  const costText = cost.coverage === "none" ? t("cost_na") : cost.coverage === "partial" ? `$${cost.usd} (${t("cost_partial")})` : `$${cost.usd}`;
  if (u.requests === 0) return <p className="muted">{t("noData")}</p>;
  return (
    <>
      <section className="kpis" aria-label="Totals">
        {(
          [
            ["kpi_requests", fmtInt(u.requests, locale)],
            ["kpi_total", fmtTally(u.total, unk, locale)],
            ["kpi_uncached", fmtTally(u.input_uncached, unk, locale)],
            ["kpi_cache_read", fmtTally(u.input_cache_read, unk, locale)],
            ["kpi_cache_write", fmtTally(u.input_cache_write, unk, locale)],
            ["kpi_output", fmtTally(u.output_total, unk, locale)],
            ["kpi_reasoning", fmtTally(u.reasoning_subset, unk, locale)],
          ] as const
        ).map(([k, v]) => (
          <div className="card kpi" key={k}>
            <span className="muted small">{t(k)}</span>
            <span className="v">{v}</span>
          </div>
        ))}
        <div className="card kpi" title={cost.basis}>
          <span className="muted small">{t("kpi_cost")}</span>
          <span className="v">{costText}</span>
          <span className="muted small">
            {cost.priced_requests} {t("priced")} · {cost.unpriced_requests} N/A
          </span>
        </div>
      </section>
      <p className="muted small">{t("cost_note")}</p>
      <Daily days={d.daily} />
    </>
  );
}

function Daily({ days }: { days: DayUsage[] }) {
  const { t, locale } = useApp();
  const [asTable, setAsTable] = useState(false);
  const [bucket, setBucket] = useState<Bucket>("day");
  const rows = bucketize(days, bucket);
  const dated = rows.filter((d) => d.day !== "unknown");
  const max = Math.max(1, ...dated.map((d) => d.usage.total.known));
  const W = 900, H = 240, pad = 40, bw = Math.min(48, Math.max(2, (W - pad - 10) / Math.max(1, dated.length) - 2));
  return (
    <section className="card chart" aria-labelledby="daily-h">
      <div className="toolbar" style={{ justifyContent: "space-between" }}>
        <h2 id="daily-h">{t("daily_title")}</h2>
        <label className="small">
          {t("group_by")}{" "}
          <select value={bucket} onChange={(e) => setBucket(e.target.value as Bucket)}>
            <option value="day">{t("by_day")}</option>
            <option value="week">{t("by_week")}</option>
            <option value="month">{t("by_month")}</option>
          </select>
        </label>
        <button className="btn" onClick={() => setAsTable(!asTable)} aria-pressed={asTable}>
          {asTable ? t("show_chart") : t("show_table")}
        </button>
      </div>
      <p className="muted small">{t("daily_hint")}</p>
      {asTable ? (
        <div className="scroll">
          <table>
            <thead>
              <tr>
                <th>{t("day")}</th>
                {PARTS.map(([, k]) => <th className="n" key={k}>{t(k)}</th>)}
                <th className="n">{t("kpi_total")}</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((d) => (
                <tr key={d.day} className="click" onClick={() => d.day !== "unknown" && navigate("/", { since: d.since, until: d.until })}>
                  <td>{d.day}</td>
                  {PARTS.map(([p]) => <td className="n" key={p}>{fmtTally(d.usage[p], t("unknown"), locale)}</td>)}
                  <td className="n">{fmtTally(d.usage.total, t("unknown"), locale)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : (
        <>
          <svg viewBox={`0 0 ${W} ${H + 24}`} role="img" aria-label={`${t("daily_title")}: ${dated.length} days`}>
            {[0, 0.5, 1].map((g) => (
              <g key={g}>
                <line x1={pad} x2={W} y1={H - g * (H - 10)} y2={H - g * (H - 10)} stroke="var(--line)" />
                <text x={pad - 4} y={H - g * (H - 10) + 4} textAnchor="end" fontSize="10" fill="var(--muted)">{compact(max * g)}</text>
              </g>
            ))}
            {dated.map((d, i) => {
              let y = H;
              const x = pad + 4 + i * (bw + 2);
              return (
                <g key={d.day} style={{ cursor: "pointer" }} onClick={() => navigate("/", { since: d.since, until: d.until })}>
                  <title>{`${d.day}: ${fmtTally(d.usage.total, t("unknown"), locale)}`}</title>
                  {PARTS.map(([p, , color]) => {
                    const h = (d.usage[p].known / max) * (H - 10);
                    y -= h;
                    return <rect key={p} x={x} y={y} width={bw} height={Math.max(0, h)} fill={`var(${color})`} />;
                  })}
                  {(dated.length <= 16 || i % Math.ceil(dated.length / 12) === 0) && (
                    <text x={x + bw / 2} y={H + 14} textAnchor="middle" fontSize="10" fill="var(--muted)">{bucket === "month" ? d.day : d.day.slice(5)}</text>
                  )}
                </g>
              );
            })}
          </svg>
          <div className="legend">
            {PARTS.map(([p, k, c]) => (
              <span key={p}><span className="sw" style={{ background: `var(${c})` }} />{t(k)}</span>
            ))}
          </div>
        </>
      )}
    </section>
  );
}
