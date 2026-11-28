//! Dependency license audit (AGENTS.md §8: "licenses"). `token-autopsy-bench
//! --licenses` writes `docs/release/THIRD_PARTY_LICENSES.{json,md}` from
//! `cargo metadata` and `pnpm licenses list --prod`; a test checks that the
//! committed list covers every package in `Cargo.lock` and that every
//! license expression is satisfiable with the allowlist below.

/// Licenses compatible with distributing Token Autopsy under Apache-2.0.
/// MPL-2.0 is file-level copyleft: fine for unmodified dependencies.
pub const ALLOWED: &[&str] = &[
    "MIT",
    "MIT-0",
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "Zlib",
    "Unicode-3.0",
    "Unicode-DFS-2016",
    "BSL-1.0",
    "Unlicense",
    "CC0-1.0",
    "0BSD",
    "MPL-2.0",
];

#[derive(Debug, PartialEq)]
enum Tok {
    Id(String),
    And,
    Or,
    With,
    Open,
    Close,
}

fn lex(expr: &str) -> Vec<Tok> {
    let spaced = expr
        .replace('/', " OR ")
        .replace('(', " ( ")
        .replace(')', " ) ");
    spaced
        .split_whitespace()
        .map(|w| match w {
            "AND" => Tok::And,
            "OR" => Tok::Or,
            "WITH" => Tok::With,
            "(" => Tok::Open,
            ")" => Tok::Close,
            x => Tok::Id(x.to_owned()),
        })
        .collect()
}

/// expr := and ("OR" and)* ; and := atom ("AND" atom)* ;
/// atom := "(" expr ")" | ID ["WITH" ID]
fn parse_or(t: &[Tok], i: &mut usize) -> Option<bool> {
    let mut v = parse_and(t, i)?;
    while t.get(*i) == Some(&Tok::Or) {
        *i += 1;
        let r = parse_and(t, i)?;
        v = v || r;
    }
    Some(v)
}

fn parse_and(t: &[Tok], i: &mut usize) -> Option<bool> {
    let mut v = parse_atom(t, i)?;
    while t.get(*i) == Some(&Tok::And) {
        *i += 1;
        let r = parse_atom(t, i)?;
        v = v && r;
    }
    Some(v)
}

fn parse_atom(t: &[Tok], i: &mut usize) -> Option<bool> {
    match t.get(*i)? {
        Tok::Open => {
            *i += 1;
            let v = parse_or(t, i)?;
            if t.get(*i) != Some(&Tok::Close) {
                return None;
            }
            *i += 1;
            Some(v)
        }
        Tok::Id(id) => {
            *i += 1;
            // An exception (e.g. LLVM-exception) only adds permissions.
            if t.get(*i) == Some(&Tok::With) {
                *i += 1;
                matches!(t.get(*i), Some(Tok::Id(_))).then_some(())?;
                *i += 1;
            }
            Some(ALLOWED.contains(&id.as_str()))
        }
        _ => None,
    }
}

/// True when the SPDX expression can be satisfied with allowed licenses.
/// Unparseable or missing expressions are not allowed.
pub fn allowed(expr: &str) -> bool {
    let t = lex(expr);
    let mut i = 0;
    parse_or(&t, &mut i).unwrap_or(false) && i == t.len()
}

/// External packages in a Cargo.lock: (name, version).
pub fn lock_packages(lock: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for block in lock.split("[[package]]").skip(1) {
        let field = |k: &str| {
            block.lines().find_map(|l| {
                l.trim()
                    .strip_prefix(&format!("{k} = \""))
                    .and_then(|r| r.strip_suffix('"'))
                    .map(str::to_owned)
            })
        };
        if let (Some(n), Some(v), Some(_)) = (field("name"), field("version"), field("source")) {
            out.push((n, v));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spdx_expressions() {
        assert!(allowed("MIT"));
        assert!(allowed("MIT OR Apache-2.0"));
        assert!(allowed("MIT/Apache-2.0"));
        assert!(allowed("(MIT OR Apache-2.0) AND Unicode-3.0"));
        assert!(allowed(
            "Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT"
        ));
        assert!(allowed("MIT OR Apache-2.0 OR LGPL-2.1-or-later"));
        assert!(!allowed("GPL-3.0-only"));
        assert!(!allowed("MIT AND GPL-3.0-only"));
        assert!(!allowed(""));
        assert!(!allowed("(MIT"));
    }

    #[test]
    fn lock_parsing_skips_workspace_members() {
        let lock = "[[package]]\nname = \"a\"\nversion = \"1.0.0\"\nsource = \"registry+x\"\n\n[[package]]\nname = \"own\"\nversion = \"0.0.1\"\n";
        assert_eq!(
            lock_packages(lock),
            vec![("a".to_owned(), "1.0.0".to_owned())]
        );
    }
}
