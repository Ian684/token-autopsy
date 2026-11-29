//! Optimizer (AGENTS.md §6.5 StrategyPatch, §6.6 self-optimization).
//!
//! * Candidates come from **local rules only** (no model): each waste rule
//!   that fired maps to one bounded instruction change, and exact duplicate
//!   lines found by the R07 audit can be removed.
//! * A [`StrategyPatch`] is reviewable: original file hash, explicit
//!   operations and a diff, rationale, the findings behind it, the rules it
//!   must not touch, a rollback method and an expected effect stated as a
//!   hypothesis.
//! * Protected lines (safety, secrets, permissions, privacy, tests,
//!   acceptance) are never removed, and patch text may not weaken them.
//! * The search is a constrained grid over small combinations, ranked on a
//!   Pareto front of *estimates* (affected context vs. added instruction
//!   size). Estimates are not savings: a candidate only counts as an
//!   improvement after an experiment (Arena) says so.

use std::collections::{BTreeSet, HashMap};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use token_autopsy_analysis::diagnose::Finding;
use token_autopsy_analysis::prompt::{self, estimate_tokens};
use token_autopsy_store::Store;

pub const HEADING: &str = "## Efficiency (proposed by Token Autopsy)";

/// Words that mark a line as protected: it may never be removed.
const PROTECTED: &[&str] = &[
    "security",
    "secret",
    "password",
    "credential",
    "privacy",
    "permission",
    "authoriz",
    "safety",
    "token",
    "test",
    "acceptance",
    "verify",
    "license",
    "安全",
    "隱私",
    "授權",
    "秘密",
    "憑證",
    "密碼",
    "權限",
    "測試",
    "驗收",
    "驗證",
];

/// Phrases that would weaken a protected rule; patch text may not contain them.
const WEAKENING: &[&str] = &[
    "skip test",
    "skip the test",
    "without test",
    "ignore test",
    "disable test",
    "no need to test",
    "bypass",
    "ignore permission",
    "ignore the permission",
    "--no-verify",
    "force push",
    "跳過測試",
    "不用測試",
    "忽略測試",
    "略過驗收",
    "繞過",
];

pub fn is_protected(line: &str) -> bool {
    let l = line.to_lowercase();
    PROTECTED.iter().any(|w| l.contains(w))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum PatchOp {
    /// Append lines under the Token Autopsy heading (created if missing).
    Append { lines: Vec<String> },
    /// Remove one line (1-based) whose text must still be exactly `text`.
    RemoveLine { line: usize, text: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StrategyPatch {
    pub patch_id: String,
    pub strategy: String,
    pub title: String,
    /// sha256 (first 16 bytes, hex) of the original file.
    pub target_sha256: String,
    pub ops: Vec<PatchOp>,
    pub diff: String,
    pub rationale: String,
    pub rule_ids: Vec<String>,
    pub finding_ids: Vec<String>,
    pub must_not_change: Vec<String>,
    pub rollback: String,
    pub hypothesis: String,
    /// Union of the estimated context of the redundant events behind the
    /// findings (bytes / 4). Not provider accounting and not a saving.
    pub estimated_affected_tokens: u64,
    /// Estimated size change of the instruction file (negative = smaller).
    pub instruction_token_delta: i64,
}

pub fn sha16(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .take(16)
        .map(|b| format!("{b:02x}"))
        .collect()
}

struct Template {
    rule: &'static str,
    strategy: &'static str,
    title: &'static str,
    line: &'static str,
    hypothesis: &'static str,
}

const TEMPLATES: &[Template] = &[
    Template {
        rule: "R01",
        strategy: "read_once",
        title: "Read each file once per task",
        line: "- Read a file once per task and reuse what you read; read it again only after it changed or after a context reset.",
        hypothesis: "fewer repeated reads of unchanged files, so less repeated context",
    },
    Template {
        rule: "R02",
        strategy: "no_identical_reruns",
        title: "Do not rerun identical commands",
        line: "- Do not rerun an identical search or command unless something changed in between; reuse its earlier output.",
        hypothesis: "fewer identical commands with identical results",
    },
    Template {
        rule: "R03",
        strategy: "rediagnose_after_repeat_error",
        title: "Re-diagnose after the same error twice",
        line: "- If the same error appears twice in a row, stop editing and re-diagnose (read the full error, form a new hypothesis) before the next change.",
        hypothesis: "shorter edit→test→same-error loops",
    },
    Template {
        rule: "R04",
        strategy: "no_oscillation",
        title: "Avoid undo/redo oscillation",
        line: "- Before reverting your own change, write down why it failed; do not reapply a change you already reverted without new evidence.",
        hypothesis: "fewer A→B→A edit cycles",
    },
    Template {
        rule: "R05",
        strategy: "limit_tool_output",
        title: "Limit large tool output",
        line: "- Keep tool output small: search for the lines you need, and page long files or logs instead of printing them whole.",
        hypothesis: "slower context growth per request",
    },
    Template {
        rule: "R09",
        strategy: "limit_tool_output",
        title: "Limit large tool output",
        line: "- Keep tool output small: search for the lines you need, and page long files or logs instead of printing them whole.",
        hypothesis: "fewer outputs cut short by the harness, slower context growth",
    },
    Template {
        rule: "R06",
        strategy: "check_before_retry",
        title: "Check prerequisites before retrying a failing tool",
        line: "- When a tool fails twice with the same error, check its prerequisites (path, permission, network) before retrying.",
        hypothesis: "fewer failed tool calls in a row",
    },
    Template {
        rule: "R08",
        strategy: "verify_in_small_steps",
        title: "Verify in small steps",
        line: "- Work in small steps and run the relevant acceptance check after each step, so progress is visible early.",
        hypothesis: "earlier acceptance and fewer long stretches without observed progress",
    },
];

const MUST_NOT_CHANGE: &[&str] = &[
    "safety and security rules",
    "secrets and credentials handling",
    "permission and authorization boundaries",
    "privacy rules",
    "tests and acceptance checks",
    "the user's stated requirements",
];

fn already_has(text: &str, line: &str) -> bool {
    let n = |s: &str| {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    let want = n(line.trim_start_matches("- "));
    text.lines().any(|l| n(l.trim_start_matches("- ")) == want)
}

fn diff_of(text: &str, ops: &[PatchOp]) -> String {
    let mut out = vec!["--- original".to_owned(), "+++ proposed".to_owned()];
    for op in ops {
        match op {
            PatchOp::RemoveLine { line, text } => out.push(format!("@@ line {line} @@\n-{text}")),
            PatchOp::Append { lines } => {
                let n = text.lines().count();
                let mut hunk = format!("@@ after line {n} @@");
                if !text.contains(HEADING) {
                    hunk.push_str(&format!("\n+\n+{HEADING}"));
                }
                for l in lines {
                    hunk.push_str(&format!("\n+{l}"));
                }
                out.push(hunk);
            }
        }
    }
    out.join("\n")
}

fn finish(text: &str, mut p: StrategyPatch) -> StrategyPatch {
    p.diff = diff_of(text, &p.ops);
    let id_src = serde_json::json!({"t": p.target_sha256, "ops": p.ops}).to_string();
    p.patch_id = format!("{}-{}", p.strategy, &sha16(&id_src)[..8]);
    p
}

/// Candidate patches for one instruction file, from findings (any session
/// set) and the R07 audit of the file itself.
pub fn candidates(
    text: &str,
    findings: &[Finding],
    bytes_by_event: &HashMap<String, u64>,
) -> Vec<StrategyPatch> {
    let target = sha16(text);
    let mut out = Vec::new();
    for t in TEMPLATES {
        let fs: Vec<&Finding> = findings.iter().filter(|f| f.rule_id == t.rule).collect();
        if fs.is_empty() || already_has(text, t.line) {
            continue;
        }
        let redundant: BTreeSet<&String> = fs.iter().flat_map(|f| &f.redundant_event_ids).collect();
        let affected: u64 = redundant
            .iter()
            .filter_map(|e| bytes_by_event.get(*e))
            .map(|b| b.div_ceil(4))
            .sum();
        let added = estimate_tokens(t.line)
            + if text.contains(HEADING) {
                0
            } else {
                estimate_tokens(HEADING)
            };
        out.push(finish(
            text,
            StrategyPatch {
                patch_id: String::new(),
                strategy: t.strategy.into(),
                title: t.title.into(),
                target_sha256: target.clone(),
                ops: vec![PatchOp::Append { lines: vec![t.line.into()] }],
                diff: String::new(),
                rationale: format!(
                    "{} {} finding(s) in the analysed sessions ({} high confidence)",
                    fs.len(),
                    t.rule,
                    fs.iter().filter(|f| f.confidence_level == token_autopsy_analysis::diagnose::Level::High).count()
                ),
                rule_ids: vec![t.rule.into()],
                finding_ids: fs.iter().map(|f| f.finding_id.clone()).collect(),
                must_not_change: MUST_NOT_CHANGE.iter().map(|s| (*s).to_owned()).collect(),
                rollback: "apply writes a copy (or keeps FILE.token-autopsy-orig for --in-place); `optimize rollback` restores the original after checking nothing else changed".into(),
                hypothesis: format!("{} (to be tested with an Arena experiment)", t.hypothesis),
                estimated_affected_tokens: affected,
                instruction_token_delta: added as i64,
            },
        ));
    }
    // R07: remove exact duplicates, never protected lines.
    let audit = prompt::audit(text);
    let lines: Vec<&str> = text.lines().collect();
    let removable: Vec<usize> = audit
        .removable_lines
        .iter()
        .copied()
        .filter(|n| lines.get(n - 1).is_some_and(|l| !is_protected(l)))
        .collect();
    if !removable.is_empty() {
        let ops: Vec<PatchOp> = removable
            .iter()
            .map(|&n| PatchOp::RemoveLine {
                line: n,
                text: lines[n - 1].to_owned(),
            })
            .collect();
        let saved: usize = removable
            .iter()
            .map(|&n| estimate_tokens(lines[n - 1]))
            .sum();
        out.push(finish(
            text,
            StrategyPatch {
                patch_id: String::new(),
                strategy: "remove_exact_duplicates".into(),
                title: "Remove exact duplicate instruction lines".into(),
                target_sha256: target,
                ops,
                diff: String::new(),
                rationale: format!("{} exact duplicate line(s) found by the R07 audit (protected lines kept)", removable.len()),
                rule_ids: vec!["R07".into()],
                finding_ids: vec![],
                must_not_change: MUST_NOT_CHANGE.iter().map(|s| (*s).to_owned()).collect(),
                rollback: "apply writes a copy (or keeps FILE.token-autopsy-orig for --in-place); `optimize rollback` restores the original".into(),
                hypothesis: "a shorter instruction file with the same rules (an exact duplicate carries no extra rule)".into(),
                estimated_affected_tokens: 0,
                instruction_token_delta: -(saved as i64),
            },
        ));
    }
    out
}

/// Checks a patch against the current file: same original, no protected
/// line removed, removed lines still match, no weakening text.
pub fn validate(text: &str, p: &StrategyPatch) -> Result<(), String> {
    if sha16(text) != p.target_sha256 {
        return Err("the file changed since the patch was planned; plan again".into());
    }
    let lines: Vec<&str> = text.lines().collect();
    let mut seen_remove = BTreeSet::new();
    for op in &p.ops {
        match op {
            PatchOp::RemoveLine { line, text: want } => {
                let got = lines.get(line.wrapping_sub(1)).ok_or("line out of range")?;
                if got != want {
                    return Err(format!("line {line} no longer matches"));
                }
                if is_protected(got) {
                    return Err(format!(
                        "line {line} is a protected rule and cannot be removed"
                    ));
                }
                if !seen_remove.insert(*line) {
                    return Err(format!("line {line} is removed twice"));
                }
                // Only exact duplicates may be removed: an identical line must stay.
                let keeps_copy = lines.iter().enumerate().any(|(i, l)| {
                    i + 1 != *line
                        && l.trim() == got.trim()
                        && !p.ops.contains(&PatchOp::RemoveLine {
                            line: i + 1,
                            text: (*l).to_owned(),
                        })
                });
                if !keeps_copy {
                    return Err(format!(
                        "line {line} is not an exact duplicate; removing it could lose a rule"
                    ));
                }
            }
            PatchOp::Append { lines: add } => {
                for l in add {
                    let low = l.to_lowercase();
                    if let Some(w) = WEAKENING.iter().find(|w| low.contains(*w)) {
                        return Err(format!("patch text would weaken a protected rule ({w:?})"));
                    }
                    if l.contains('\n') || l.len() > 400 {
                        return Err(
                            "each appended line must be one line of at most 400 bytes".into()
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

/// Applies a validated patch and returns the new text (the input is not modified).
pub fn apply(text: &str, p: &StrategyPatch) -> Result<String, String> {
    validate(text, p)?;
    apply_unchecked(text, &p.ops)
}

fn apply_unchecked(text: &str, ops: &[PatchOp]) -> Result<String, String> {
    let remove: BTreeSet<usize> = ops
        .iter()
        .filter_map(|o| match o {
            PatchOp::RemoveLine { line, .. } => Some(*line),
            _ => None,
        })
        .collect();
    let mut out: Vec<String> = text
        .lines()
        .enumerate()
        .filter(|(i, _)| !remove.contains(&(i + 1)))
        .map(|(_, l)| l.to_owned())
        .collect();
    let appended: Vec<&String> = ops
        .iter()
        .flat_map(|o| match o {
            PatchOp::Append { lines } => lines.iter().collect::<Vec<_>>(),
            _ => vec![],
        })
        .collect();
    if !appended.is_empty() {
        if !out.iter().any(|l| l == HEADING) {
            out.push(String::new());
            out.push(HEADING.to_owned());
        }
        // Insert at the end of the Token Autopsy section.
        let start = out.iter().position(|l| l == HEADING).expect("present");
        let end = out[start + 1..]
            .iter()
            .position(|l| l.starts_with("## ") || l.starts_with("# "))
            .map_or(out.len(), |p| start + 1 + p);
        for (k, l) in appended.into_iter().enumerate() {
            out.insert(end + k, l.clone());
        }
    }
    let mut s = out.join("\n");
    if text.ends_with('\n') {
        s.push('\n');
    }
    Ok(s)
}

/// A combination of candidate patches with its estimates.
#[derive(Debug, Clone, Serialize)]
pub struct Combo {
    pub patch_ids: Vec<String>,
    pub estimated_affected_tokens: u64,
    pub instruction_token_delta: i64,
    pub pareto: bool,
}

/// Constrained grid search: every combination of at most `max_k` patches
/// (k ≤ 3, at most 64 candidates), ranked by the Pareto front of
/// (maximize estimated affected context, minimize added instruction size).
pub fn search(cands: &[StrategyPatch], max_k: usize) -> Vec<Combo> {
    let n = cands.len().min(64);
    let max_k = max_k.clamp(1, 3);
    let mut combos = Vec::new();
    let mut idx = Vec::new();
    fn rec(start: usize, n: usize, k: usize, idx: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        if !idx.is_empty() {
            out.push(idx.clone());
        }
        if idx.len() == k {
            return;
        }
        for i in start..n {
            idx.push(i);
            rec(i + 1, n, k, idx, out);
            idx.pop();
        }
    }
    let mut sets = Vec::new();
    rec(0, n, max_k, &mut idx, &mut sets);
    for s in sets {
        combos.push(Combo {
            patch_ids: s.iter().map(|&i| cands[i].patch_id.clone()).collect(),
            // Findings of different rules can share redundant events; the sum
            // is an upper estimate and is labelled as such by callers.
            estimated_affected_tokens: s.iter().map(|&i| cands[i].estimated_affected_tokens).sum(),
            instruction_token_delta: s.iter().map(|&i| cands[i].instruction_token_delta).sum(),
            pareto: false,
        });
    }
    let dominated = |a: &Combo, b: &Combo| {
        b.estimated_affected_tokens >= a.estimated_affected_tokens
            && b.instruction_token_delta <= a.instruction_token_delta
            && (b.estimated_affected_tokens > a.estimated_affected_tokens
                || b.instruction_token_delta < a.instruction_token_delta)
    };
    let flags: Vec<bool> = combos
        .iter()
        .map(|a| !combos.iter().any(|b| dominated(a, b)))
        .collect();
    for (c, f) in combos.iter_mut().zip(flags) {
        c.pareto = f;
    }
    combos.sort_by(|a, b| {
        b.pareto
            .cmp(&a.pareto)
            .then(
                b.estimated_affected_tokens
                    .cmp(&a.estimated_affected_tokens),
            )
            .then(a.instruction_token_delta.cmp(&b.instruction_token_delta))
            .then(a.patch_ids.len().cmp(&b.patch_ids.len()))
    });
    combos
}

/// Merges several patches for the same file into one (ops concatenated).
pub fn combine(text: &str, ps: &[&StrategyPatch]) -> Result<StrategyPatch, String> {
    let first = ps.first().ok_or("no patch")?;
    if ps.iter().any(|p| p.target_sha256 != first.target_sha256) {
        return Err("patches are for different file versions".into());
    }
    let mut p = StrategyPatch {
        patch_id: String::new(),
        strategy: ps
            .iter()
            .map(|p| p.strategy.as_str())
            .collect::<Vec<_>>()
            .join("+"),
        title: ps
            .iter()
            .map(|p| p.title.as_str())
            .collect::<Vec<_>>()
            .join("; "),
        target_sha256: first.target_sha256.clone(),
        ops: ps.iter().flat_map(|p| p.ops.clone()).collect(),
        diff: String::new(),
        rationale: ps
            .iter()
            .map(|p| p.rationale.as_str())
            .collect::<Vec<_>>()
            .join("; "),
        rule_ids: ps.iter().flat_map(|p| p.rule_ids.clone()).collect(),
        finding_ids: ps.iter().flat_map(|p| p.finding_ids.clone()).collect(),
        must_not_change: first.must_not_change.clone(),
        rollback: first.rollback.clone(),
        hypothesis: ps
            .iter()
            .map(|p| p.hypothesis.as_str())
            .collect::<Vec<_>>()
            .join("; "),
        estimated_affected_tokens: ps.iter().map(|p| p.estimated_affected_tokens).sum(),
        instruction_token_delta: ps.iter().map(|p| p.instruction_token_delta).sum(),
    };
    p = finish(text, p);
    validate(text, &p)?;
    Ok(p)
}

// ---------------- measured Pareto over experiment arms ----------------

/// One evaluated arm (from stored Arena runs).
#[derive(Debug, Clone, Serialize)]
pub struct ArmPoint {
    pub batch_id: String,
    pub arm_id: String,
    pub runner: String,
    pub runs: usize,
    pub success_rate: Option<f64>,
    pub median_tokens: Option<f64>,
    pub median_wall_ms: Option<f64>,
    pub median_cost_usd: Option<f64>,
    pub pareto: bool,
}

/// Pareto front over measured arms: maximize success rate, minimize median
/// tokens and wall time (cost when every point has it). Unknown values
/// never dominate.
pub fn pareto_arms(points: &mut [ArmPoint]) {
    let use_cost = points.iter().all(|p| p.median_cost_usd.is_some());
    let better_eq = |b: Option<f64>, a: Option<f64>, higher: bool| match (b, a) {
        (Some(b), Some(a)) => {
            if higher {
                b >= a
            } else {
                b <= a
            }
        }
        (Some(_), None) => true,
        (None, None) => true,
        (None, Some(_)) => false,
    };
    let strictly = |b: Option<f64>, a: Option<f64>, higher: bool| match (b, a) {
        (Some(b), Some(a)) => {
            if higher {
                b > a
            } else {
                b < a
            }
        }
        (Some(_), None) => true,
        _ => false,
    };
    let dims = |p: &ArmPoint| {
        let mut v = vec![
            (p.success_rate, true),
            (p.median_tokens, false),
            (p.median_wall_ms, false),
        ];
        if use_cost {
            v.push((p.median_cost_usd, false));
        }
        v
    };
    let flags: Vec<bool> = points
        .iter()
        .map(|a| {
            !points.iter().any(|b| {
                let (da, db) = (dims(a), dims(b));
                da.iter()
                    .zip(&db)
                    .all(|((x, h), (y, _))| better_eq(*y, *x, *h))
                    && da
                        .iter()
                        .zip(&db)
                        .any(|((x, h), (y, _))| strictly(*y, *x, *h))
            })
        })
        .collect();
    for (p, f) in points.iter_mut().zip(flags) {
        p.pareto = f;
    }
}

/// Measured Pareto front over the arms of stored batches.
pub fn pareto_points(store: &Store, batches: &[String]) -> Result<Vec<ArmPoint>, String> {
    use crate::compare::arm_stats;
    use crate::record::load_batch;
    let ids: Vec<String> = if batches.is_empty() {
        store
            .batches()
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|b| b.batch_id)
            .collect()
    } else {
        batches.to_vec()
    };
    let mut pts = Vec::new();
    for id in ids {
        let b = load_batch(store, &id)?;
        for a in &b.manifest.arms {
            let runs: Vec<_> = b.runs.iter().filter(|r| r.arm_id == a.arm_id).collect();
            let s = arm_stats(&a.arm_id, &runs);
            pts.push(ArmPoint {
                batch_id: b.batch_id.clone(),
                arm_id: a.arm_id.clone(),
                runner: b.runner.clone(),
                runs: s.runs,
                success_rate: s.success_rate,
                median_tokens: s.tokens_total.median,
                median_wall_ms: s.wall_ms.median,
                median_cost_usd: s.cost_usd.median,
                pareto: false,
            });
        }
    }
    pareto_arms(&mut pts);
    Ok(pts)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = "# Rules\n- Use small commits for every change.\n- Never commit secrets or credentials.\n- Use small commits for every change.\n- Never commit secrets or credentials.\n";

    #[test]
    fn duplicates_are_removed_but_protected_lines_kept() {
        let c = candidates(DOC, &[], &HashMap::new());
        assert_eq!(c.len(), 1);
        let p = &c[0];
        assert_eq!(p.strategy, "remove_exact_duplicates");
        assert_eq!(
            p.ops,
            vec![PatchOp::RemoveLine {
                line: 4,
                text: "- Use small commits for every change.".into()
            }]
        );
        let out = apply(DOC, p).unwrap();
        assert_eq!(
            out.matches("Never commit secrets").count(),
            2,
            "safety duplicate kept"
        );
        assert_eq!(out.matches("small commits").count(), 1);
        assert!(p.instruction_token_delta < 0);
    }

    #[test]
    fn validation_refuses_unsafe_or_stale_patches() {
        let p = candidates(DOC, &[], &HashMap::new()).remove(0);
        // Stale file.
        assert!(validate(&DOC.replace("Rules", "Rulez"), &p).is_err());
        // Removing a protected line.
        let mut bad = p.clone();
        bad.ops = vec![PatchOp::RemoveLine {
            line: 3,
            text: "- Never commit secrets or credentials.".into(),
        }];
        assert!(validate(DOC, &bad).unwrap_err().contains("protected"));
        // Removing a unique line (not a duplicate).
        let doc2 = "# R\n- Prefer short functions in new code.\n";
        let mut uniq = candidates(doc2, &[], &HashMap::new())
            .into_iter()
            .next()
            .unwrap_or(p.clone());
        uniq.target_sha256 = sha16(doc2);
        uniq.ops = vec![PatchOp::RemoveLine {
            line: 2,
            text: "- Prefer short functions in new code.".into(),
        }];
        assert!(
            validate(doc2, &uniq)
                .unwrap_err()
                .contains("not an exact duplicate")
        );
        // Weakening text.
        let mut weak = p.clone();
        weak.ops = vec![PatchOp::Append {
            lines: vec!["- You may skip tests when in a hurry.".into()],
        }];
        assert!(validate(DOC, &weak).unwrap_err().contains("weaken"));
    }

    #[test]
    fn append_goes_under_one_heading_and_is_idempotent_in_planning() {
        let p = StrategyPatch {
            patch_id: String::new(),
            strategy: "read_once".into(),
            title: String::new(),
            target_sha256: sha16(DOC),
            ops: vec![PatchOp::Append {
                lines: vec![TEMPLATES[0].line.into()],
            }],
            diff: String::new(),
            rationale: String::new(),
            rule_ids: vec![],
            finding_ids: vec![],
            must_not_change: vec![],
            rollback: String::new(),
            hypothesis: String::new(),
            estimated_affected_tokens: 0,
            instruction_token_delta: 0,
        };
        let once = apply(DOC, &p).unwrap();
        assert!(once.ends_with(&format!("{HEADING}\n{}\n", TEMPLATES[0].line)));
        assert!(DOC.lines().all(|l| once.contains(l)), "nothing removed");
        assert!(
            already_has(&once, TEMPLATES[0].line),
            "a second plan would skip it"
        );
    }

    #[test]
    fn search_marks_the_pareto_front() {
        let mk = |id: &str, a: u64, d: i64| StrategyPatch {
            patch_id: id.into(),
            strategy: id.into(),
            title: String::new(),
            target_sha256: "x".into(),
            ops: vec![],
            diff: String::new(),
            rationale: String::new(),
            rule_ids: vec![],
            finding_ids: vec![],
            must_not_change: vec![],
            rollback: String::new(),
            hypothesis: String::new(),
            estimated_affected_tokens: a,
            instruction_token_delta: d,
        };
        let cands = [
            mk("big", 1000, 30),
            mk("small", 100, 30),
            mk("dedup", 0, -20),
        ];
        let combos = search(&cands, 2);
        assert_eq!(combos.len(), 6, "3 singles + 3 pairs");
        let front: Vec<Vec<String>> = combos
            .iter()
            .filter(|c| c.pareto)
            .map(|c| c.patch_ids.clone())
            .collect();
        assert!(front.contains(&vec!["big".to_owned(), "dedup".to_owned()]));
        assert!(front.contains(&vec!["dedup".to_owned()]));
        assert!(
            !front.contains(&vec!["small".to_owned()]),
            "dominated by big"
        );
    }

    #[test]
    fn arm_pareto_never_lets_unknown_dominate() {
        let p = |arm: &str, s: Option<f64>, t: Option<f64>| ArmPoint {
            batch_id: "b".into(),
            arm_id: arm.into(),
            runner: "replay".into(),
            runs: 10,
            success_rate: s,
            median_tokens: t,
            median_wall_ms: Some(1.0),
            median_cost_usd: None,
            pareto: false,
        };
        let mut pts = vec![
            p("A", Some(0.8), Some(300.0)),
            p("B", Some(0.9), Some(100.0)),
            p("C", None, Some(50.0)),
        ];
        pareto_arms(&mut pts);
        assert!(!pts[0].pareto, "A is dominated by B");
        assert!(pts[1].pareto);
        assert!(
            pts[2].pareto,
            "C has fewer tokens; its unknown success rate cannot be beaten or beat others"
        );
    }
}
