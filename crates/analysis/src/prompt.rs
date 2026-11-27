//! R07 instruction burden: read-only audit of an instruction file such as
//! AGENTS.md or CLAUDE.md (AGENTS.md §3 Prompt Doctor, §6.3 R07).
//!
//! It reports size, per-section size, exact duplicates, near duplicates and
//! *candidate* conflicts (opposite polarity about the same thing). Everything
//! is a candidate for a human: no external model is used, and the file is
//! never modified. The only proposed edit removes exact duplicate lines,
//! which cannot lose a rule.

use std::collections::{BTreeMap, HashSet};

use serde::Serialize;

pub const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_ITEMS: usize = 3000;

#[derive(Debug, Clone, Serialize)]
pub struct Section {
    pub heading: String,
    pub line: usize,
    pub lines: usize,
    pub estimated_tokens: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Issue {
    pub kind: &'static str,
    /// 1-based line numbers involved.
    pub lines: Vec<usize>,
    pub excerpt: Vec<String>,
    pub similarity: Option<f64>,
    pub confidence_level: &'static str,
    pub counterevidence: Vec<String>,
    pub recommendation: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct Audit {
    pub bytes: usize,
    pub lines: usize,
    pub words: usize,
    /// Rough: ASCII characters / 4 + other characters. Not a tokenizer.
    pub estimated_tokens: usize,
    pub sections: Vec<Section>,
    pub issues: Vec<Issue>,
    /// Lines a compaction would remove (exact duplicates after the first).
    pub removable_lines: Vec<usize>,
    pub removable_estimated_tokens: usize,
    pub limitations: Vec<&'static str>,
}

pub fn estimate_tokens(s: &str) -> usize {
    let (mut ascii, mut other) = (0usize, 0usize);
    for c in s.chars() {
        if c.is_ascii() {
            ascii += 1;
        } else if !c.is_whitespace() {
            other += 1;
        }
    }
    ascii.div_ceil(4) + other
}

fn norm(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Strips list markers, numbering and emphasis so the content is compared.
fn content(line: &str) -> String {
    let t = line.trim();
    let t = t.trim_start_matches(['-', '*', '+', '>', '#']).trim_start();
    let t = t
        .trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == ')')
        .trim_start();
    norm(&t.replace(['*', '`', '_'], ""))
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3400..=0x9FFF | 0xF900..=0xFAFF | 0x3040..=0x30FF | 0xAC00..=0xD7AF)
}

/// Words for Latin text and character bigrams for CJK runs. Unigrams keep
/// small rewordings ("every" → "each") close; word n-grams would not.
fn shingles(s: &str) -> HashSet<String> {
    let mut out: HashSet<String> = s
        .split(|c: char| !c.is_alphanumeric() || is_cjk(c))
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect();
    let cjk: Vec<char> = s.chars().filter(|c| is_cjk(*c)).collect();
    for w in cjk.windows(2) {
        out.insert(w.iter().collect());
    }
    out
}

fn jaccard(a: &HashSet<String>, b: &HashSet<String>) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let inter = a.intersection(b).count() as f64;
    inter / a.union(b).count() as f64
}

const NEG: &[&str] = &[
    "never",
    "do not",
    "don't",
    "must not",
    "mustn't",
    "avoid",
    "forbidden",
    "禁止",
    "不得",
    "不要",
    "不可",
    "勿",
    "不能",
    "嚴禁",
];
const POS: &[&str] = &[
    "always",
    "must",
    "should",
    "required",
    "必須",
    "務必",
    "一定要",
    "應該",
    "需要",
];
const SAFETY: &[&str] = &[
    "security",
    "secret",
    "password",
    "credential",
    "privacy",
    "permission",
    "authoriz",
    "safety",
    "token",
    "安全",
    "隱私",
    "授權",
    "秘密",
    "憑證",
    "密碼",
    "權限",
];

fn polarity(s: &str) -> Option<bool> {
    let neg = NEG.iter().any(|w| s.contains(w));
    if neg {
        return Some(false);
    }
    POS.iter().any(|w| s.contains(w)).then_some(true)
}

fn strip_polarity(s: &str) -> String {
    let mut t = s.to_owned();
    for w in NEG.iter().chain(POS) {
        t = t.replace(w, " ");
    }
    norm(&t)
}

fn is_safety(s: &str) -> bool {
    SAFETY.iter().any(|w| s.contains(w))
}

/// Lines that carry no rule: blank, fences, table rules, very short lines.
fn ignorable(raw: &str, c: &str) -> bool {
    let t = raw.trim();
    t.is_empty()
        || t.starts_with("```")
        || t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
        || c.chars().count() < 12
}

pub fn audit(text: &str) -> Audit {
    let lines: Vec<&str> = text.lines().collect();
    // Sections by markdown heading.
    let mut sections = Vec::new();
    let mut cur: Option<(String, usize, usize)> = None; // heading, start line, token count
    let mut lines_in = 0usize;
    let mut in_fence = false;
    for (i, l) in lines.iter().enumerate() {
        if l.trim_start().starts_with("```") {
            in_fence = !in_fence;
        }
        if !in_fence && l.starts_with('#') {
            if let Some((h, start, tok)) = cur.take() {
                sections.push(Section {
                    heading: h,
                    line: start,
                    lines: lines_in,
                    estimated_tokens: tok,
                });
            }
            cur = Some((
                l.trim_start_matches('#').trim().chars().take(120).collect(),
                i + 1,
                0,
            ));
            lines_in = 0;
        }
        lines_in += 1;
        if let Some((_, _, tok)) = cur.as_mut() {
            *tok += estimate_tokens(l);
        }
    }
    if let Some((h, start, tok)) = cur {
        sections.push(Section {
            heading: h,
            line: start,
            lines: lines_in,
            estimated_tokens: tok,
        });
    }

    // Candidate rule items (outside code fences).
    let mut items: Vec<(usize, String, &str)> = Vec::new();
    let mut fence = false;
    for (i, l) in lines.iter().enumerate() {
        if l.trim_start().starts_with("```") {
            fence = !fence;
            continue;
        }
        if fence {
            continue;
        }
        let c = content(l);
        if !ignorable(l, &c) && items.len() < MAX_ITEMS {
            items.push((i + 1, c, l));
        }
    }

    let mut issues = Vec::new();
    // Exact duplicates.
    let mut groups: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (ln, c, _) in &items {
        groups.entry(c.as_str()).or_default().push(*ln);
    }
    let mut removable = Vec::new();
    let mut removable_tokens = 0;
    for (c, lns) in &groups {
        if lns.len() < 2 {
            continue;
        }
        let safety = is_safety(c);
        removable.extend(lns[1..].iter().copied());
        removable_tokens += estimate_tokens(c) * (lns.len() - 1);
        issues.push(Issue {
            kind: "exact_duplicate",
            lines: lns.clone(),
            excerpt: vec![c.chars().take(160).collect()],
            similarity: Some(1.0),
            confidence_level: if safety { "low" } else { "high" },
            counterevidence: if safety {
                vec!["looks like a safety rule; repeating it may be intentional".into()]
            } else {
                vec![]
            },
            recommendation: "keep one copy, unless the repetition is deliberate emphasis",
        });
    }
    removable.sort_unstable();

    // Near duplicates and conflict candidates (pairwise, bounded by MAX_ITEMS).
    let sh: Vec<HashSet<String>> = items.iter().map(|(_, c, _)| shingles(c)).collect();
    let stripped: Vec<HashSet<String>> = items
        .iter()
        .map(|(_, c, _)| shingles(&strip_polarity(c)))
        .collect();
    let pol: Vec<Option<bool>> = items.iter().map(|(_, c, _)| polarity(c)).collect();
    for i in 0..items.len() {
        for j in i + 1..items.len() {
            let (a, b) = (&items[i], &items[j]);
            // Length floor in estimated tokens, so dense CJK lines are not skipped.
            if a.1 == b.1 || estimate_tokens(&a.1) < 6 || estimate_tokens(&b.1) < 6 {
                continue;
            }
            let sim = jaccard(&sh[i], &sh[j]);
            if sim >= 0.7 && pol[i] == pol[j] {
                issues.push(Issue {
                    kind: "near_duplicate",
                    lines: vec![a.0, b.0],
                    excerpt: vec![
                        a.1.chars().take(160).collect(),
                        b.1.chars().take(160).collect(),
                    ],
                    similarity: Some((sim * 100.0).round() / 100.0),
                    confidence_level: "medium",
                    counterevidence: if is_safety(&a.1) {
                        vec!["looks like a safety rule; repetition may be intentional".into()]
                    } else {
                        vec![]
                    },
                    recommendation: "merge into one rule if they say the same thing",
                });
            } else if let (Some(p), Some(q)) = (pol[i], pol[j])
                && p != q
            {
                let s2 = jaccard(&stripped[i], &stripped[j]);
                if s2 >= 0.5 {
                    issues.push(Issue {
                        kind: "conflict_candidate",
                        lines: vec![a.0, b.0],
                        excerpt: vec![a.1.chars().take(160).collect(), b.1.chars().take(160).collect()],
                        similarity: Some((s2 * 100.0).round() / 100.0),
                        confidence_level: "low",
                        counterevidence: vec!["may apply to different scopes or conditions; wording match only".into()],
                        recommendation: "check whether both can hold; if not, state which one wins and when",
                    });
                }
            }
        }
    }
    // Very large sections are worth a look (they cost context on every turn).
    let total = estimate_tokens(text);
    for s in &sections {
        if total > 2000 && s.estimated_tokens * 4 > total {
            issues.push(Issue {
                kind: "large_section",
                lines: vec![s.line],
                excerpt: vec![s.heading.clone()],
                similarity: None,
                confidence_level: "low",
                counterevidence: vec!["size alone is not a problem if the section is needed on most turns".into()],
                recommendation: "consider moving rarely needed detail to a separate file read on demand",
            });
        }
    }
    Audit {
        bytes: text.len(),
        lines: lines.len(),
        words: text.split_whitespace().count(),
        estimated_tokens: total,
        sections,
        issues,
        removable_lines: removable,
        removable_estimated_tokens: removable_tokens,
        limitations: vec![
            "Token counts are a rough estimate, not a tokenizer.",
            "Conflicts are found by wording only; meaning is not understood. Every conflict is a candidate.",
            "Only exact duplicate lines are proposed for removal; nothing is changed automatically.",
        ],
    }
}

/// The file with the removable lines dropped (for preview only).
pub fn compacted(text: &str, removable: &[usize]) -> String {
    let drop: HashSet<usize> = removable.iter().copied().collect();
    let mut out: Vec<&str> = Vec::new();
    for (i, l) in text.lines().enumerate() {
        if !drop.contains(&(i + 1)) {
            out.push(l);
        }
    }
    out.join("\n") + if text.ends_with('\n') { "\n" } else { "" }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = "# Rules\n\
- Always run the tests before committing changes.\n\
- Keep functions small and focused on one thing.\n\
- Always run the tests before committing changes.\n\
- Never commit secrets or credentials to the repository.\n\
- Never commit secrets or credentials to the repository.\n\
## Style\n\
- Use descriptive names for every variable you introduce.\n\
- Use descriptive names for each variable that you introduce.\n\
- Always push directly to the main branch after review.\n\
- Never push directly to the main branch after review.\n\
```\n\
- Always run the tests before committing changes.\n\
```\n\
## 中文\n\
- 提交前必須執行全部測試並確認通過。\n\
- 提交前不得執行全部測試並確認通過。\n";

    #[test]
    fn finds_duplicates_near_duplicates_and_conflicts() {
        let a = audit(DOC);
        let kinds = |k: &str| a.issues.iter().filter(|i| i.kind == k).collect::<Vec<_>>();
        let exact = kinds("exact_duplicate");
        assert_eq!(exact.len(), 2);
        // The duplicate inside the code fence is ignored.
        assert!(exact.iter().any(|i| i.lines == vec![2, 4]));
        // A repeated safety rule gets low confidence, not high.
        let safety = exact.iter().find(|i| i.lines == vec![5, 6]).unwrap();
        assert_eq!(safety.confidence_level, "low");
        assert_eq!(kinds("near_duplicate").len(), 1);
        assert_eq!(kinds("near_duplicate")[0].lines, vec![8, 9]);
        let conflicts = kinds("conflict_candidate");
        assert!(
            conflicts.iter().any(|i| i.lines == vec![10, 11]),
            "{conflicts:?}"
        );
        assert!(
            conflicts.iter().any(|i| i.lines == vec![16, 17]),
            "CJK: {conflicts:?}"
        );
        assert!(conflicts.iter().all(|i| i.confidence_level == "low"));
        assert_eq!(a.removable_lines, vec![4, 6]);
        assert_eq!(a.sections.len(), 3);
    }

    #[test]
    fn compaction_only_removes_exact_duplicates() {
        let a = audit(DOC);
        let c = compacted(DOC, &a.removable_lines);
        assert_eq!(c.lines().count(), DOC.lines().count() - 2);
        // Every distinct rule is still present.
        for l in DOC.lines() {
            assert!(c.contains(l.trim()), "lost: {l}");
        }
    }

    #[test]
    fn clean_file_has_no_issues() {
        let a = audit(
            "# A\n- Write tests for every bug you fix in this project.\n- Prefer small pull requests that are easy to review.\n",
        );
        assert!(a.issues.is_empty(), "{:?}", a.issues);
        assert!(a.removable_lines.is_empty());
    }

    #[test]
    fn token_estimate_handles_cjk() {
        assert_eq!(estimate_tokens("abcd"), 1);
        assert_eq!(estimate_tokens("測試"), 2);
    }
}
