import { useEffect, useState } from "react";
import type { Wrapped } from "../api";
import { Status, filtersOf, useApp, useAsync, useLoc } from "../app";
import { fmtInt, fmtTally } from "../format";

function save(blob: Blob, name: string) {
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

function dataUrl(blob: Blob): Promise<string> {
  return new Promise((ok, fail) => {
    const r = new FileReader();
    r.onload = () => ok(String(r.result));
    r.onerror = () => fail(r.error);
    r.readAsDataURL(blob);
  });
}

/** Reports & Wrapped: a period summary with a share card (aggregates only),
 * and redacted HTML/JSON/CSV report downloads. Nothing is shared
 * automatically; files are only saved when you click. */
export function Reports() {
  const { api, t } = useApp();
  const loc = useLoc();
  const f = filtersOf(loc);
  const [period, setPeriod] = useState("week");
  const [date, setDate] = useState("");
  const q = { agent: f.agent, period, date: date || undefined };
  const w = useAsync(() => api.wrapped(q), [f.agent, period, date]);
  const [img, setImg] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [preview, setPreview] = useState<string | null>(null);
  const cardPath = (fmt: string) => `/wrapped${api.qs({ ...q, format: fmt })}`;
  const reportPath = (fmt: string) => `/reports${api.qs({ agent: f.agent, since: f.since, until: f.until, session: f.session, format: fmt })}`;

  useEffect(() => {
    let live = true;
    setImg(null);
    api
      .blob(cardPath("png"))
      .then(dataUrl)
      .then((u) => live && setImg(u))
      .catch((e: unknown) => live && setErr(e instanceof Error ? e.message : String(e)));
    return () => {
      live = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [api, f.agent, period, date]);

  const download = async (path: string, name: string) => {
    setErr(null);
    try {
      save(await api.blob(path), name);
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
    }
  };
  const showCsv = async () => {
    setErr(null);
    try {
      setPreview((await (await api.blob(reportPath("csv"))).text()).split("\n").slice(0, 12).join("\n"));
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
    }
  };

  return (
    <>
      <h1>{t("nav_reports")}</h1>
      <p className="muted small">{t("rep_intro")}</p>
      <section className="card" aria-label={t("wrapped")}>
        <h2>{t("wrapped")}</h2>
        <div className="toolbar">
          <label className="small">
            {t("period")}{" "}
            <select value={period} onChange={(e) => setPeriod(e.target.value)}>
              <option value="week">{t("period_week")}</option>
              <option value="month">{t("period_month")}</option>
              <option value="all">{t("period_all")}</option>
            </select>
          </label>
          {period !== "all" && (
            <label className="small">
              {t("period_date")} <input type="date" value={date} onChange={(e) => setDate(e.target.value)} />
            </label>
          )}
        </div>
        <Status a={w}>{(d) => <Summary w={d} />}</Status>
        {img ? <img className="card-img" src={img} alt={t("card_alt")} /> : <p className="muted small">{t("loading")}</p>}
        <div className="toolbar">
          <button className="btn" onClick={() => download(cardPath("png"), "token-autopsy-wrapped.png")}>{t("download_png")}</button>
          <button className="btn" onClick={() => download(cardPath("svg"), "token-autopsy-wrapped.svg")}>{t("download_svg")}</button>
          <button className="btn" onClick={() => download(cardPath("json"), "token-autopsy-wrapped.json")}>{t("download_json")}</button>
        </div>
        <p className="muted small">{t("card_note")}</p>
      </section>

      <section className="card" aria-label={t("rep_downloads")}>
        <h2>{t("rep_downloads")}</h2>
        <p className="muted small">{t("rep_redacted")}</p>
        <div className="toolbar">
          <button className="btn" onClick={() => download(reportPath("html"), "token-autopsy-report.html")}>HTML</button>
          <button className="btn" onClick={() => download(reportPath("json"), "token-autopsy-report.json")}>JSON</button>
          <button className="btn" onClick={() => download(reportPath("csv"), "token-autopsy-report.csv")}>CSV</button>
          <button className="btn" onClick={showCsv}>{t("rep_preview_csv")}</button>
        </div>
        {preview !== null && (
          <pre className="mono scroll small" aria-label={t("rep_preview_csv")}>
            {preview}
          </pre>
        )}
      </section>
      {err && (
        <p className="err" role="alert">
          {err}
        </p>
      )}
    </>
  );
}

function Summary({ w }: { w: Wrapped }) {
  const { t, locale } = useApp();
  const unk = t("unknown");
  const max = Math.max(1, ...w.daily.map((d) => d.total.known));
  const rows: [string, string][] = [
    [t("rep_period"), w.period.start ? `${w.period.start} – ${w.period.end} (UTC)` : t("period_all")],
    [t("kpi_total"), fmtTally(w.usage.total, unk, locale)],
    [t("col_requests"), fmtInt(w.usage.requests, locale)],
    [t("rep_sessions"), fmtInt(w.sessions, locale)],
    [t("rep_active_days"), fmtInt(w.active_days, locale)],
    [t("rep_cache_share"), w.cache_read_share === null ? "N/A" : `${(w.cache_read_share * 100).toFixed(1)}% (n=${w.cache_share_basis_requests})`],
    [t("rep_cost"), w.cost_usd_estimate === null ? "N/A" : `$${w.cost_usd_estimate} (${w.cost_coverage})`],
    [t("rep_previous"), w.previous_period_total ? fmtTally(w.previous_period_total, unk, locale) : "—"],
    [t("rep_findings"), `${w.findings} (${t("rep_high")}: ${w.high_confidence_findings})${w.findings_by_rule.length ? " · " + w.findings_by_rule.map(([r, n]) => `${r}×${n}`).join(", ") : ""}`],
    [t("rep_models"), w.top_models.map(([m, n]) => `${m} (${n})`).join(", ") || "—"],
  ];
  return (
    <>
      <table className="small">
        <tbody>
          {rows.map(([k, v]) => (
            <tr key={k}>
              <th>{k}</th>
              <td>{v}</td>
            </tr>
          ))}
        </tbody>
      </table>
      {w.daily.length > 0 && w.daily.length <= 62 && (
        <table className="small" aria-label={t("rep_daily")}>
          <thead>
            <tr>
              <th>{t("rep_day")}</th>
              <th className="n">{t("col_requests")}</th>
              <th>{t("kpi_total")}</th>
            </tr>
          </thead>
          <tbody>
            {w.daily.map((d) => (
              <tr key={d.day}>
                <td>{d.day}</td>
                <td className="n">{d.requests}</td>
                <td>
                  <span className="bar" style={{ width: `${Math.round((d.total.known / max) * 160)}px` }} /> {fmtTally(d.total, unk, locale)}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      <ul className="plain muted small">
        {w.notes.map((n) => (
          <li key={n}>{n}</li>
        ))}
      </ul>
    </>
  );
}
