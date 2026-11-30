import { createContext, useCallback, useContext, useEffect, useMemo, useState } from "react";
import { STATIC_DEMO, type Client, type DataLabel, type Filters } from "./api";
import { numberLocale, translator, type Lang, type T } from "./i18n";

// ---------- routing: path + query string (filters live in the URL) ----------

export type Loc = { path: string; params: URLSearchParams };

// The static online demo is served from a sub-path (GitHub Pages) with no
// fallback for unknown paths, so it keeps the route in the hash: #/health?x=1.
function current(): { path: string; search: string } {
  if (STATIC_DEMO) {
    const h = window.location.hash.slice(1);
    const i = h.indexOf("?");
    return { path: (i < 0 ? h : h.slice(0, i)) || "/", search: i < 0 ? "" : h.slice(i) };
  }
  return { path: window.location.pathname || "/", search: window.location.search };
}

function readLoc(): Loc {
  const c = current();
  return { path: c.path, params: new URLSearchParams(c.search) };
}

export function useLoc(): Loc {
  const [loc, setLoc] = useState<Loc>(readLoc);
  useEffect(() => {
    const on = () => setLoc(readLoc());
    window.addEventListener("popstate", on);
    window.addEventListener("hashchange", on);
    window.addEventListener("ad:navigate", on);
    return () => {
      window.removeEventListener("popstate", on);
      window.removeEventListener("hashchange", on);
      window.removeEventListener("ad:navigate", on);
    };
  }, []);
  return loc;
}

const FILTER_KEYS = ["agent", "since", "until"] as const;

/** Navigate, keeping the global filters unless overridden. */
export function navigate(path: string, params: Record<string, string | null | undefined> = {}, keepFilters = true) {
  const cur = new URLSearchParams(current().search);
  const next = new URLSearchParams();
  if (keepFilters) for (const k of FILTER_KEYS) { const v = cur.get(k); if (v) next.set(k, v); }
  for (const [k, v] of Object.entries(params)) { if (v) next.set(k, v); else next.delete(k); }
  const qs = next.toString();
  const target = path + (qs ? `?${qs}` : "");
  if (STATIC_DEMO) window.history.pushState(null, "", `#${target}`);
  else window.history.pushState(null, "", target);
  window.dispatchEvent(new Event("ad:navigate"));
}

export function filtersOf(loc: Loc): Filters {
  return {
    agent: loc.params.get("agent") ?? undefined,
    since: loc.params.get("since") ?? undefined,
    until: loc.params.get("until") ?? undefined,
    project: loc.params.get("project") ?? undefined,
    model: loc.params.get("model") ?? undefined,
  };
}

// ---------- app context ----------

type Ctx = { api: Client; t: T; lang: Lang; locale: string; data: DataLabel | null; setData: (d: DataLabel) => void };
const AppCtx = createContext<Ctx | null>(null);

export function AppProvider(props: { api: Client; lang: Lang; children: React.ReactNode }) {
  const [data, setData] = useState<DataLabel | null>(null);
  const value = useMemo(
    () => ({ api: props.api, t: translator(props.lang), lang: props.lang, locale: numberLocale(props.lang), data, setData }),
    [props.api, props.lang, data],
  );
  return <AppCtx.Provider value={value}>{props.children}</AppCtx.Provider>;
}

export function useApp(): Ctx {
  const c = useContext(AppCtx);
  if (!c) throw new Error("AppProvider missing");
  return c;
}

// ---------- async data ----------

export type Async<D> = { data: D | null; error: string | null; loading: boolean; reload: () => void };

export function useAsync<D extends { data?: DataLabel }>(fn: () => Promise<D>, deps: unknown[]): Async<D> {
  const { setData } = useApp();
  const [state, setState] = useState<{ data: D | null; error: string | null; loading: boolean }>({ data: null, error: null, loading: true });
  const [tick, setTick] = useState(0);
  const reload = useCallback(() => setTick((x) => x + 1), []);
  useEffect(() => {
    let live = true;
    setState((s) => ({ ...s, loading: true, error: null }));
    fn().then(
      (d) => {
        if (!live) return;
        if (d.data) setData(d.data);
        setState({ data: d, error: null, loading: false });
      },
      (e: unknown) => live && setState({ data: null, error: e instanceof Error ? e.message : String(e), loading: false }),
    );
    return () => {
      live = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [...deps, tick]);
  return { ...state, reload };
}

export function Status<D>(props: { a: Async<D>; children: (d: D) => React.ReactNode }) {
  const { t } = useApp();
  if (props.a.error) return <p className="err" role="alert">{t("error")}: {props.a.error}</p>;
  if (!props.a.data) return <p className="muted" aria-busy="true">{t("loading")}</p>;
  return <>{props.children(props.a.data)}</>;
}

// ---------- small shared pieces ----------

export function LevelPill({ level }: { level: "low" | "medium" | "high" }) {
  const { t } = useApp();
  return <span className={`pill lv-${level}`}>{t(level)}</span>;
}

export function prefs<V extends string>(key: string, fallback: V, allowed: readonly V[]): [V, (v: V) => void] {
  let initial = fallback;
  try {
    const s = localStorage.getItem(key) as V | null;
    if (s && allowed.includes(s)) initial = s;
  } catch {
    /* storage unavailable: use default */
  }
  const save = (v: V) => {
    try {
      localStorage.setItem(key, v);
    } catch {
      /* ignore */
    }
  };
  return [initial, save];
}
