# DECISIONS (ADR log)

Format: ID · date · status · decision · reasoning · contribution to the four goals (Innovation / Depth / Token efficiency / Stars: high/med/low).

## ADR-0001 · 2026-11-27 · Accepted
**Repo location:** `E:\Codex\token-autopsy` (the user's default is a named subfolder under E:\Codex). Git was initialized locally. Nothing is committed or pushed without authorization.
Goals: I low · D low · T med (one place to work) · S low.

## ADR-0002 · 2026-11-27 · Accepted (user approved install)
**Toolchain:** Rust stable via rustup, pinned in `rust-toolchain.toml`. Web: Node LTS + pnpm with a lockfile.
Why: §4 asks for Rust stable plus React/Vite, and §10 asks for a locked package manager. pnpm gives a strict lockfile and fast CI.
Goals: I low · D high · T med · S med (single binary).

## ADR-0003 · 2026-11-27 · Accepted
**SQLite crate:** `rusqlite` (bundled feature), not `sqlx`.
Why: the store is synchronous and embedded. The bundled build avoids a system libsqlite on all three OSes and has no compile-time DB requirement. The rare async callers (axum) can use `spawn_blocking`.
Goals: I low · D med · T med (simpler build) · S med (works out of the box on every OS).

## ADR-0004 · 2026-11-27 · Accepted
**Fixtures before real logs:** every adapter is first built against synthetic fixtures. The field semantics of those fixtures are marked `ASSUMED` until they are checked against an authorized real sample (B-002). Fixtures never contain real prompts, paths or secrets.
Goals: I med · D high (correctness) · T high (no burned quota) · S med (safe public demo).

## ADR-0005 · 2026-11-27 · Accepted
**Unknown ≠ 0:** in Rust, usage fields are `Option<u64>`. Totals report a known subtotal plus an `unknown_count`. They never default to 0 (§5.3).
Goals: I high · D high · T low · S med (trust).

## ADR-0006 · 2026-11-27 · Accepted
**Usage sources and request keys.**
- Codex: `event_msg/token_count.last_token_usage` is the per-request delta. The request key is `session_id` + a SHA-256 fingerprint of `total_token_usage`. A repeated unchanged cumulative total is a duplicate emission. `token_usage_record` (newer versions, has `response_id`) is not used yet; it is the candidate for exact request IDs in a later version.
- Claude Code: the key is `message.id` + `requestId`. A duplicate key with a larger `output_tokens` replaces the stored row and is flagged `dedup_updated`. The key is global (not per session), so resumed or copied history is counted once.
- Event IDs are a digest of the line content plus the block index, so copied files map to the same events.
Why: verified against real-sample relations (docs/adapters/observed-formats-2026-11.md). Content-derived keys make re-import, copies and rotation idempotent without trusting paths.
Goals: I med · D high · T high · S high (numbers people can trust).

## ADR-0007 · 2026-11-27 · Accepted
**Unterminated final line:** consumed only when it parses as a complete JSON value at EOF (an object cannot be a strict prefix of another valid object). Otherwise it waits for the next import.
Goals: I low · D high · T med · S med.

## ADR-0028 · 2026-11-29 · Accepted
**R09 oversized tool output, beyond AGENTS.md's R01–R08.** The recall pass found large tool outputs that no rule covered, apart from R05 at low confidence. R09 fires when the agent's own harness cut an output short and a large part still entered the context:
- the harness marker is present: Codex "truncated output (original token count: N)", or Claude Code "Output too large (N KB)";
- at least about 4,000 tokens were shown;
- the original was at least twice the shown part.

A first version that fired on any truncation was wrong on almost every sampled case. In those cases the agent had cut the output to a small limit it chose itself, which is good practice. A plain whole-file read lowers the finding to low confidence, because the agent chose to read the file in full.

R09 maps to the existing `limit_tool_output` recommendation. Its first labelled sample (20 findings, AI-assisted) gave precision 0.65 overall and 0.71 at medium confidence. The sample was drawn after the size thresholds were fixed and before the read-only downgrade.
Goals: I med · D med · T high (a 10k-token dump per occurrence) · S med.

## ADR-0027 · 2026-11-29 · Accepted (user decision)
**Releases publish directly from a version tag.** The maintainer authorized Claude to publish releases. Pushing `vX.Y.Z`, which must equal the workspace version, builds and smoke-tests Linux x86_64, macOS arm64 and Windows x86_64. Only when all three pass does the workflow publish the release, with checksums and the CHANGELOG notes. There are no drafts, no code signing, and no crates.io or npm publishing.

## ADR-0026 · 2026-11-28 · Accepted (user decision)
**Renamed from the working name `agentdoctor` to `token-autopsy`.** Repository: github.com/Ian684/token-autopsy. Look-alike names (`agent-doctor`, `agents-doctor`) already exist for agent tools (docs/release/NAMING.md).

The rename covers the binary and crates (`token-autopsy`, `token-autopsy-*`), file-format schema IDs (`token-autopsy-runs/1`, …), the data folder, `TOKEN_AUTOPSY_DB`, the UI and the docs. AGENTS.md is left unchanged because it is the approved spec and already calls the old name a working name.

Nothing had been released, so no compatibility shims are kept. A local database at the old default path is not migrated: pass `--db` to keep using it.

## ADR-0025 · 2026-11-28 · Accepted
**Projects are salted working-directory fingerprints; the API is described by OpenAPI.**
1. Adapters set AIR `project_id` to the session's salted working-directory fingerprint (the same salt as the other fingerprints), so the path is never stored. Migration 9 adds `sessions.project_id`: the first project seen for a session wins. Rows imported earlier have no project until they are re-imported (`data rebuild`). AIR files may carry a `project_id`; one that is not an opaque token (≤64 alphanumerics) is replaced by its digest.
2. `Filter.project` restricts usage, events and sessions through the sessions table. It is exposed as `?project=` on every filtered endpoint, `GET /api/v1/projects`, `token-autopsy projects`, `usage --project`, `data purge --project` (the spec's example) and a top-bar filter in the Web Studio.
3. `crates/server/openapi.json` (OpenAPI 3.1) documents every route, parameter, request body and the typed error object, and is served at `/api/v1/openapi.json`. A test parses the router source and fails if a route is missing from the document or the document lists a route that does not exist.

Goals: I low · D med · T high · S med (integrators can generate clients; users can split by project without exposing paths).
## ADR-0024 · 2026-11-28 · Accepted
**Integrations write AIR JSONL; the SDK helps produce it; no plugins.**
1. Canonical AIR v1 JSONL is a third import format (`scan --agent air`). Sources of provider `other` use the AIR adapter. The store now takes each row's provider from the record instead of the scanned folder, so one AIR file can hold Codex, Claude Code and other records. For the built-in adapters nothing changes: their records always carry the folder's provider.
2. The importer treats AIR files as untrusted. The major version must be `air/1`. `source_ref` is rewritten to the real file and line. Payloads lose content-like keys and long strings, and unknown top-level fields are dropped. Invariant violations are flagged, never fixed.
3. `crates/sdk` has the JSON Schemas, constructors, a writer, a `LogConverter` trait, and `check()`, which runs the real importer in memory. The spec asks for a "Rust trait and adapter example" without loading unreviewed code, so the trait is for converters that run on their own, not for plugins loaded into Token Autopsy.
4. Provider names other than codex/claude_code are stored as `other`; the original name is not kept. A later schema version can add a free-form provider column.

Goals: I med (an open protocol others can target) · D med (untrusted-input import) · T high (reuses the import pipeline and its tests) · S high (any agent can be supported by a small converter).
## ADR-0023 · 2026-11-28 · Accepted
**Data purge with a preview token; retention; rebuild.**
1. `data purge` (CLI) and `POST /api/v1/data/purge` delete only Token Autopsy's own rows, never log files. Scopes: rows before a UTC day, one agent, one session, all imported data, or everything (also labels, acceptance specs, experiments and allowed folders).
2. A purge is always previewed first, inside a transaction that is rolled back. The preview returns a token hashing the scope and the counts. Applying recomputes the counts in a new transaction and commits only if the token matches, so the deletion is exactly what was previewed; if the data changed, the apply is refused (HTTP 409). The CLI shows the preview and deletes only with `--yes`.
3. Purging an agent or everything also forgets those files' import cursors, so a later scan imports them again. Purging a session or rows before a date keeps the cursors, so those rows stay deleted (new lines are still imported).
4. Retention (`data retention --days N`, `PUT /api/v1/settings`) deletes events and usage older than N days after each scan, rescan and watch poll. Rows without a timestamp are kept and counted. Default: keep everything.
5. `data rebuild` drops imported rows and re-imports the allowed folders; its preview counts log files that no longer exist, whose data a rebuild would lose.

Goals: I low · D med (transactional preview/confirm) · T high · S med (users trust a tool that can cleanly forget).
## ADR-0022 · 2026-11-28 · Accepted
**Wrapped, CSV and a PNG share card without an image library.**
1. `wrapped` summarizes an ISO week (Mon–Sun), a calendar month or all time, in UTC days: known tokens plus the count of unknown-usage requests, sessions, active days, cache-read share (only over requests whose three input parts are known, with n), an API-list-price estimate (N/A when nothing is priced), the previous period, top models, and waste candidates by rule. It holds aggregates only: no session IDs, prompts, paths or repository names. Requests without a timestamp belong to no period and are counted in a note.
2. The card is one layout (rectangles plus text runs) drawn twice: as SVG with escaped text, and as PNG with a built-in 5×7 pixel font, an 8-bit palette, and a single fixed-Huffman deflate block whose matches are byte runs. The card is about 50 KB and needs no image crate, font file or browser. The pixel font is Latin-only, so the card text is English; the page around it is localized. Correctness is checked by known CRC-32/Adler-32 values, Python's zlib (manually, during development) and the browser decoding it in E2E (`naturalWidth == 1200`).
3. CSV (RFC 4180, CRLF) neutralizes cells that start with `= + - @`, tab or CR by prefixing `'`. Report downloads from the API are always redacted; only the CLI has `--no-redact`.
4. Report building moved to `service::build_report`, so CLI and API produce the same files.

Goals: I low · D med (own PNG/deflate encoder, period maths) · T high (no dependency) · S high (a share card is what people post).
## ADR-0021 · 2026-11-28 · Accepted
**Watch by polling file sizes; Live Monitor over authenticated SSE.**
1. `token-autopsy watch` and the Live Monitor re-list the folders already allowed with `scan` and stat each log file. Only a file whose size or modification time changed goes to the normal incremental import, so an appended line is imported once and nothing is double-counted. Polling is used instead of `notify` (OS file events): it behaves the same on Windows, macOS, Linux and network drives, adds no dependency, and the cost (one `stat` per file every 2 s) is small next to the import itself. `notify` can replace the poll loop later without changing the contract.
2. Watching never widens access. There is no `--allow` on `watch`, and the Web toggle (`POST /api/v1/watch`) only reads authorized folders. It is off by default (`dashboard --watch` turns it on at start), Pause stops the loop at once, and demo data cannot be watched.
3. `GET /api/v1/stream` is SSE behind the same bearer token as every other endpoint. The page reads it with `fetch`, so the token never goes into a URL (the browser's `EventSource` cannot send headers). Events carry ids; a ring buffer of 256 events lets a reconnecting client resume from `Last-Event-ID`, and a `reset` event tells it to reload when events were dropped. Payloads hold counts, session IDs and rule IDs only.
4. Non-blocking hints run the waste rules on at most 3 touched sessions per poll, which bounds the work a burst of activity can cause.

Goals: I med (live diagnosis while an agent runs) · D med (incremental, resumable stream) · T high (no new dependency, reuses import) · S high (watching your agent live is the demo people try).
## ADR-0020 · 2026-11-28 · Accepted (spec v1.1 migration)
**Migration to AGENTS.md v1.1 (single Agent, no extra AI API), without restarting.** See GAP_ANALYSIS.md.
1. All verified work is kept. Differences are handled by compatible adjustments:
   - progress stays in `crates/analysis`;
   - derived findings stay recomputed, not stored;
   - tests stay in each crate's `tests/`.
2. Development uses one Agent, sequentially. No subagents and no external AI reviewers. Self-review relies on independent oracles (hand-computed fixtures, ccusage, cross-checks, E2E tests).
3. The product contains no LLM client. A test asserts that the capabilities report says `network: none`, and the dependency tree has no HTTP client crate.
4. **P7-06 is re-scoped.** Importing manually executed live runs is the core V1.0 feature: the user runs their own agent CLI and Token Autopsy measures the resulting logs. An automated live CLI runner becomes optional (P7-09), is off by default, and is never run by the development Agent.
5. P4-07d (second annotator) is DEFERRED as optional. No agreement number is reported without a real second person. P4-07b (real labels) is optional, and synthetic oracle results stay labelled synthetic-only.

Goals: I med (keeps the differentiators) · D low (no new algorithms) · T high (no rework) · S med (works with no API key).
## ADR-0019 · 2026-11-28 · Accepted
**Agent Arena: manifests, a free replay runner, and verdicts that cannot overclaim** (new crate `token-autopsy-experiment`, DB migration 7).
1. An `token-autopsy-experiment/1` manifest fixes the task and baseline, the acceptance spec, arms (exactly one baseline), agent/model/version, the environment notes, repeats, seed, order and limits, plus a quality gate (non-inferiority margin, pre-registration, minimum runs). The manifest ID hashes all of that **and the digest of every input file**, so a changed trace or spec makes a different experiment. Input paths must be relative and resolve, after following symlinks, inside the manifest's folder.
2. The schedule is seeded (SplitMix64). By default it is interleaved: every round runs each arm once, with the arms shuffled.
3. The **replay** runner ingests one recorded trace per run into a fresh in-memory store, then measures it with the normal progress pipeline. Traces are never reused to inflate n. Per-run limits apply at the observable request boundary, and the request that crosses the limit is still counted and disclosed. The batch token budget and cancellation mark the remaining runs `cancelled`. Every run is stored, failed and cancelled ones included, with counts and statuses only.
4. Comparison:
   - Success rate uses all runs as denominator (Wilson CI).
   - Tokens and time are reported as median/IQR. Tokens-to-acceptance covers successes only, with n.
   - The CI is a seeded percentile bootstrap of the median difference, computed only when each arm has at least `min_runs_per_arm` runs; below that the comparison is exploratory.
   - The savings ratio is shown only when quality is maintained and the data are comparable.
   - The verdict is one of: not comparable, quality not maintained, observed trend, no difference, candidate uses more, or verified improvement. **A replay can at most give "observed trend"**: recorded traces cannot show that a strategy changes model behaviour. "Verified improvement" needs a live runner, a pre-registered gate, enough runs, and a CI entirely below zero.
5. The API and Web page only read experiments. Runs are started from the CLI, so the HTTP API never opens a manifest by path.
6. The **live runner is not built yet.** `--runner live` is rejected as an invalid argument, and `plan` says it is unavailable. Building it needs an isolated runner design (worktree per run, no secrets, resource limits, cancellation). Running it needs the user's approval per batch, because it spends model quota.

Goals: I high (the counterfactual part of the product, with built-in honesty limits) · D high (seeded schedule, bootstrap, censoring) · T med (free replay validates the machinery before any paid run) · S med (`benchmark demo` works offline in seconds).
## ADR-0018 · 2026-11-27 · Accepted
**TypeScript 6 for the Web Studio; E2E on the real binary.** typescript-eslint 8.74 refuses TypeScript 7.0 (the native port), so the web app pins `typescript@6`. Revisit when typescript-eslint supports TS ≥7.1. The E2E suite starts `token-autopsy dashboard --demo --port 0` and reads the token from stdout, so it covers the true fixture → DB → analyzer → API → UI chain (§10). Locally it drives the system Edge, so there is no browser download; CI installs Playwright Chromium.
Goals: D med · T med · S med.

## ADR-0017 · 2026-11-27 · Accepted (standing authorizations from the user)
The user granted these standing authorizations in chat on 2026-11-27 ("都授權，繼續往後做"):
1. **Local commits on feature branches**, without asking each time. No push, no commits to `main`, no force operations or history rewrites of pushed commits.
2. **Installing project-local development dependencies** (cargo crates; pnpm packages under `apps/web`; Playwright using the already-installed system Edge). Nothing global.
3. **Read-only analysis of the user's local Codex / Claude Code logs**, aggregates only. No content is stored or committed; throwaway databases are deleted.

Still requiring explicit approval each time: push, creating remotes, releases or publishing, live experiments that use model quota or money, global installs or setting changes, deleting user data.
Goals: T high (fewer interruptions) · S low.

## ADR-0016 · 2026-11-27 · Accepted
**Web Studio stack and security.**
- **Server:** axum 0.8 + tokio, bound to loopback only. A per-start random token travels in the URL fragment and is sent as a bearer header; it is kept in `sessionStorage` per tab and removed from the address bar. Host and Origin are checked, there is no CORS, and the CSP is strict. Store access goes through `spawn_blocking` behind a mutex.
- **Mode:** the server runs in exactly one mode (DEMO or local), and every response carries `data`, so the two never mix.
- **Shared logic:** CLI and API share `token_autopsy_server::service`, so their numbers cannot diverge. A test checks that the API's totals equal the golden values.
- **Frontend:** React 19 + TypeScript 7 + Vite 8, using pnpm with a frozen lockfile. There is no UI or chart library: charts are hand-drawn SVG/HTML with table alternatives, and there are no external fonts or CDN.
- **Embedding:** `crates/server/build.rs` embeds `apps/web/dist` when present. Without it the binary still builds and serves a notice, so pure-Rust builds keep working.
- **State:** filters live in the URL query string; the language and theme preferences live in `localStorage` (wrapped in try/catch).
Goals: I med · D med · T med · S high (60-second first look, offline, trustworthy).

## ADR-0015 · 2026-11-27 · Accepted
**Behaviour graph and state cycles.** petgraph `DiGraph`. File versions advance only on a reported-successful edit/write, so no versions are invented for shell edits. Content state is an edit stack where an exact reverse pops it; cycles are SCCs of the observation-transition graph. Kosaraju was chosen over Tarjan because petgraph's Tarjan recursed and overflowed the stack on a 20,000-state chain. Writer lookup uses a hash map to keep the build linear. The graph is a separate view; it does not change rule results yet (P4-11 would need its own ablation).
Goals: I high · D high · T low · S med.

## ADR-0013 · 2026-11-27 · Accepted
**Salted fingerprints for diagnostics.** To detect waste without storing content, adapters hash normalized tool targets, results, errors and edits with a random per-database salt (`settings.fingerprint_salt`, migration 5). Fingerprints are comparable only within one database, and a dictionary attack on common paths or commands needs the salt (§8: no unsalted path hashes). The salt lives in the local DB and is never exported. Reports carry no fingerprints. The coarse `error_class` and `tool_class` labels are stored in clear text. The `regex` crate (linear-time) is used for normalization, so there is no ReDoS risk.
Trade-off: fingerprints are computed at import, so rows imported before this version have none. Rules then abstain or lower confidence; a rescan into a fresh DB fills them in.
Goals: I high · D high · T med · S high.

## ADR-0014 · 2026-11-27 · Accepted
**Rules R01–R06 v0.1 and evaluation protocol.** Thresholds are AGENTS.md §6.3's starting values, unchanged. The synthetic scenario labels were fixed before the first run. Real-data runs are allowed to fix *coverage* bugs (tool-name mapping) but not to tune thresholds while real findings are unlabelled. The CLI shows medium and high findings by default, because low-confidence ones are candidates (§6.3: "低信心可篩選，不能默認當確定浪費").
Evidence: benchmarks/results/E2-E5-synthetic.md.
Goals: I high · D high · T med · S med.

## ADR-0011 · 2026-11-27 · Accepted
**Cost estimates.** Price tables are versioned JSON (`token-autopsy-prices/1`) with a source and a verified date. Prices are decimal strings parsed to integer micro-USD per MTok, and costs are summed exactly in femto-USD (`u128`). A request is priced only when the model, every token part, the 5-minute/1-hour cache-write split, a listed speed and a listed region are all known. Otherwise it is N/A with a reason. No region reported → base rate, and the count is shown. Only verified first-party Claude prices are built in. Other providers are N/A until the user supplies a table. Outputs say "API-equivalent list price, not subscription spend". When nothing is priced, the UI shows "N/A", never "$0".
Evidence: hand-computed tests; closed-day Claude cost equal to ccusage per model.
Gap: price changes over time are not modeled.
Goals: I med · D high · T med · S high.

## ADR-0012 · 2026-11-27 · Accepted
**Reports are redacted by default.** Session, turn and subagent IDs and request keys become report-local pseudonyms (`session-1`, `turn 1.2`, `agent-1`). Source references and per-tool spans are dropped. `--no-redact` shows the real IDs. The HTML is self-contained: no script, no external resources, CSP `default-src 'none'`, all text escaped.
Goals: I low · D med · T low · S high (safe to share).

## ADR-0010 · 2026-11-27 · Accepted (revises ADR-0006 for Codex)
**Codex usage sources.**
1. `token_usage_record` (has `response_id`) is the primary source, keyed globally as `codex:resp:<response_id>`.
2. A `token_count` whose `last_token_usage` equals the values of the immediately preceding record is the same request. It updates cumulative bookkeeping only and is not counted.
3. A `token_count` without a preceding record (older logs) is keyed by the cumulative fingerprint, as in ADR-0006.
4. Log files ending in `.jsonl.zst` are read with a streaming pure-Rust decoder (`ruzstd`), and Codex default roots include `archived_sessions`.
Evidence: E1 cross-check (benchmarks/results/E1-ccusage-2026-11-27.md). 17 record-only requests explained the whole remaining difference on the plain-file days. In 4,241 cases the record was immediately followed by its `token_count` with identical values.
Limitation: a request that appears as a record in one file and only as a fingerprint-keyed count in another (a copy across Codex versions) would be counted twice. Not observed; to be watched through the store's duplicate statistics.
Goals: I med · D high · T med · S high (numbers that match the best-known tool, with reasons).

## ADR-0009 · 2026-11-27 · Accepted
**Attribution tree, no weighting yet.** Requests are attributed to exactly one turn from observed boundaries: Codex `task_started`, or the order of Claude main-thread prompts. Unknown turns go to an explicit `(unattributed)` frame instead of a guess. The line limit was raised from 8 to 32 MiB because the largest real lines (~10.6 MiB) are compaction / tool-result records whose events were being lost; none carried usage. Usage `turn_id` was added in DB migration 2. Rows from v1 keep NULL and show as unattributed.
Goals: I high (profiler that refuses to invent numbers) · D high (conservation property tests) · T med · S high (the README demo image).

## ADR-0008 · 2026-11-27 · Accepted
**Scan authorization** is recorded per (provider, canonical folder) in `authorized_roots`. The first scan needs `--allow`, and later scans of the same folder do not.
Goals: I low · D med · T low · S high (trust, a privacy-first UX).

## 2026-12-13 · Codex cumulative fingerprint eligibility

An empty or partial snapshot can be constant while usage changes. Require
an unsigned total or both input and output counts before hashing the original
snapshot. This preserves existing keys for complete counters. Otherwise reuse
the flagged line digest fallback. A timestamp change can defeat that fallback,
so the data cannot establish an exact request count in every degraded log.
I low (existing fallback), D high (cross-chunk and SQLite invariants),
T medium (prevents hidden usage), S medium (trust in reported totals).

## 2026-12-13 · Per-model coverage alongside priced totals

Preserve the priced-only by_model map for existing readers. Use a separate
array so missing names remain null and cannot collide with a named model.
Calculate components once at the applicable rate and round after summation.
I medium (coverage in comparisons), D high (exact arithmetic and missing data),
T medium (cache visibility), S medium (reproducible demo). Cost: extra per-model
aggregates. Time-dependent pricing remains outside this change.

## 2026-12-14 · Use observed result order (rules 0.3)

The first completed call can supply a baseline even when it started second.
Use event positions already paired by the analyzer. No extra log data is
stored. Bound R06 runs from their first call to avoid indefinitely chained
gaps. I medium (reuse eligibility), D high (out-of-order evidence),
T high (impact excludes the initial batch), S medium (explainable findings).
Tradeoff: incomplete logs and boundary-spanning bursts can reduce recall.

## 2026-12-14 · Slide unfinished R06 groups only

Dropping all attempts on expiry hid short bursts close to the boundary.
Keep the still-valid suffix until the group qualifies. Once a qualifying
group expires, close it without sharing evidence with the next one.
I medium (window policy), D high (both retry paths), T medium (missed retry
evidence), S medium (explainable time bounds). No new persisted state.
