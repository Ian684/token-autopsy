// Typed client for the local /api/v1. The access token comes from the URL
// fragment (#token=…), which browsers never send to the server; it is kept in
// sessionStorage for this tab only and removed from the address bar.

export type Tally = { known: number; unknown_count: number };
export type UsageTotals = {
  requests: number;
  input_uncached: Tally;
  input_cache_read: Tally;
  input_cache_write: Tally;
  output_total: Tally;
  reasoning_subset: Tally;
  input_total: Tally;
  total: Tally;
};
export type ModelCost = { requests: number; usd: string };
export type CostSummary = {
  basis: string;
  usd: string;
  coverage: "none" | "partial" | "complete";
  priced_requests: number;
  unpriced_requests: number;
  unpriced_reasons: Record<string, number>;
  by_model: Record<string, ModelCost>;
  geo_not_reported: number;
  sources: string[];
};
export type DayUsage = { day: string; usage: UsageTotals };
export type UsageResponse = { data: DataLabel; usage: UsageTotals; cost: CostSummary; daily: DayUsage[] };
export type DataLabel = "DEMO" | "local";

export type SessionSummary = {
  provider: string;
  session_id: string;
  parent_session_id: string | null;
  first_timestamp_utc: string | null;
  last_timestamp_utc: string | null;
  models: string[];
  events: number;
  usage: UsageTotals;
};
export type Page<T> = { data: DataLabel; total: number; items: T[]; next_cursor: string | null };

export type Timeline = {
  events: number;
  untimed_events: number;
  span_ms: number | null;
  tool_calls: number;
  paired_tools: number;
  unpaired_calls: number;
  orphan_results: number;
  tool_wall_ms: number;
  tool_work_ms: number;
  max_concurrency: number;
  tool_errors: number;
  idle_gaps: { start_ms: number; end_ms: number }[];
};
export type SessionDetail = { data: DataLabel; session: SessionSummary; timeline: Timeline | null };
export type EventItem = {
  event_id: string;
  type: string;
  time: string | null;
  tool_call_id: string | null;
  tool_name: string | null;
  tool_class: string | null;
  is_error: boolean | null;
  error_class: string | null;
  exit_code: number | null;
  model: string | null;
};

export type Frame = {
  kind: "root" | "task" | "session" | "turn" | "unattributed" | "agent" | "request";
  name: string;
  self_value: number;
  value: number;
  unknown_requests: number;
  requests: number;
  first_timestamp_utc?: string;
  children?: Frame[];
};
export type Reconciliation = {
  tree_known: number;
  direct_known: number;
  tree_unknown_requests: number;
  direct_unknown_requests: number;
  requests: number;
  unattributed_known: number;
  conserved: boolean;
};
export type FlameResponse = { data: DataLabel; metric: string; metric_label: string; unit?: "tokens" | "micro_usd" | "ms"; reconciliation: Reconciliation; tree: Frame };

export type Level = "low" | "medium" | "high";
export type Finding = {
  finding_id: string;
  rule_id: string;
  rule_name: string;
  session_id: string;
  event_ids: string[];
  evidence: string[];
  counterevidence: string[];
  time_window: [string | null, string | null];
  severity: Level;
  confidence_level: Level;
  confidence_basis: string;
  impact: { estimated_context_tokens: number | null; estimated: boolean; unknown: boolean; basis: string };
  recommendation_id: string;
  limitations: string[];
  feedback: "accept" | "reject" | "ignore" | null;
};
export type FindingsResponse = {
  data: DataLabel;
  rule_version: string;
  summary: { findings: number; by_rule: Record<string, number>; by_confidence: Record<string, number>; estimated_context_tokens_union: number };
  items: Finding[];
};
export type ExplainRow = { event_id: string; time: string | null; type: string; role: "first" | "counted" | "context"; shown: string };
export type ExplainResponse = { data: DataLabel; notice: string; source_file: string | null; events: ExplainRow[]; omitted_middle_events: number };
export type GraphNode = {
  id: string;
  kind: string;
  time: string | null;
  evidence: string[];
  name?: string;
  class?: string;
  failed?: boolean | null;
  request_id?: string;
  file?: string;
  version?: number;
  error_class?: string;
};
export type GraphEdge = { from: string; to: string; kind: string; provenance: string; evidence: string[] };
export type GraphResponse = {
  data: DataLabel;
  nodes: GraphNode[];
  edges: GraphEdge[];
  summary: {
    nodes: Record<string, number>;
    edges: Record<string, number>;
    observations: number;
    distinct_states: number;
    cycles: { states: number; visits: number; first_time: string | null; last_time: string | null; involves_failure: boolean; evidence?: string[] }[];
    limitations: string[];
  };
};
export type Capabilities = {
  data: DataLabel;
  version: string;
  air_schema: string;
  adapters: Record<string, string>;
  rule_version: string;
  capabilities: Record<string, Record<string, string>>;
  db_schema_version: number;
  sources: number;
  authorized_roots: { provider: string; path: string }[];
  import_diagnostics: {
    records: number;
    empty_lines: number;
    corrupt_lines: number;
    oversized_lines: number;
    duplicate_records: number;
    unknown_types: Record<string, number>;
  };
  network: string;
};

export type ProgressPoint = {
  at: string | null;
  check_id: string;
  passed: boolean | null;
  provenance: "observed" | "runner" | "manual";
  lower: number;
  upper: number;
  regression: boolean;
  evidence: string;
};
export type ProgressSeries = {
  spec_id: string;
  total_weight: number;
  points: ProgressPoint[];
  final_lower: number;
  final_upper: number;
  accepted_at: string | null;
  regressions: number;
  flaky_suspects: string[];
};
export type Stall = {
  from: string | null;
  to: string | null;
  lower: number;
  upper: number;
  observations: number;
  tokens: number;
  requests: number;
  confidence_level: "low" | "medium";
  counterevidence: string[];
};
export type ProgressResponse = {
  data: DataLabel;
  spec_id: string;
  definition: string;
  note: string;
  spec: { task_id: string; checks: { check_id: string; description: string; weight: number; required: boolean; observe: { command: string } | null }[] };
  observed: null | {
    session: string;
    series: ProgressSeries;
    tokens: { tokens_to_acceptance: number | null; requests_to_acceptance: number | null; tokens_total: number; unknown_requests_total: number };
    time: {
      time_to_first_pass_ms: number | null;
      time_to_acceptance_ms: number | null;
      recoveries: { check_id: string; regressed_at: string | null; recovered_at: string | null; recovery_ms: number | null }[];
      unrecovered_regressions: number;
      median_recovery_ms: number | null;
    };
    stalls: Stall[];
    checks_without_observe: string[];
  };
  runner: ProgressSeries;
  manual: ProgressSeries;
};
export type PromptIssue = {
  kind: string;
  lines: number[];
  excerpt: string[];
  similarity: number | null;
  confidence_level: "low" | "medium" | "high";
  counterevidence: string[];
  recommendation: string;
};
export type PromptAuditResponse = {
  data: DataLabel;
  audit: {
    bytes: number;
    lines: number;
    words: number;
    estimated_tokens: number;
    sections: { heading: string; line: number; lines: number; estimated_tokens: number }[];
    issues: PromptIssue[];
    removable_lines: number[];
    removable_estimated_tokens: number;
    limitations: string[];
  };
  compacted_preview: string;
};

export type Dist = { n: number; median: number | null; q1: number | null; q3: number | null; min: number | null; max: number | null };
export type RunStatus = "succeeded" | "failed" | "unverified" | "censored" | "cancelled" | "error";
export type RunResult = {
  seq: number;
  arm_id: string;
  repeat: number;
  status: RunStatus;
  tokens_known: number;
  requests: number;
  unknown_requests: number;
  tokens_to_acceptance: number | null;
  wall_ms: number | null;
  regressions: number;
  final_lower: number | null;
  final_upper: number | null;
  cost_usd: string | null;
  cost_coverage: string;
  censored_by: string | null;
  note: string;
};
export type ArmStats = {
  arm_id: string;
  runs: number;
  status_counts: Record<string, number>;
  successes: number;
  success_rate: number | null;
  success_ci95: [number, number] | null;
  tokens_total: Dist;
  tokens_to_acceptance: Dist;
  wall_ms: Dist;
  regressions: number;
  unknown_requests: number;
  cost_usd: Dist;
};
export type Verdict =
  | "not_comparable"
  | "quality_not_maintained"
  | "observed_trend"
  | "no_difference_detected"
  | "candidate_uses_more"
  | "verified_improvement";
export type Comparison = {
  baseline: ArmStats;
  candidate: ArmStats;
  runner: string;
  median_tokens_delta: number | null;
  delta_ci95: [number, number] | null;
  bootstrap_resamples: number;
  savings_ratio: number | null;
  quality_maintained: boolean;
  exploratory: boolean;
  verdict: Verdict;
  reasons: string[];
};
export type Batch = { batch_id: string; manifest_id: string; experiment_id: string; runner: string; started_at: string; finished_at: string | null; status: string; note: string | null; runs: number };
export type ExperimentDetail = {
  data: DataLabel;
  batch_id: string;
  runner: string;
  manifest: {
    spec_id: string;
    manifest: {
      experiment_id: string;
      hypothesis: string | null;
      task: { task_id: string; baseline: string };
      agent: { name: string; model: string | null; version: string | null };
      arms: { arm_id: string; role: "baseline" | "candidate"; strategy: string }[];
      repeats: number;
      seed: number;
      order: string;
      quality_gate: { non_inferiority_margin: number; pre_registered: boolean; min_runs_per_arm: number };
    };
  };
  runs: RunResult[];
  comparisons: (Comparison | { error: string })[];
};

export type RegisteredManifest = {
  manifest_id: string;
  registered_at_unix: number;
  spec_id: string;
  manifest: ExperimentDetail["manifest"]["manifest"] & { limits: { max_tokens_per_run: number | null; max_wall_s_per_run: number | null; max_total_tokens: number | null } };
  runs_planned: number;
  schedule_preview: string[];
  replay_available: boolean;
};
export type ImportResult = { batch_id: string; runs: number; registered_before_runs: boolean; order_note: string | null };

export type StrategyPatch = {
  patch_id: string;
  strategy: string;
  title: string;
  target_sha256: string;
  diff: string;
  rationale: string;
  rule_ids: string[];
  finding_ids: string[];
  must_not_change: string[];
  rollback: string;
  hypothesis: string;
  estimated_affected_tokens: number;
  instruction_token_delta: number;
};
export type Combo = { patch_ids: string[]; estimated_affected_tokens: number; instruction_token_delta: number; pareto: boolean };
export type Verification = { status: "not tested" | "tested" | "error"; batch_id?: string; runner?: string; verdict?: Verdict; message?: string };
export type OptimizePlan = { data: DataLabel; candidates: StrategyPatch[]; combinations: Combo[]; verification: Record<string, Verification>; note: string };
export type ArmPoint = { batch_id: string; arm_id: string; runner: string; runs: number; success_rate: number | null; median_tokens: number | null; median_wall_ms: number | null; median_cost_usd: number | null; pareto: boolean };
export type LiveSession = {
  session_id: string;
  provider: string;
  last_timestamp_utc: string | null;
  events: number;
  requests: number;
  known_tokens: number;
  unknown_requests: number;
};
export type LiveAlert = { session_id: string; findings: number; high_confidence: number; rules: string[] };
export type Tick = {
  at: string;
  files: number;
  changed_files: number;
  new_events: number;
  new_requests: number;
  updated_requests: number;
  duplicates: number;
  corrupt_lines: number;
  truncated_or_rewritten: number;
  failures: number;
  vanished: number;
  sessions: LiveSession[];
  alerts: LiveAlert[];
  sessions_not_diagnosed: number;
};
export type WatchState = {
  data: DataLabel;
  watching: boolean;
  available: boolean;
  interval_ms: number;
  last_poll_at: string | null;
  polls: number;
  last_event_id: number;
  recent: Tick[];
};
export type CategoryTotals = { requests: number; tokens: Tally; labelled_requests: number };
export type AttributionResponse = { data: DataLabel; categories: Record<string, CategoryTotals>; total: CategoryTotals; basis: string[] };
export type Settings = {
  data: DataLabel;
  retention_days: number | null;
  authorized_roots: { provider: string; path: string }[];
  sessions: number;
  events: number;
  requests: number;
  imported_files: number;
  missing_files: number;
  db_schema_version: number;
  network: string;
  telemetry: string;
};
export type PurgeScope = { agent?: string; session_id?: string; before?: string; all?: boolean; everything?: boolean };
export type PurgeCounts = {
  sessions: number;
  events: number;
  usage: number;
  cursors_forgotten: number;
  labels: number;
  acceptance_specs: number;
  experiment_batches: number;
  authorized_folders: number;
  untimed_kept: number;
};
export type PurgePlan = { scope: PurgeScope; counts: PurgeCounts; confirm_token: string; notes: string[] };
export type WrappedDay = { day: string; requests: number; total: Tally };
export type Wrapped = {
  schema: string;
  data: DataLabel;
  period: { kind: "week" | "month" | "all"; start: string | null; end: string | null };
  sessions: number;
  active_days: number;
  usage: UsageTotals;
  untimed_requests_excluded: number;
  cache_read_share: number | null;
  cache_share_basis_requests: number;
  daily: WrappedDay[];
  busiest_day: WrappedDay | null;
  top_models: [string, number][];
  findings: number;
  high_confidence_findings: number;
  findings_by_rule: [string, number][];
  cost_usd_estimate: string | null;
  cost_coverage: string;
  previous_period_total: Tally | null;
  notes: string[];
};
export type WrappedQuery = { agent?: string; period: string; date?: string };
export type StreamEvent = { id: number | null; event: string; data: unknown };

const KEY = "token-autopsy.token";

/** Reads #token=… once, keeps it for this tab, and clears it from the URL. */
export function takeToken(): string | null {
  const m = /(?:^#|&)token=([0-9a-f]{16,128})(?:&|$)/.exec(window.location.hash);
  if (m && m[1]) {
    try {
      sessionStorage.setItem(KEY, m[1]);
    } catch {
      /* storage may be unavailable; the token still works for this load */
    }
    history.replaceState(null, "", window.location.pathname + window.location.search);
    return m[1];
  }
  try {
    return sessionStorage.getItem(KEY);
  } catch {
    return null;
  }
}

export class ApiError extends Error {
  constructor(
    public status: number,
    public code: string,
    message: string,
  ) {
    super(message);
  }
}

/** Set by the static online demo build (GitHub Pages): no server, every GET
 * is read from a snapshot taken from `token-autopsy dashboard --demo`. */
export const STATIC_DEMO = import.meta.env.VITE_STATIC_DEMO === "1";

/** Snapshot file name for an API path: two 32-bit FNV-1a hashes of its UTF-8
 * bytes (scripts/static-demo/snapshot.py computes the same). */
export function staticKey(path: string): string {
  const bytes = new TextEncoder().encode(path);
  const fnv = (seed: number) => {
    let h = seed >>> 0;
    for (const b of bytes) {
      h ^= b;
      h = Math.imul(h, 0x01000193) >>> 0;
    }
    return h.toString(16).padStart(8, "0");
  };
  return fnv(0x811c9dc5) + fnv(0x2166136b);
}

const STATIC_MSG = "This online demo is a read-only snapshot. Install token-autopsy to try this.";

async function staticCall<T>(path: string, init?: RequestInit): Promise<T> {
  if (init?.method && init.method !== "GET") throw new ApiError(403, "static_demo", STATIC_MSG);
  const base = path.split("?")[0] ?? path;
  for (const p of path === base ? [path] : [path, base]) {
    const res = await fetch(`api/${staticKey(p)}.json`, { credentials: "omit" });
    if (res.ok) return (await res.json()) as T;
  }
  console.warn("static demo: no snapshot for", path);
  throw new ApiError(404, "static_demo", STATIC_MSG);
}

export function client(token: string) {
  async function call<T>(path: string, init?: RequestInit): Promise<T> {
    if (STATIC_DEMO) return staticCall<T>(path, init);
    const res = await fetch(`/api/v1${path}`, {
      ...init,
      headers: { Authorization: `Bearer ${token}`, ...(init?.body ? { "Content-Type": "application/json" } : {}) },
      credentials: "omit",
      cache: "no-store",
    });
    const body = await res.json().catch(() => null);
    if (!res.ok) {
      throw new ApiError(res.status, body?.error?.code ?? "http_error", body?.error?.message ?? res.statusText);
    }
    return body as T;
  }
  const qs = (p: Record<string, string | number | undefined | null>) => {
    const s = new URLSearchParams();
    for (const [k, v] of Object.entries(p)) if (v !== undefined && v !== null && v !== "") s.set(k, String(v));
    const out = s.toString();
    return out ? `?${out}` : "";
  };
  return {
    capabilities: () => call<Capabilities>("/capabilities"),
    usage: (f: Filters) => call<UsageResponse>(`/usage${qs(f)}`),
    sessions: (f: Filters & { q?: string; cursor?: string | null; limit?: number }) => call<Page<SessionSummary>>(`/sessions${qs(f)}`),
    session: (id: string) => call<SessionDetail>(`/sessions/${encodeURIComponent(id)}`),
    events: (id: string, cursor?: string | null) => call<Page<EventItem>>(`/sessions/${encodeURIComponent(id)}/events${qs({ cursor, limit: 500 })}`),
    graph: (id: string) => call<GraphResponse>(`/sessions/${encodeURIComponent(id)}/graph`),
    flamegraph: (f: Filters & { metric?: string; group?: string }) => call<FlameResponse>(`/flamegraph${qs(f)}`),
    findings: (f: Filters & { min_confidence?: string; rule?: string }) => call<FindingsResponse>(`/findings${qs(f)}`),
    explain: (id: string) => call<ExplainResponse>(`/findings/${encodeURIComponent(id)}/explain`),
    label: (id: string, label: string) =>
      call<{ label: string }>(`/findings/${encodeURIComponent(id)}/feedback`, { method: "POST", body: JSON.stringify({ label }) }),
    specs: () => call<{ data: DataLabel; items: { spec_id: string; task_id: string; version: string }[] }>("/progress/specs"),
    progress: (spec: string, session?: string | null) => call<ProgressResponse>(`/progress/${encodeURIComponent(spec)}${qs({ session })}`),
    promptAudit: (text: string) => call<PromptAuditResponse>("/prompt/audit", { method: "POST", body: JSON.stringify({ text }) }),
    experiments: () => call<{ data: DataLabel; items: Batch[] }>("/experiments"),
    experiment: (id: string) => call<ExperimentDetail>(`/experiments/${encodeURIComponent(id)}`),
    manifests: () => call<{ data: DataLabel; items: RegisteredManifest[] }>("/experiments/manifests"),
    replayManifest: (id: string) => call<{ batch_id: string; runs: number }>(`/experiments/manifests/${encodeURIComponent(id)}/replay`, { method: "POST", body: "{}" }),
    importRuns: (id: string, runs: { arm_id: string; session_id: string }[]) =>
      call<ImportResult>(`/experiments/manifests/${encodeURIComponent(id)}/import`, { method: "POST", body: JSON.stringify({ runs }) }),
    optimizePlan: (text: string, session?: string) => call<OptimizePlan>("/optimize/plan", { method: "POST", body: JSON.stringify({ text, session }) }),
    optimizePreview: (text: string, patch_ids: string[], session?: string) =>
      call<{ patch: StrategyPatch; text: string }>("/optimize/preview", { method: "POST", body: JSON.stringify({ text, patch_ids, session }) }),
    pareto: () => call<{ data: DataLabel; items: ArmPoint[] }>("/experiments/pareto"),
    models: () => call<{ data: DataLabel; items: { model: string; requests: number }[] }>("/models"),
    projects: () => call<{ data: DataLabel; items: ProjectSummary[]; note: string }>("/projects"),
    attribution: (f: Filters) => call<AttributionResponse>(`/attribution${qs(f)}`),
    settings: () => call<Settings>("/settings"),
    setSettings: (retention_days: number | null) => call<Settings>("/settings", { method: "PUT", body: JSON.stringify({ retention_days }) }),
    purge: (scope: PurgeScope, confirm_token?: string) =>
      call<{ plan?: PurgePlan; deleted?: PurgeCounts }>("/data/purge", { method: "POST", body: JSON.stringify({ ...scope, confirm_token }) }),
    rebuild: (confirm: boolean) =>
      call<{ rebuilt: boolean; imported_files: number; missing_files: number; files?: number }>("/data/rebuild", { method: "POST", body: JSON.stringify({ confirm }) }),
    wrapped: (q: WrappedQuery) => call<Wrapped>(`/wrapped${qs(q)}`),
    /** Binary or text download (card images, reports) with the token in a header. */
    blob: async (path: string): Promise<Blob> => {
      if (STATIC_DEMO) {
        const res = await fetch(`api/${staticKey(path)}.bin`, { credentials: "omit" });
        if (res.ok) return res.blob();
        console.warn("static demo: no snapshot for", path);
        throw new ApiError(404, "static_demo", STATIC_MSG);
      }
      const res = await fetch(`/api/v1${path}`, { headers: { Authorization: `Bearer ${token}` }, credentials: "omit", cache: "no-store" });
      if (!res.ok) {
        const body = await res.json().catch(() => null);
        throw new ApiError(res.status, body?.error?.code ?? "http_error", body?.error?.message ?? res.statusText);
      }
      return res.blob();
    },
    qs,
    watch: () => call<WatchState>("/watch"),
    setWatch: (watching: boolean) => call<WatchState>("/watch", { method: "POST", body: JSON.stringify({ watching }) }),
    /** Reads the SSE stream with fetch (so the token stays in a header, not
     * the URL) until it ends or `signal` aborts. Returns the last event id. */
    stream: async (lastId: number | null, onEvent: (e: StreamEvent) => void, signal: AbortSignal): Promise<number | null> => {
      if (STATIC_DEMO) throw new ApiError(403, "static_demo", STATIC_MSG);
      const res = await fetch("/api/v1/stream", {
        headers: { Authorization: `Bearer ${token}`, ...(lastId !== null ? { "Last-Event-ID": String(lastId) } : {}) },
        credentials: "omit",
        cache: "no-store",
        signal,
      });
      if (!res.ok || !res.body) throw new ApiError(res.status, "stream", res.statusText);
      const reader = res.body.pipeThrough(new TextDecoderStream()).getReader();
      let buf = "";
      let last = lastId;
      for (;;) {
        const { value, done } = await reader.read();
        if (done) return last;
        buf += value.replace(/\r\n/g, "\n");
        let cut: number;
        while ((cut = buf.indexOf("\n\n")) >= 0) {
          const block = buf.slice(0, cut);
          buf = buf.slice(cut + 2);
          let id: number | null = null;
          let event = "message";
          const data: string[] = [];
          for (const line of block.split("\n")) {
            if (line.startsWith(":")) continue;
            const i = line.indexOf(":");
            const k = i < 0 ? line : line.slice(0, i);
            const v = i < 0 ? "" : line.slice(i + 1).replace(/^ /, "");
            if (k === "id") id = Number(v);
            else if (k === "event") event = v;
            else if (k === "data") data.push(v);
          }
          if (data.length === 0) continue;
          if (id !== null && Number.isFinite(id)) last = id;
          let parsed: unknown;
          try {
            parsed = JSON.parse(data.join("\n"));
          } catch {
            parsed = data.join("\n");
          }
          onEvent({ id, event, data: parsed });
        }
      }
    },
    rescan: () => call<{ files: number; failures: number; report: { usage_inserted: number; events_inserted: number } }>("/scan", { method: "POST" }),
  };
}
export type Client = ReturnType<typeof client>;

export type Filters = { agent?: string; since?: string; until?: string; session?: string; project?: string; model?: string };
export type ProjectSummary = { project_id: string | null; sessions: number; first_timestamp_utc: string | null; last_timestamp_utc: string | null; usage: UsageTotals };
