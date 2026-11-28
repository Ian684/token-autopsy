# E2 detection and E5 ablation — synthetic only (2026-11-27)

**Read this first.** All 42 scenarios were written by the same author as the rules (`crates/bench/src/scenarios.rs`). The labels were fixed before the first run, but the scenarios still encode the author's own idea of waste. These results show that the rules **behave as specified** and that state-awareness removes the false positives a count-only baseline produces. They do **not** show accuracy on real sessions. Real-data precision and recall are BLOCKED until real findings are labelled (`token-autopsy diagnose --mark`).

Reproduce: `cargo run -p token-autopsy-bench --release -- --write` (raw numbers in `E2-E5-synthetic.json`; regression gate: `cargo test -p token-autopsy-bench`).

## Data
42 Claude-Code-format traces run through the real pipeline (JSONL → adapter → SQLite → rules): 8 for R01, 8 for R02, 6 for R03, 5 for R04, 3 for R05, 4 for R06, 4 healthy sessions and 4 mixed. They include hard negatives (re-read after edit or compaction, paging through a file, the same command in different directories, tests re-run after edits, changing errors, progressive edits, large but flat context), candidates (polling, single undo, undo after a user message, retries with backoff, context growth) and deliberately incomplete data (no results logged, no error text). 21 scenarios are holdout. No thresholds were tuned on any of them: the defaults are AGENTS.md §6.3's starting values.

Scoring is per scenario and per rule:
- **High:** a high-confidence finding counts as positive, scored against the `waste` labels.
- **Any:** any finding counts, and candidate/unknown labels are not false positives.
- **Naive:** the same rule families counted without any state (≥3 same target / path / tool failures; any request ≥150k input).

## E2 results

| Method | Split | Precision | Recall | F1 | TP / FP / FN |
|---|---|---|---|---|---|
| State-aware, high confidence | all | 1.00 | 1.00 | 1.00 | 19 / 0 / 0 |
| State-aware, high confidence | holdout | 1.00 | 1.00 | 1.00 | 7 / 0 / 0 |
| State-aware, any confidence | all | 1.00 | 1.00 | 1.00 | 19 / 0 / 0 |
| Naive count baseline | all | 0.26 | 1.00 | 0.42 | 19 / 53 / 0 |
| Naive count baseline | holdout | 0.21 | 1.00 | 0.34 | 7 / 27 / 0 |

Per rule, naive precision is R01 0.38, R02 0.16, R03 0.50, R04 0.19, R06 0.25, and R05 0.00 (it fires on a large flat context). On the 3 deliberately incomplete scenarios, no high-confidence finding was produced.

## E5 ablation (each state check switched off alone)

| Variant | High P | High R | Any P | Any R | Reading |
|---|---|---|---|---|---|
| full | 1.00 | 1.00 | 1.00 | 1.00 | |
| no epoch (compaction) | 0.95 | 1.00 | 0.95 | 1.00 | re-reads after compaction become false positives |
| no write tracking | 0.90 | 1.00 | 0.90 | 1.00 | re-runs after edits become false positives |
| no result fingerprint | 1.00 | 0.58 | 0.90 | 1.00 | content equality unproven → findings drop to medium; changing output gets flagged |
| no error signature | 1.00 | 0.74 | 0.95 | 1.00 | failure loops drop to medium; changing errors get flagged |
| no graph evidence (added 2026-11-28, P4-11) | 1.00 | 1.00 | 1.00 | 1.00 | **no measurable effect here**: the set is at the ceiling, and no labelled scenario has a single undo back to an observed state. The upgrade is shown on a targeted case (`a_single_undo_back_to_an_observed_state_is_confirmed_by_the_graph`); its real-data effect is unmeasured. |

## Real-data smoke run (no labels, counts only)
On the author's own logs (316 Codex + 9 Claude Code files, throwaway DB, deleted afterwards), scan took 13.8 s and diagnose 1.2 s. Findings: R01 7, R02 20, R03 7, R04 1, R05 132, R06 15. By confidence: 13 high, 34 medium, 135 low.

Two things changed because of this run, neither of them a threshold:
1. Older Codex logs name the shell tool `shell_command`, which had not been mapped to the exec class, so it was missed by R02/R03. It is now mapped.
2. R05 produced 132 low-confidence candidates, too many to be useful as a default view. The CLI now hides low-confidence findings by default and shows the hidden count. The R05 thresholds were **not** changed, to avoid tuning on unlabelled real data.

Nothing here measures whether these real findings are correct.

## Known limitations
- Same author for scenarios and rules. No second annotator. No independent holdout.
- Only Claude-format synthetic traces. Codex is covered by the real smoke run only.
- R04 sees edits made through edit/write tools, not edits made by shell commands.
- R05 cannot attribute context growth to its causes.
