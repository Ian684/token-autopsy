# Security

## Supported versions
| Version | Supported |
|---|---|
| Unreleased (`main` / source builds) | Fixes land on the latest commit only |
| Releases | None yet. After 1.0, the latest minor release gets security fixes. |

## Reporting a vulnerability
Please **do not open a public issue**. Use GitHub's private vulnerability reporting on the project repository (Security → Report a vulnerability). It will be enabled when the repository is published; until then the project is not distributed.

Include the version or commit, your OS, steps to reproduce, and the impact. Do not include real logs or secrets; a synthetic reproduction is enough. You should get an acknowledgement within 7 days. A fix or mitigation is targeted within 30 days for high-severity issues, and the advisory is published after the fix is released.

In scope: anything that lets another local user, a web page or a crafted log file read data, run code, write outside the database, or make Token Autopsy send data anywhere. Out of scope: attacks that already require full control of the user's account.

## Threat model (draft, 2026-11-27)

| Asset | Threat | Current control | Status |
|---|---|---|---|
| User's logs (prompts, code, secrets) | Copied into the DB or exports | Adapters keep metadata only; `private_content_is_not_stored` test scans DB bytes | Implemented |
| Files outside the log folders | Symlink / path traversal during scan | `discover` never follows symlinks, has a depth limit, and only reads `*.jsonl`; `ingest_file` refuses symlinks | Implemented, needs adversarial tests |
| Host memory | JSON bomb / huge lines | 8 MiB line cap, oversized lines skipped and counted; streamed 4 MiB chunks | Implemented; nesting-depth limit relies on serde_json's default (128) |
| Analyst trust | Malicious log text acting as instructions | Logs are parsed as data only; nothing is executed or evaluated | Implemented |
| Accounting integrity | Double counting from duplicates, copies, restarts | Content-derived request keys; cursor and data committed in one transaction | Implemented and tested |
| Hostile log keys | Unbounded diagnostic maps | Unknown-type keys truncated to 64 chars | Implemented |
| Local DB | SQL injection | Parameterised queries only | Implemented |
| Web Studio / API | Other local users or web pages reading data | Binds 127.0.0.1 only; a random 256-bit token per start, passed in the URL **fragment** (never sent to servers or logs) and required as `Authorization: Bearer`; the token is not accepted in the query string | Implemented; `token_is_required_and_checked` |
| Web Studio / API | DNS rebinding, cross-site requests (CSRF) | Host must be the loopback address and port; a foreign `Origin` → 403; no CORS headers ever; writes need the bearer token, which no cross-site page can attach | Implemented; `host_and_origin_checks_block_rebinding_and_cross_site`, form-POST test |
| Web Studio | XSS | React escapes text; no `dangerouslySetInnerHTML`; CSP `default-src 'none'; script-src 'self'`; no inline scripts; no external resources; `frame-ancestors 'none'` | Implemented; `security_headers_on_everything` |
| Web Studio | Sensitive content on screen | Only "Show original log lines" reads content, live from the user's own files and never stored; API responses are `no-store` | Implemented |
| Web Studio | Side effects via GET | GET never writes; the only writes are POST label, POST rescan and POST watch on/off of already-authorized folders (refused in demo) | Implemented; tests |
| AIR JSONL import | Content smuggled in payloads or extra fields; forged provenance | Payload content keys, long strings and unknown top-level fields are dropped; `source_ref` is rewritten to the real file and line; only `air/1` is accepted | Implemented; `private_content_is_not_stored` includes the AIR fixture |
| Own data deletion | Deleting more than the user saw, or touching log files | Purge is previewed in a rolled-back transaction; applying needs the preview's token (scope + counts) and is refused if the data changed; only DB rows are deleted; refused on demo | Implemented; purge tests |
| Live stream (SSE) | Another page or user reading live activity; unbounded work | `/stream` needs the bearer token (read with `fetch`, so it is never in a URL); events hold counts, session IDs and rule IDs only; watching is off by default, reads only authorized folders, and diagnoses at most 3 sessions per poll | Implemented; `watch_is_off_by_default_streams_ticks_and_stops` |
| Experiment manifests | Reading files outside the experiment, or a changed input being reused under the same ID | Input paths must be relative and resolve (after symlinks) inside the manifest folder; every input is digested into the manifest ID; the API never opens manifests by path and cannot start runs | Implemented; tests |
| Live experiment runs | Spending quota or money, leaking secrets, side effects in the user's repo | Not built: `--runner live` is rejected. Any future live run needs an isolated runner and per-batch approval (ADR-0019) | Not started |
| Instruction files (optimizer) | A patch silently weakens safety or test rules, or overwrites user edits | Protected lines can never be removed; weakening phrases are refused; stale files are refused; apply writes a copy, or in place with a backup; rollback refuses if the file changed after apply; the Web page only previews pasted text | Implemented; tests |
| Web experiment actions | Starting runs or reading files through the browser | Replay only re-reads the files a manifest was registered with from the CLI (re-digested); import accepts session IDs only; no paths sent or returned | Implemented; tests |
| Exports (report, wrapped card) | Secret leakage, CSV formula injection, scripts in SVG/HTML | Reports are redacted by default (always, from the API); the card has aggregates only; CSV cells starting with `= + - @`, tab or CR get a leading `'`; SVG/HTML text is escaped and has no script; downloads happen only on click | Implemented; `csv_cells_are_formula_safe`, `wrapped_and_reports_are_aggregates_and_agree_with_usage` |

## Dependencies
- Third-party licenses: [docs/release/THIRD_PARTY_LICENSES.md](docs/release/THIRD_PARTY_LICENSES.md), regenerated with `cargo run -p token-autopsy-bench -- --licenses`. A test fails when `Cargo.lock` has an unlisted package or a license outside the allowlist.
- Known vulnerabilities: CI runs `cargo audit` and `pnpm audit --prod`. The product itself never downloads anything.
