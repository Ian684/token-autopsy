# Related work

Status per entry: **tried** (installed and run on real data), **read** (documentation only), or **not yet checked**. No claim of superiority is made unless backed by a run.

| Tool | Version checked | Status | What it does (as observed) | Overlap with agentdoctor | Notes |
|---|---|---|---|---|---|
| ccusage | 20.1.2 (npm, MIT, 2026-11-25) | **tried** | Token and cost reports per day/week/month/session for many coding CLIs (Claude Code, Codex, Gemini, …). Compiled native binary in an npm wrapper. Reads Codex `sessions` and `archived_sessions`, including compressed logs. | Token accounting (E1). It matched agentdoctor exactly on all comparable fields after fixes (benchmarks/results/E1-ccusage-2026-11-27.md). | **Telemetry is on by default** (daily ping, opt out with `DO_NOT_TRACK=1` or `--offline`). Does not report Claude thinking tokens. Online price fetch unless `--offline`. Observed features do not include: attribution tree, waste findings with evidence, progress/acceptance, experiments. |
| agentprof (PyPI) | – | not yet checked | – | – | – |
| agent-usage-analyzer | – | not yet checked | – | – | – |
| AgentPProf | – | not yet checked | – | – | Whether a paper exists and is available in full is not yet verified |

## Feature matrix (only rows backed by a run)
| Capability | ccusage 20.1.2 | agentdoctor (2026-11-27) |
|---|---|---|
| Claude Code token totals per day | yes | yes (equal) |
| Codex token totals per day, incl. `.jsonl.zst` and archived | yes | yes (equal) |
| Reasoning as a subset of output (Codex) | yes | yes (equal) |
| Claude thinking tokens | not reported | reported as a subset |
| Unknown ≠ 0 (missing fields counted separately) | not observed | yes |
| Cost estimate | yes | not yet |
| Session → turn → subagent → request attribution with conservation check | not observed | yes |
| Network use by default | telemetry ping + price fetch | none |
