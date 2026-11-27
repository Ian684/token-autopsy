# Fixtures

All files under `synthetic/` are hand-written. They contain no real prompts, paths, IDs or secrets. Text fields hold the placeholder `SYNTHETIC`. `expected/` holds totals **worked out by hand**, as shown below. Tests compare the full pipeline (adapter → SQLite store → query) against these files. Real logs must never be placed here (`fixtures/private/` is git-ignored).

## codex/normal.jsonl — normal, cumulative, duplicate emission, null info, compaction
Per-request `last_token_usage` (input includes cached):

| # | input | cached | uncached = input − cached | output | reasoning (subset) | cumulative total |
|---|---|---|---|---|---|---|
| 1 | 1000 | 200 | 800 | 300 | 100 | 1300 |
| (dup) | same cumulative total as #1 → skipped | | | | | 1300 |
| 2 | 1500 | 1200 | 300 | 200 | 0 | 3000 |
| (info null) | no usage | | | | | |
| 3 | 800 | 0 | 800 | 50 | 10 | 3850 |

Totals: uncached 1900, cache_read 1400, cache_write 0, output 550, reasoning 110 (not added), input_total 3300, total 3850. The last cumulative `total_tokens` is also 3850, which cross-checks the result. A naive sum of every `last_token_usage.total_tokens` would give 5150 (double-counting the duplicate).

## codex/edge.jsonl — corrupt, empty, missing field, raw-total mismatch, unknown type, partial tail
- line 2 is corrupt, line 3 is empty, and the last line is an unterminated partial write. It is not consumed and not counted.
- req 1: input 500, cached 100 → uncached 400. `cache_write_input_tokens` is **missing** → unknown, so input_total and total are unknown for this request.
- req 2: 100/0/0, output 10. The reported `total_tokens` of 999 ≠ 110 → flagged `raw_total_mismatch`, and the reported value is kept only as `raw_total`.
- Totals: uncached 500; cache_read 100; cache_write known 0 + 1 unknown; output 50; input_total known 100 + 1 unknown; total known 110 + 1 unknown.

## codex/records.jsonl — token_usage_record + token_count pairing (ADR-0010)
| line | record | counted as | uncached | cache read | output | reasoning |
|---|---|---|---|---|---|---|
| 4–5 | record resp_1, then its token_count (same values) | resp_1 once | 600 | 400 | 100 | 20 |
| 6 | token_count repeated, cumulative unchanged | skipped (repeat) | | | | |
| 7 | record resp_2, **no** token_count (automated call) | resp_2 | 500 | 1500 | 50 | 0 |
| 8–9 | record resp_3, then its token_count | resp_3 once | 400 | 100 | 30 | 5 |
| 10 | exact duplicate line of resp_3 | store duplicate | | | | |
| 11 | token_count with no record before it (old format) | cumulative fingerprint | 300 | 0 | 10 | 0 |

Totals: uncached 1800, cache_read 2000, output 190, reasoning 25, input_total 3800, total 3990. Note that the cumulative `total_tokens` (1940) does **not** include resp_2: requests that only have a record are missing from Codex's own running total.

## claude/normal.jsonl — content-block duplicates, stream update, sidechain, missing thinking, synthetic message
| key | input (uncached) | cache_read | cache_write | output | thinking |
|---|---|---|---|---|---|
| msg_A/req_A (2 lines, same usage → 1) | 10 | 5000 | 2000 | 400 | 150 |
| msg_B/req_B (2 lines, output 80 → 90: keep 90, flag `dedup_updated`) | 20 | 7000 | 300 | 90 | 0 |
| msg_C/req_C (sidechain agent-1, no `output_tokens_details`) | 5 | 1000 | 0 | 60 | unknown |
| msg_Z `<synthetic>` model | skipped | | | | |

Totals: uncached 35, cache_read 13000, cache_write 2300, output 550, input_total 15335, total 15885; reasoning 150 known + 1 unknown.

## claude/edge.jsonl — missing requestId, missing cache_read, corrupt line, unknown kind
msg_D: input 50, cache_creation 0, output 5, and `cache_read_input_tokens` is missing → input_total and total are unknown.
