# Related work

Status per entry: **tried** (installed and run on real data), **read** (documentation only), or **not yet checked**. No claim of superiority is made unless backed by a run.

| Tool | Version checked | Status | What it does (as observed) | Overlap with token-autopsy | Notes |
|---|---|---|---|---|---|
| ccusage | 20.1.2 (npm, MIT, 2026-11-25) | **tried** | Token and cost reports per day/week/month/session for many coding CLIs (Claude Code, Codex, Gemini, …). Compiled native binary in an npm wrapper. Reads Codex `sessions` and `archived_sessions`, including compressed logs. | Token accounting (E1). It matched token-autopsy exactly on all comparable fields after fixes (benchmarks/results/E1-ccusage-2026-11-27.md). | **Telemetry is on by default** (daily ping, opt out with `DO_NOT_TRACK=1` or `--offline`). Does not report Claude thinking tokens. Online price fetch unless `--offline`. Observed features do not include: attribution tree, waste findings with evidence, progress/acceptance, experiments. |
| agentprof (PyPI) | – | searched 2026-11-28 | No package with this exact name found. Similar: `agentprofiler`, `agent-profiler` (behaviour patterns from traces), `ai-agent-profiler`, `context-profiler`. | Unknown until tried | Not installed or run |
| agent-usage-analyzer | – | searched 2026-11-28 | Closest: npm `ai-agent-usage-analyzer` (usage across Claude Code, Cursor, OpenCode, Codex, Gemini; date/provider filters, CSV). Also `agent-usage` (Go), `agent-usage-atlas` (PyPI dashboard). | Token accounting / dashboards | Not installed or run |
| AgentPProf | arXiv 2609.20301 (Sep 2026) | abstract read via search, full text not read | "Semantic Profiler for Long Horizon AI Agents": a semantic operation stack replaces the call stack for hierarchical attribution; pprof-compatible flame graphs; reports B³ F1 0.764 on CodeTraceBench. Code: eunomia-bpf/agentsight. A Rust crate `agentpprof` (docs.rs) also exists; link to the paper not verified. | Closest research neighbour: flame-graph attribution of agent work | Our differences to verify: token conservation with unknown counted, evidence-backed waste rules, acceptance-based progress, A/B arena. Not yet tried |

## Feature matrix (only rows backed by a run)
| Capability | ccusage 20.1.2 | token-autopsy (2026-11-27) |
|---|---|---|
| Claude Code token totals per day | yes | yes (equal) |
| Codex token totals per day, incl. `.jsonl.zst` and archived | yes | yes (equal) |
| Reasoning as a subset of output (Codex) | yes | yes (equal) |
| Claude thinking tokens | not reported | reported as a subset |
| Unknown ≠ 0 (missing fields counted separately) | not observed | yes |
| Cost estimate | yes | yes, from verified list prices; unknown models are N/A (equal to ccusage to the micro-dollar on Claude, E1) |
| Session → turn → subagent → request attribution with conservation check | not observed | yes |
| Network use by default | telemetry ping + price fetch | none |
