import { useEffect, useRef, useState } from "react";
import type { LiveAlert, LiveSession, Tick, WatchState } from "../api";
import { navigate, useApp } from "../app";
import { fmtInt } from "../format";

/** A session counts as idle when its newest event is older than this. */
const IDLE_MS = 5 * 60 * 1000;
const KEEP_TICKS = 50;

type Conn = "connecting" | "live" | "reconnecting";

/** Live Monitor: turns the watcher on or off (only folders already allowed
 * with `scan`), and shows what each poll imported, from the SSE stream. */
export function Live() {
  const { api, t, locale } = useApp();
  const [state, setState] = useState<WatchState | null>(null);
  const [ticks, setTicks] = useState<Tick[]>([]);
  const [sessions, setSessions] = useState<Record<string, LiveSession>>({});
  const [alerts, setAlerts] = useState<Record<string, LiveAlert>>({});
  const [conn, setConn] = useState<Conn>("connecting");
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [now, setNow] = useState(() => Date.now());
  const lastId = useRef<number | null>(null);

  const addTick = (tk: Tick) => {
    setTicks((xs) => [tk, ...xs].slice(0, KEEP_TICKS));
    setSessions((m) => {
      const out = { ...m };
      for (const s of tk.sessions) out[s.session_id] = s;
      return out;
    });
    setAlerts((m) => {
      const out = { ...m };
      for (const a of tk.alerts) out[a.session_id] = a;
      return out;
    });
  };

  // First state, then the stream; reconnects with Last-Event-ID.
  useEffect(() => {
    const ctl = new AbortController();
    let stop = false;
    (async () => {
      try {
        const s = await api.watch();
        if (stop) return;
        setState(s);
        lastId.current = s.last_event_id;
        for (const tk of s.recent) addTick(tk);
      } catch (e) {
        setErr(e instanceof Error ? e.message : String(e));
      }
      let delay = 1000;
      while (!stop) {
        try {
          lastId.current = await api.stream(
            lastId.current,
            (ev) => {
              setConn("live");
              delay = 1000;
              if (ev.event === "tick") addTick(ev.data as Tick);
              else if (ev.event === "state" || ev.event === "hello") setState((p) => (p ? { ...p, ...(ev.data as Partial<WatchState>) } : p));
              else if (ev.event === "error") setErr(String((ev.data as { error?: string })?.error ?? "error"));
              else if (ev.event === "reset") lastId.current = null;
            },
            ctl.signal,
          );
        } catch {
          /* dropped: retry below */
        }
        if (stop) break;
        setConn("reconnecting");
        await new Promise((r) => setTimeout(r, delay));
        delay = Math.min(delay * 2, 15000);
      }
    })();
    const timer = setInterval(() => setNow(Date.now()), 10000);
    return () => {
      stop = true;
      ctl.abort();
      clearInterval(timer);
    };
  }, [api]);

  const toggle = async () => {
    if (!state) return;
    setBusy(true);
    setErr(null);
    try {
      const s = await api.setWatch(!state.watching);
      setState((p) => ({ ...(p ?? s), ...s, recent: p?.recent ?? s.recent }));
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const list = Object.values(sessions).sort((a, b) => (b.last_timestamp_utc ?? "").localeCompare(a.last_timestamp_utc ?? ""));
  const idle = (s: LiveSession) => !s.last_timestamp_utc || now - Date.parse(s.last_timestamp_utc) > IDLE_MS;
  const totals = ticks.reduce(
    (a, x) => ({ events: a.events + x.new_events, requests: a.requests + x.new_requests, resets: a.resets + x.truncated_or_rewritten, failures: a.failures + x.failures }),
    { events: 0, requests: 0, resets: 0, failures: 0 },
  );

  return (
    <>
      <h1>{t("nav_live")}</h1>
      <p className="muted small">{t("live_intro")}</p>
      <section className="card" aria-label={t("live_status")}>
        <div className="toolbar">
          <span className={`pill ${state?.watching ? "lv-ok" : "lv-low"}`} role="status">
            {state?.watching ? t("live_on") : t("live_off")}
          </span>
          <button className="btn" disabled={busy || !state || !state.available} onClick={toggle}>
            {state?.watching ? t("live_pause") : t("live_start")}
          </button>
          <span className="small muted">
            {t("live_stream")}: {t(`live_conn_${conn}`)}
          </span>
          {state && (
            <span className="small muted">
              {t("live_every")} {state.interval_ms / 1000}s · {t("live_polls")}: {fmtInt(state.polls, locale)}
              {state.last_poll_at ? ` · ${t("live_last_poll")} ${new Date(state.last_poll_at).toLocaleTimeString(locale)}` : ""}
            </span>
          )}
        </div>
        {state && !state.available && <p className="small">{t("live_demo")}</p>}
        {err && (
          <p className="err" role="alert">
            {err}
          </p>
        )}
      </section>

      <section className="kpis" aria-label={t("live_totals")}>
        <div className="card kpi"><span className="muted small">{t("live_new_events")}</span><span className="v">{fmtInt(totals.events, locale)}</span></div>
        <div className="card kpi"><span className="muted small">{t("live_new_requests")}</span><span className="v">{fmtInt(totals.requests, locale)}</span></div>
        <div className="card kpi"><span className="muted small">{t("live_resets")}</span><span className="v">{fmtInt(totals.resets, locale)}</span></div>
        <div className="card kpi"><span className="muted small">{t("live_failures")}</span><span className="v">{fmtInt(totals.failures, locale)}</span></div>
      </section>

      <section className="card" aria-label={t("live_sessions")}>
        <h2>{t("live_sessions")}</h2>
        {list.length === 0 ? (
          <p className="muted small">{t("live_no_sessions")}</p>
        ) : (
          <div className="scroll">
            <table>
              <thead>
                <tr>
                  <th>{t("col_session")}</th>
                  <th>{t("col_agent")}</th>
                  <th>{t("live_last_event")}</th>
                  <th className="n">{t("live_events")}</th>
                  <th className="n">{t("col_requests")}</th>
                  <th className="n">{t("col_total")}</th>
                  <th>{t("live_hints")}</th>
                </tr>
              </thead>
              <tbody>
                {list.map((s) => {
                  const a = alerts[s.session_id];
                  return (
                    <tr key={s.session_id}>
                      <td className="mono small wrap-any">
                        <a href="#" onClick={(e) => { e.preventDefault(); navigate(`/sessions/${encodeURIComponent(s.session_id)}`); }}>{s.session_id}</a>
                      </td>
                      <td>{s.provider}</td>
                      <td className="small">
                        {s.last_timestamp_utc ? new Date(s.last_timestamp_utc).toLocaleTimeString(locale) : t("unknown")}{" "}
                        <span className={`pill ${idle(s) ? "lv-low" : "lv-high"}`}>{idle(s) ? t("live_idle") : t("live_active")}</span>
                      </td>
                      <td className="n">{fmtInt(s.events, locale)}</td>
                      <td className="n">{fmtInt(s.requests, locale)}</td>
                      <td className="n">
                        {fmtInt(s.known_tokens, locale)}
                        {s.unknown_requests > 0 ? ` + ${s.unknown_requests} ${t("unknown")}` : ""}
                      </td>
                      <td className="small">
                        {a ? (
                          <a href="#" onClick={(e) => { e.preventDefault(); navigate("/waste", { session: s.session_id }); }}>
                            {a.findings} ({a.rules.join(", ")})
                          </a>
                        ) : (
                          "—"
                        )}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        )}
        <p className="muted small">{t("live_hint_note")}</p>
      </section>

      <section className="card" aria-label={t("live_log")}>
        <h2>{t("live_log")}</h2>
        {ticks.length === 0 ? (
          <p className="muted small">{t("live_no_ticks")}</p>
        ) : (
          <div className="scroll">
            <table>
              <thead>
                <tr>
                  <th>{t("live_time")}</th>
                  <th className="n">{t("live_changed")}</th>
                  <th className="n">{t("live_new_events")}</th>
                  <th className="n">{t("live_new_requests")}</th>
                  <th>{t("live_notes")}</th>
                </tr>
              </thead>
              <tbody>
                {ticks.map((x, i) => (
                  <tr key={`${x.at}-${i}`}>
                    <td className="small">{new Date(x.at).toLocaleTimeString(locale)}</td>
                    <td className="n">{x.changed_files}</td>
                    <td className="n">{fmtInt(x.new_events, locale)}</td>
                    <td className="n">{fmtInt(x.new_requests, locale)}{x.updated_requests ? ` (+${x.updated_requests} ${t("live_updated")})` : ""}</td>
                    <td className="small">
                      {[
                        x.truncated_or_rewritten ? `${x.truncated_or_rewritten} ${t("live_truncated")}` : "",
                        x.corrupt_lines ? `${x.corrupt_lines} ${t("live_corrupt")}` : "",
                        x.failures ? `${x.failures} ${t("live_failed")}` : "",
                        x.vanished ? `${x.vanished} ${t("live_vanished")}` : "",
                      ]
                        .filter(Boolean)
                        .join(" · ") || "—"}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </section>
    </>
  );
}
