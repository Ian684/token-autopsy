import { StrictMode, useEffect, useMemo, useState } from "react";
import { createRoot } from "react-dom/client";
import { STATIC_DEMO, client, takeToken } from "./api";
import { AppProvider, filtersOf, navigate, prefs, useApp, useAsync, useLoc } from "./app";
import { translator, type Lang } from "./i18n";
import { Overview } from "./pages/Overview";
import { Sessions, SessionDetail } from "./pages/Sessions";
import { Profiler } from "./pages/Profiler";
import { Waste } from "./pages/Waste";
import { Health } from "./pages/Health";
import { Progress } from "./pages/Progress";
import { Prompt } from "./pages/Prompt";
import { Arena } from "./pages/Arena";
import { Optimize } from "./pages/Optimize";
import { Live } from "./pages/Live";
import { Reports } from "./pages/Reports";
import { Graph } from "./pages/Graph";
import "./styles.css";

type Theme = "auto" | "light" | "dark";
const PAGES = [
  ["/", "nav_overview"],
  ["/live", "nav_live"],
  ["/sessions", "nav_sessions"],
  ["/profiler", "nav_profiler"],
  ["/graph", "nav_graph"],
  ["/waste", "nav_waste"],
  ["/progress", "nav_progress"],
  ["/prompt", "nav_prompt"],
  ["/arena", "nav_arena"],
  ["/optimize", "nav_optimize"],
  ["/reports", "nav_reports"],
  ["/health", "nav_health"],
] as const;

function Shell(props: { lang: Lang; setLang: (l: Lang) => void; theme: Theme; setTheme: (t: Theme) => void }) {
  const { t, data } = useApp();
  const loc = useLoc();
  const f = filtersOf(loc);
  const section = "/" + (loc.path.split("/")[1] ?? "");
  const setFilter = (k: string, v: string) => navigate(loc.path, { [k]: v || null, ...(k === "agent" ? {} : {}) });
  const page = (() => {
    if (loc.path.startsWith("/sessions/")) return <SessionDetail id={decodeURIComponent(loc.path.slice("/sessions/".length))} />;
    switch (section) {
      case "/sessions": return <Sessions />;
      case "/profiler": return <Profiler />;
      case "/waste": return <Waste />;
      case "/health": return <Health />;
      case "/progress": return <Progress />;
      case "/prompt": return <Prompt />;
      case "/arena": return <Arena />;
      case "/optimize": return <Optimize />;
      case "/live": return <Live />;
      case "/reports": return <Reports />;
      case "/graph": return <Graph />;
      default: return <Overview />;
    }
  })();
  return (
    <div className="shell">
      <nav className="nav" aria-label="Main">
        <div className="brand">token-autopsy</div>
        <div className="tagline">{t("appTagline")}</div>
        {PAGES.map(([path, key]) => (
          <button key={path} aria-current={section === path ? "page" : undefined} onClick={() => navigate(path)}>
            {t(key)}
          </button>
        ))}
        <div className="spacer" />
        <div className="prefs">
          <label>
            {t("language")}{" "}
            <select value={props.lang} onChange={(e) => props.setLang(e.target.value as Lang)}>
              <option value="en">English</option>
              <option value="zh-TW">繁體中文</option>
            </select>
          </label>
          <label>
            {t("theme")}{" "}
            <select value={props.theme} onChange={(e) => props.setTheme(e.target.value as Theme)}>
              <option value="auto">auto</option>
              <option value="light">light</option>
              <option value="dark">dark</option>
            </select>
          </label>
        </div>
      </nav>
      <div className="main">
        <header className="topbar">
          {data === "DEMO" ? (
            <span className="badge demo" role="status">
              ⚠ {t("demoBanner")}
              {STATIC_DEMO ? ` · ${t("staticDemo")}` : null}
            </span>
          ) : data === "local" ? (
            <span className="badge local" role="status">● {t("localData")}</span>
          ) : null}
          <label>
            {t("filter_agent")}
            <select value={f.agent ?? ""} onChange={(e) => setFilter("agent", e.target.value)}>
              <option value="">{t("filter_all")}</option>
              <option value="codex">Codex</option>
              <option value="claude">Claude Code</option>
              <option value="air">AIR import</option>
            </select>
          </label>
          <ProjectFilter value={f.project} onChange={(v) => setFilter("project", v)} />
          <ModelFilter value={f.model} onChange={(v) => setFilter("model", v)} />
          <label>
            {t("filter_since")}
            <input type="date" value={f.since ?? ""} onChange={(e) => setFilter("since", e.target.value)} />
          </label>
          <label>
            {t("filter_until")}
            <input type="date" value={f.until ?? ""} onChange={(e) => setFilter("until", e.target.value)} />
          </label>
          {(f.agent || f.since || f.until || f.project || f.model) && (
            <button className="btn" onClick={() => navigate(loc.path, { agent: null, since: null, until: null, project: null, model: null })}>
              {t("filter_clear")}
            </button>
          )}
        </header>
        {/* Remount pages when the project changes so every query refetches. */}
        <main className="content" id="main" key={`${f.project ?? ""}|${f.model ?? ""}`}>{page}</main>
      </div>
    </div>
  );
}

/** Projects are salted working-directory fingerprints; shown by a short ID. */
function ProjectFilter({ value, onChange }: { value?: string; onChange: (v: string) => void }) {
  const { api, t } = useApp();
  const p = useAsync(() => api.projects(), []);
  const items = (p.data?.items ?? []).filter((x) => x.project_id);
  if (items.length === 0 && !value) return null;
  return (
    <label title={p.data?.note}>
      {t("filter_project")}
      <select value={value ?? ""} onChange={(e) => onChange(e.target.value)}>
        <option value="">{t("filter_all")}</option>
        {items.map((x) => (
          <option key={x.project_id} value={x.project_id ?? ""}>
            {`project ${(x.project_id ?? "").slice(0, 8)} · ${x.sessions}`}
          </option>
        ))}
      </select>
    </label>
  );
}

function ModelFilter({ value, onChange }: { value?: string; onChange: (v: string) => void }) {
  const { api, t } = useApp();
  const m = useAsync(() => api.models(), []);
  const items = m.data?.items ?? [];
  if (items.length < 2 && !value) return null;
  return (
    <label>
      {t("filter_model")}
      <select value={value ?? ""} onChange={(e) => onChange(e.target.value)}>
        <option value="">{t("filter_all")}</option>
        {items.map((x) => (
          <option key={x.model} value={x.model}>{`${x.model} · ${x.requests}`}</option>
        ))}
      </select>
    </label>
  );
}

function Root() {
  const token = useMemo(() => (STATIC_DEMO ? "static-demo" : takeToken()), []);
  const [lang0, saveLang] = prefs<Lang>("token-autopsy.lang", navigator.language.startsWith("zh") ? "zh-TW" : "en", ["en", "zh-TW"]);
  const [theme0, saveTheme] = prefs<Theme>("token-autopsy.theme", "auto", ["auto", "light", "dark"]);
  const [lang, setLang] = useState<Lang>(lang0);
  const [theme, setTheme] = useState<Theme>(theme0);
  useEffect(() => {
    document.documentElement.lang = lang;
    saveLang(lang);
  }, [lang, saveLang]);
  useEffect(() => {
    if (theme === "auto") document.documentElement.removeAttribute("data-theme");
    else document.documentElement.setAttribute("data-theme", theme);
    saveTheme(theme);
  }, [theme, saveTheme]);
  const api = useMemo(() => (token ? client(token) : null), [token]);
  if (!api) {
    return (
      <main className="content">
        <h1>token-autopsy</h1>
        <p>{translator(lang)("needToken")}</p>
      </main>
    );
  }
  return (
    <AppProvider api={api} lang={lang}>
      <Shell lang={lang} setLang={setLang} theme={theme} setTheme={setTheme} />
    </AppProvider>
  );
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <Root />
  </StrictMode>,
);
