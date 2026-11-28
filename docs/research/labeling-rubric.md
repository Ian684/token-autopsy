# Labelling rubric for waste findings (rule version 0.1)

Purpose: measure how often token-autopsy's findings on **real** sessions are actually waste (precision), so that results do not rest only on synthetic data written by the rules' author (AGENTS.md §9). A Traditional Chinese version is in [labeling-rubric.zh-TW.md](labeling-rubric.zh-TW.md). If the two differ, this English file is the reference.

## 1. The question you answer
For each finding, answer one question:

> **Looking only at what the agent could already know at that moment, was at least one of the calls marked `[counted]` avoidable without losing anything the task needed?**

| Label | When |
|---|---|
| `accept` | Yes. At least one `[counted]` call was avoidable. The information it produced was already available, or the repeated attempt had no reasonable new hypothesis. |
| `reject` | No. Every `[counted]` call was justified: it checked something that could have changed, waited on purpose, followed a new instruction, or the rule misread the situation. |
| `ignore` | You cannot tell from what you can see (missing lines, unclear intent), or the finding is about something you do not understand. `ignore` is excluded from precision. Use it rather than guessing. |

Rules for applying this:
- Judge the agent's **decision at that time**, not the outcome. A re-run that happened to give the same result is still justified if something relevant *could* have changed.
- Do not judge the size of the waste, only whether waste happened. Severity is not being evaluated here.
- One avoidable call is enough for `accept`. You do not have to agree with the exact count.
- If the finding is right about the waste but its stated reason is wrong (e.g. R02 calls it a repeated command but it really is polling that did not need to happen), label the waste (`accept`) and write a note in your own log.

## 2. Per-rule guidance

| Rule | Typical `accept` | Typical `reject` |
|---|---|---|
| R01 repeated read | Same file and range read again with nothing in between that could change it; the content was already in context. | A shell command or external process could have changed the file; the agent was deliberately re-checking after a tool it could not observe; the earlier read was cut off and the re-read was needed. |
| R02 repeated command/search | Same command, same output, nothing relevant changed in between; the agent just forgot. | Polling or waiting on something external (CI, server start); a flaky test re-run on purpose; the command has side effects the agent needed again. |
| R03 failure loop | Same error after each edit; the edits did not address the error; the agent kept guessing. | Each edit tried a clearly different, reasonable fix (a real search); the error message is the same but the cause changed; the user asked for another attempt. |
| R04 oscillation | A change was made, undone, and redone with no new information; dithering. | A deliberate experiment (try, measure, revert); a user asked for the revert; the revert fixed a mistake that could not have been foreseen. |
| R05 context growth (low confidence) | The context kept growing with large tool outputs that were never used again, and compacting or splitting the task was clearly possible. | Normal growth of a long task; the large outputs were needed. |
| R06 failure storm | The same tool kept failing in the same way and retrying could not help (e.g. auth, missing binary). | A transient failure (network, startup) where retrying was the right call; the retries had backoff and succeeded. |

## 3. Procedure
1. Rescan into the database you will label (fingerprints are computed at import):
   `token-autopsy scan --agent claude --allow` and `token-autopsy scan --agent codex --allow`.
2. Draw a **blind, stratified** sample. Strata are rule × confidence, and the same seed gives the same sample:
   `token-autopsy diagnose --min-confidence low --sample 40 --seed 1 --blind`
3. For each finding, open the evidence, which shows the original log lines read live from your files and never stored:
   `token-autopsy diagnose --explain ID --blind`
   `[first]` is the first occurrence (assumed necessary), `[counted]` marks what the rule counts as redundant, and `[context]` is everything in between. User messages are not shown, only that one happened. If you need them, open the log file named in the output.
4. Label: `token-autopsy diagnose --mark ID=accept|reject|ignore`. Labels stay in your local database.
5. Repeat steps 2–4 with the same seed until the sample is exhausted; the sample skips already-labelled findings. Aim for at least **10 judged (accept + reject) per stratum** you want to report. Fewer than that is reported as exploratory.
6. Report: `token-autopsy diagnose --labels-report` (add `--json` for the raw numbers). It shows precision per rule × confidence with a Wilson 95% interval.

Time budget: about 1–2 minutes per finding, so a 40-finding sample takes roughly an hour.

## 4. Second annotator (agreement)
Finding IDs depend only on the rule, session and event contents, so two databases scanning the same logs produce the same IDs.
1. The second person uses their own database: `token-autopsy --db second.db scan … --allow`, then the same `--sample … --seed 1 --blind`, `--explain`, `--mark`.
2. They must not see the first person's labels.
3. `token-autopsy diagnose --labels-report --compare-db second.db` reports raw agreement and Cohen's kappa over the findings both people labelled.
4. Report kappa next to precision. Disagreements are discussed *after* both have finished; the first person's labels are not changed to match.

## 5. What is and is not measured
- Finding labels measure **precision**. **Recall** (missed waste) needs a separate pass over sessions that have **no** findings:
  1. `token-autopsy diagnose --recall-sample N --seed S` draws a seeded sample of unreviewed sessions without findings.
  2. Open each session in the Session Explorer or with `timeline --session ID`, and look for waste of any rule.
  3. Record the result with `token-autopsy diagnose --review ID=none` or `--review ID=R01,R03`.
  4. `--labels-report` then shows the miss rate (sessions with missed waste ÷ reviewed sessions, Wilson 95% interval) and which rules were missed.

  The miss rate bounds recall but is not recall itself, because sessions with findings can also hide missed waste. Report it with the sample size.
- Labels from the rules' author or the project owner are not independent; report who labelled.
- Report real results separately from synthetic ones, together with the rule version, the seed, the sample size and the `ignore` count. Keep negative results.
- Do not change rule thresholds based on the labelled sample and then report precision on that same sample. Use a new seed (a fresh sample) for the post-change measurement.

## 6. Privacy
`--explain` reads your own log files at display time. Nothing it shows is written to the database, the reports or any export. Labels and finding IDs contain no content. Do not paste `--explain` output into issues or shared documents without reviewing it first.
