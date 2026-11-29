//! Salted, de-identified fingerprints of tool targets, results and errors
//! (AGENTS.md §6.2, §8).
//!
//! Only the salted digest is stored, never the text. The salt is random
//! per database, so fingerprints can be compared only inside one local
//! database and cannot be matched against a dictionary of known paths or
//! commands. Normalization keeps what changes meaning (arguments, exit
//! codes, error codes, file names) and drops what does not (whitespace,
//! timings, absolute directories).

use std::sync::OnceLock;

use regex::Regex;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

/// `sha256(salt ‖ 0 ‖ kind ‖ 0 ‖ part ‖ 0 …)`, first 16 bytes as hex.
pub fn fp(salt: &str, kind: &str, parts: &[&str]) -> String {
    let mut h = Sha256::new();
    h.update(salt.as_bytes());
    h.update([0]);
    h.update(kind.as_bytes());
    for p in parts {
        h.update([0]);
        h.update(p.as_bytes());
    }
    h.finalize()
        .iter()
        .take(16)
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Separators unified, duplicate slashes collapsed, Windows drive paths
/// lower-cased (they are case-insensitive).
pub fn norm_path(p: &str) -> String {
    let mut s = p.trim().replace('\\', "/");
    while s.contains("//") {
        s = s.replace("//", "/");
    }
    let b = s.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        s = s.to_lowercase();
    }
    s.trim_end_matches('/').to_owned()
}

pub fn norm_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Coarse kind of a shell command, from well-known tool names only:
/// `test`, `build`, `lint`, `install`, `vcs` or `other`. Chained commands
/// (`cd x && cargo test`) take the highest kind in that order.
pub fn cmd_kind(cmd: &str) -> &'static str {
    let lower = cmd
        .to_ascii_lowercase()
        .replace(['&', ';', '|', '(', ')'], " ");
    let words: Vec<&str> = lower.split_whitespace().collect();
    // A pattern matches as a run of whole words.
    let has = |pats: &[&str]| {
        pats.iter().any(|p| {
            let pw: Vec<&str> = p.split(' ').collect();
            words.windows(pw.len()).any(|w| w == pw.as_slice())
        })
    };
    const TEST: &[&str] = &[
        "cargo test",
        "cargo nextest",
        "pytest",
        "npm test",
        "npm run test",
        "pnpm test",
        "pnpm run test",
        "yarn test",
        "jest",
        "vitest",
        "go test",
        "mvn test",
        "gradle test",
        "dotnet test",
        "playwright test",
        "rspec",
        "ctest",
        "phpunit",
        "mix test",
        "tox",
        "pnpm e2e",
        "npm run e2e",
    ];
    const BUILD: &[&str] = &[
        "cargo build",
        "cargo check",
        "npm run build",
        "pnpm build",
        "pnpm run build",
        "yarn build",
        "make",
        "tsc",
        "go build",
        "dotnet build",
        "mvn package",
        "gradle build",
        "vite build",
        "cmake",
        "ninja",
    ];
    const LINT: &[&str] = &[
        "cargo clippy",
        "cargo fmt",
        "eslint",
        "pnpm lint",
        "npm run lint",
        "ruff",
        "flake8",
        "black",
        "prettier",
        "mypy",
        "golangci-lint",
        "rubocop",
        "pnpm typecheck",
        "npm run typecheck",
    ];
    const INSTALL: &[&str] = &[
        "npm install",
        "npm ci",
        "pnpm install",
        "yarn install",
        "pip install",
        "cargo add",
        "cargo install",
        "go get",
        "brew install",
        "apt-get install",
        "uv pip install",
        "poetry install",
    ];
    if has(TEST) {
        "test"
    } else if has(BUILD) {
        "build"
    } else if has(LINT) {
        "lint"
    } else if has(INSTALL) {
        "install"
    } else if has(&["git"]) {
        "vcs"
    } else {
        "other"
    }
}

/// Coarse tool class used by the rules.
pub fn tool_class(name: &str) -> &'static str {
    match name {
        "Read" | "NotebookRead" | "read_file" => "read",
        "Grep" | "Glob" | "LS" | "WebSearch" | "ToolSearch" | "grep" | "search" => "search",
        "Bash" | "PowerShell" | "exec" | "js" | "shell" | "local_shell" | "exec_command"
        | "shell_command" => "exec",
        "Edit" | "MultiEdit" | "NotebookEdit" | "apply_patch" => "edit",
        "Write" => "write",
        "BashOutput" | "Monitor" | "TaskOutput" | "wait" | "sleep" | "write_stdin" => "poll",
        "TodoWrite" | "update_plan" => "plan",
        n if n.starts_with("mcp__ccd_turn__") => "plan",
        _ => "other",
    }
}

fn s<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|k| v.get(*k).and_then(Value::as_str))
}

/// Fingerprint payload for one tool call. `input` is the provider's tool
/// input (an object, or a string for free-form tools).
pub fn call_payload(
    salt: &str,
    name: &str,
    input: &Value,
    cwd_fp: Option<&str>,
) -> Map<String, Value> {
    let class = tool_class(name);
    let cwd = cwd_fp.unwrap_or("");
    let mut m = Map::new();
    m.insert(
        "tool_name".into(),
        Value::String(name.chars().take(64).collect()),
    );
    m.insert("tool_class".into(), Value::String(class.into()));
    let path = s(input, &["file_path", "notebook_path", "path"]).map(norm_path);
    if let Some(p) = &path {
        m.insert("path_fp".into(), Value::String(fp(salt, "path", &[p])));
        let base = p.rsplit('/').next().unwrap_or(p).to_lowercase();
        m.insert("name_fp".into(), Value::String(fp(salt, "name", &[&base])));
    }
    let canonical = || match input {
        Value::String(t) => norm_ws(t),
        other => other.to_string(), // serde_json maps are key-sorted
    };
    let target = match class {
        "read" => {
            let off = input
                .get("offset")
                .map(Value::to_string)
                .unwrap_or_default();
            let lim = input.get("limit").map(Value::to_string).unwrap_or_default();
            fp(salt, "read", &[path.as_deref().unwrap_or(""), &off, &lim])
        }
        "exec" => {
            let cmd = match input {
                Value::String(t) => norm_ws(t),
                _ => s(input, &["command", "cmd", "code", "script"])
                    .map(norm_ws)
                    .unwrap_or_else(canonical),
            };
            // Directory-independent identity, used to match acceptance checks
            // (`progress`) against the agent's own test runs.
            m.insert(
                "command_fp".into(),
                Value::String(fp(salt, "command", &[&cmd])),
            );
            // Coarse kind only (test/build/lint/…); the command text is not kept.
            m.insert("cmd_kind".into(), Value::String(cmd_kind(&cmd).into()));
            // Booleans only; the command text is not kept.
            if may_write(&cmd) {
                m.insert("may_write".into(), Value::Bool(true));
                // Salted fingerprints of the file names the command mentions,
                // so a shell write counts only for files it names.
                let names: Vec<Value> = file_names(&cmd)
                    .iter()
                    .map(|n| Value::String(fp(salt, "name", &[n])))
                    .collect();
                if !names.is_empty() {
                    m.insert("mentions".into(), Value::Array(names));
                }
            }
            if plain_file_reads(&cmd) {
                m.insert("plain_read".into(), Value::Bool(true));
            }
            if exit1_means_no_match(&cmd) {
                m.insert("exit1_ok".into(), Value::Bool(true));
            }
            // A per-call working folder (Codex `workdir`) overrides the
            // session's: the same command in another folder is another call.
            let wd = s(input, &["workdir", "cwd", "working_directory"]).map(norm_path);
            let wd_fp = wd.as_deref().map(|w| fp(salt, "cwd", &[w]));
            fp(salt, "cmd", &[&cmd, wd_fp.as_deref().unwrap_or(cwd)])
        }
        "edit" => {
            let p = path.as_deref().unwrap_or("");
            let pairs: Vec<(String, String)> = match input.get("edits").and_then(Value::as_array) {
                Some(edits) => edits
                    .iter()
                    .map(|e| {
                        (
                            s(e, &["old_string"]).unwrap_or("").to_owned(),
                            s(e, &["new_string"]).unwrap_or("").to_owned(),
                        )
                    })
                    .collect(),
                None => match (s(input, &["old_string"]), s(input, &["new_string"])) {
                    (Some(o), Some(n)) => vec![(o.to_owned(), n.to_owned())],
                    _ => vec![],
                },
            };
            if !pairs.is_empty() {
                let fwd: Vec<&str> = pairs
                    .iter()
                    .flat_map(|(o, n)| [o.as_str(), n.as_str()])
                    .collect();
                let rev: Vec<&str> = pairs
                    .iter()
                    .rev()
                    .flat_map(|(o, n)| [n.as_str(), o.as_str()])
                    .collect();
                let mut f = vec![p];
                f.extend(fwd);
                let mut r = vec![p];
                r.extend(rev);
                m.insert("edit_fp".into(), Value::String(fp(salt, "edit", &f)));
                m.insert(
                    "reverse_edit_fp".into(),
                    Value::String(fp(salt, "edit", &r)),
                );
            }
            fp(salt, "edit_call", &[p, &canonical()])
        }
        "write" => {
            let p = path.as_deref().unwrap_or("");
            if let Some(c) = s(input, &["content"]) {
                m.insert(
                    "content_fp".into(),
                    Value::String(fp(salt, "content", &[p, c])),
                );
            }
            fp(salt, "write", &[p])
        }
        other => fp(salt, other, &[name, &canonical(), cwd]),
    };
    m.insert("target_fp".into(), Value::String(target));
    m
}

/// Fingerprint payload for one tool result.
pub fn result_payload(
    salt: &str,
    text: &str,
    reported_error: Option<bool>,
    images: usize,
    image_digest: &str,
) -> Map<String, Value> {
    let exit = exit_code(text);
    let failed = reported_error == Some(true) || exit.is_some_and(|c| c != 0);
    let mut m = Map::new();
    m.insert("is_error".into(), Value::Bool(failed));
    if let Some(c) = exit {
        m.insert("exit_code".into(), Value::from(c));
    }
    let exit_s = exit.map(|c| c.to_string()).unwrap_or_default();
    let img = images.to_string();
    m.insert(
        "result_fp".into(),
        Value::String(fp(
            salt,
            "result",
            &[&normalize_output(text), &exit_s, &img, image_digest],
        )),
    );
    m.insert("result_bytes".into(), Value::from(text.len()));
    if let Some(original) = truncated_original_tokens(text) {
        m.insert("truncated".into(), Value::Bool(true));
        m.insert("original_tokens".into(), Value::from(original));
    }
    if failed && let Some((sig, class)) = error_signature(text) {
        m.insert("error_sig".into(), Value::String(fp(salt, "err", &[&sig])));
        m.insert("error_class".into(), Value::String(class.into()));
    }
    m
}

/// Joins the text parts of a provider result (string or list of blocks).
pub fn result_text(content: &Value) -> (String, usize) {
    match content {
        Value::String(t) => (t.clone(), 0),
        Value::Array(blocks) => {
            let mut text = String::new();
            let mut images = 0;
            for b in blocks {
                match b.get("type").and_then(Value::as_str) {
                    Some("image" | "input_image") => images += 1,
                    _ => {
                        if let Some(t) = b.get("text").and_then(Value::as_str) {
                            if !text.is_empty() {
                                text.push('\n');
                            }
                            text.push_str(t);
                        }
                    }
                }
            }
            (text, images)
        }
        _ => (String::new(), 0),
    }
}

/// Unsalted digest of the image data in a result (string or list of
/// blocks), or "" when there is none. Only ever fed into a salted
/// fingerprint, never stored: without it every read of an image would get
/// the same result fingerprint, so a regenerated image looked unchanged.
pub fn image_digest(content: &Value) -> String {
    let Value::Array(blocks) = content else {
        return String::new();
    };
    let mut h = Sha256::new();
    let mut any = false;
    for b in blocks {
        if matches!(
            b.get("type").and_then(Value::as_str),
            Some("image" | "input_image")
        ) {
            any = true;
            let data = b
                .pointer("/source/data")
                .or_else(|| b.get("image_url"))
                .or_else(|| b.get("data"));
            match data {
                Some(Value::String(d)) => h.update(d.as_bytes()),
                Some(other) => h.update(other.to_string().as_bytes()),
                None => h.update(b"<no data>"),
            }
            h.update([0]);
        }
    }
    if !any {
        return String::new();
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether a shell command may change files. Edits made through shell
/// commands (scripts, redirection, file cmdlets) are invisible as edits, so
/// a later "identical" read or command may see a different state.
/// Deliberately broad: a false "may write" only hides a candidate.
pub fn may_write(cmd: &str) -> bool {
    static W: OnceLock<Regex> = OnceLock::new();
    re(
        &W,
        r#"(?ix)
        \bwrite_(text|bytes)\b | \bopen\([^)]*['"][wa]b?\+?['"] | \.write\(
      | \b(set|add)-content\b | \bout-file\b | \b(new|remove|copy|move|rename)-item\b
      | \bsed\s+-i | \btee\b | (^|[\s;&|])(mv|cp|rm|del|mkdir|touch|ln)\s
      | \bapply_patch\b
      | \bgit\s+(checkout|switch|apply|reset|restore|stash|merge|rebase|commit|pull|am|cherry-pick)\b
      | \b(npm|pnpm|yarn|pip|uv|cargo|poetry)\s+(install|add|ci|build|run|sync)\b
      | [^>2&=\-]>\s*[^&\s=]
      | \bpython[\w.]*(\.exe)?['"]?\s+['"]?[^\s'"-][^\s'"]*\.py\b
      | \b(node|deno|bun)(\.exe)?['"]?\s+['"]?[^\s'"-][^\s'"]*\.[cm]?[jt]s\b
      | \b(bash|sh|zsh)\s+[^\s-]
      | \bwsl(\.exe)?\b | \bsoffice\b | \|\s*python | @' | <<
    "#,
    )
    .is_match(cmd)
}

/// When the agent's harness cut a tool output short, its original size in
/// tokens: Codex writes "truncated output (original token count: N)";
/// Claude Code writes "Output too large (N KB)" and saves it to a file
/// (bytes / 4 as an estimate).
pub fn truncated_original_tokens(text: &str) -> Option<u64> {
    static CODEX: OnceLock<Regex> = OnceLock::new();
    static CLAUDE: OnceLock<Regex> = OnceLock::new();
    let head: String = text.chars().take(600).collect();
    if let Some(c) = re(
        &CODEX,
        r"(?i)truncated output \(original token count: (\d+)\)",
    )
    .captures(&head)
    {
        return c[1].parse().ok();
    }
    let c = re(&CLAUDE, r"(?i)Output too large \(([\d.]+)\s*(KB|MB)\)").captures(&head)?;
    let n: f64 = c[1].parse().ok()?;
    let bytes = if c[2].eq_ignore_ascii_case("MB") {
        n * 1_048_576.0
    } else {
        n * 1024.0
    };
    Some((bytes / 4.0).round() as u64)
}

/// Lower-cased file names (`name.ext`) mentioned in a command, at most 64.
pub fn file_names(cmd: &str) -> Vec<String> {
    static N: OnceLock<Regex> = OnceLock::new();
    let mut out: Vec<String> = re(&N, r"[\w\-.]+\.[A-Za-z][\w]{0,7}\b")
        .find_iter(cmd)
        .map(|m| m.as_str().to_lowercase())
        .collect();
    out.sort();
    out.dedup();
    out.truncate(64);
    out
}

/// Whether a command only prints whole files (`Get-Content`, `cat`,
/// `type`), each statement a plain read with no pipe. For a script tool
/// (Codex `exec`), the shell commands inside `cmd:"…"` / `command:"…"` are
/// checked. A large output of such a read is usually a file the agent chose
/// to read in full, not an accidental dump.
pub fn plain_file_reads(cmd: &str) -> bool {
    static INNER: OnceLock<Regex> = OnceLock::new();
    static READ: OnceLock<Regex> = OnceLock::new();
    let inner = re(&INNER, r#"(?:\bcmd|\bcommand)"?\s*:\s*"((?:[^"\\]|\\.)*)""#);
    let read = re(&READ, r"(?i)^(get-content|gc|cat|type)\s");
    let parts: Vec<String> = {
        let found: Vec<String> = inner
            .captures_iter(cmd)
            .map(|c| c[1].replace("\\n", "\n"))
            .collect();
        if found.is_empty() {
            vec![cmd.to_owned()]
        } else {
            found
        }
    };
    let mut any = false;
    for p in &parts {
        for st in p
            .split([';', '\n'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if !read.is_match(st) || st.contains('|') {
                return false;
            }
            any = true;
        }
    }
    any
}

/// Searches whose exit code 1 means "no match", not failure (`rg`, `grep`,
/// `findstr`); an empty search result is often exactly what was checked for.
pub fn exit1_means_no_match(cmd: &str) -> bool {
    static S: OnceLock<Regex> = OnceLock::new();
    re(
        &S,
        r#"(?i)^\s*(&\s*)?['"]?([^\s'"]*[/\\])?(rg|grep|egrep|fgrep|findstr)(\.exe)?['"]?\s"#,
    )
    .is_match(cmd)
}

fn re(cell: &'static OnceLock<Regex>, pat: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pat).expect("static regex"))
}

/// Removes volatile content (timings, timestamps, chunk ids) so that two
/// identical runs get the same fingerprint.
pub fn normalize_output(text: &str) -> String {
    static VOLATILE_LINE: OnceLock<Regex> = OnceLock::new();
    static TIMESTAMP: OnceLock<Regex> = OnceLock::new();
    static DURATION: OnceLock<Regex> = OnceLock::new();
    static JSON_TIMING: OnceLock<Regex> = OnceLock::new();
    let vol = re(
        &VOLATILE_LINE,
        r"(?i)^\s*(wall time|chunk id|elapsed|took|duration|time:|original token count|process running with session id)",
    );
    let ts = re(
        &TIMESTAMP,
        r"\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}:\d{2}(\.\d+)?(Z|[+-]\d{2}:?\d{2})?",
    );
    let dur = re(&DURATION, r"\b\d+(\.\d+)?\s?(ms|s|sec|secs|seconds)\b");
    let jt = re(
        &JSON_TIMING,
        r#""(wall_time\w*|duration\w*|elapsed\w*|session_id|cell_id)"\s*:\s*("[^"]*"|-?[\d.]+)"#,
    );
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        if vol.is_match(line) {
            continue;
        }
        let l = ts.replace_all(line, "<ts>");
        let l = dur.replace_all(&l, "<dur>");
        let l = jt.replace_all(&l, "\"$1\":<v>");
        out.push_str(l.trim_end());
        out.push('\n');
    }
    out
}

/// Exit code if the output states one (`Exit code 1`, `"exit_code": 2`, …).
pub fn exit_code(text: &str) -> Option<i64> {
    static LINE: OnceLock<Regex> = OnceLock::new();
    static JSON: OnceLock<Regex> = OnceLock::new();
    let line = re(
        &LINE,
        r"(?im)^\s*(?:process )?exit(?:ed)?(?: with)? code:?\s*(-?\d+)",
    );
    let json = re(&JSON, r#""exit_?code"\s*:\s*(-?\d+)"#);
    line.captures(text)
        .or_else(|| json.captures(text))
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().parse().ok())
}

/// Normalized error line and a coarse class. The normalized line is only
/// ever hashed, never stored.
pub fn error_signature(text: &str) -> Option<(String, &'static str)> {
    static PY_EXC: OnceLock<Regex> = OnceLock::new();
    static ERRLINE: OnceLock<Regex> = OnceLock::new();
    static PATH: OnceLock<Regex> = OnceLock::new();
    static HEX: OnceLock<Regex> = OnceLock::new();
    static NUM: OnceLock<Regex> = OnceLock::new();
    let py = re(
        &PY_EXC,
        r"^[A-Za-z_][\w.]*(Error|Exception|Exit|Interrupt)\b.*",
    );
    let errline = re(
        &ERRLINE,
        r"(?i)(error|exception|panicked|failed|failure|assert|cannot|not found|denied|refused|timed? ?out|fatal)",
    );
    let path = re(&PATH, r#"(?:[A-Za-z]:)?(?:[\w.\-~]*[/\\])+([\w.\-]+)"#);
    let hex = re(&HEX, r"\b0x[0-9a-fA-F]+\b");
    let num = re(&NUM, r"\b\d+\b");

    // Lines that every failure of a wrapper tool shares (Codex's `exec`
    // script runner, exit-code banners) say nothing about which error it was.
    static WRAPPER: OnceLock<Regex> = OnceLock::new();
    let wrapper = re(
        &WRAPPER,
        r"(?i)^(script (failed|error|completed)\b|exit code\b|process exited\b|wall time\b|output:?$|chunk id\b|original token count\b)",
    );
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !wrapper.is_match(l))
        .collect();
    if lines.is_empty() {
        return None;
    }
    let pick = if text.contains("Traceback (most recent call last)") {
        lines.iter().rev().find(|l| py.is_match(l)).copied()
    } else {
        None
    }
    .or_else(|| lines.iter().find(|l| errline.is_match(l)).copied())
    .unwrap_or(lines[0]);

    let class = classify(text);
    let s = path.replace_all(pick, "$1");
    let s = hex.replace_all(&s, "<hex>");
    // Keep "line N": a syntax error that moves further down the file after
    // each edit is progress, not the same error again.
    static LINE_NO: OnceLock<Regex> = OnceLock::new();
    let line_no = re(&LINE_NO, r"(?i)\bline (\d+)\b");
    let s = line_no.replace_all(&s, "line L$1");
    let s = num.replace_all(&s, "#");
    let s: String = norm_ws(&s).chars().take(300).collect();
    Some((s, class))
}

fn classify(text: &str) -> &'static str {
    static R: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    let rules = R.get_or_init(|| {
        [
            (r"error\[E\d{4}\]|panicked at", "rust"),
            (r"Traceback \(most recent call last\)", "python"),
            (r"(?i)assert", "assertion"),
            (
                r"(?i)\bFAILED\b|test result: FAILED|\d+ failed",
                "test_failure",
            ),
            (r"(?i)syntax ?error|unexpected token|parse error", "syntax"),
            (
                r"(?i)not found|no such file|cannot find|is not recognized",
                "not_found",
            ),
            (
                r"(?i)permission denied|access is denied|unauthorized",
                "permission",
            ),
            (r"(?i)timed? ?out|timeout", "timeout"),
        ]
        .into_iter()
        .map(|(p, c)| (Regex::new(p).expect("static regex"), c))
        .collect()
    });
    rules
        .iter()
        .find(|(r, _)| r.is_match(text))
        .map_or("other", |(_, c)| *c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn salted_fingerprints_differ_by_salt_and_kind() {
        let a = fp("salt1", "path", &["src/main.rs"]);
        assert_eq!(a, fp("salt1", "path", &["src/main.rs"]));
        assert_ne!(a, fp("salt2", "path", &["src/main.rs"]));
        assert_ne!(a, fp("salt1", "cmd", &["src/main.rs"]));
        // Part boundaries matter: ("ab","c") ≠ ("a","bc").
        assert_ne!(fp("s", "k", &["ab", "c"]), fp("s", "k", &["a", "bc"]));
        assert_eq!(a.len(), 32);
    }

    #[test]
    fn path_normalization() {
        assert_eq!(norm_path(r"C:\Repo\Src\\Main.rs"), "c:/repo/src/main.rs");
        assert_eq!(norm_path("/home/u/a//b/"), "/home/u/a/b");
        assert_ne!(
            norm_path("/home/U/a"),
            norm_path("/home/u/a"),
            "POSIX stays case-sensitive"
        );
    }

    #[test]
    fn volatile_output_is_ignored_but_content_is_not() {
        let a =
            "Wall time: 1.23 seconds\nok 3 passed in 0.52s\n{\"exit_code\":0,\"wall_time_ms\":812}";
        let b =
            "Wall time: 9.99 seconds\nok 3 passed in 1.07s\n{\"exit_code\":0,\"wall_time_ms\":95}";
        let c =
            "Wall time: 1.23 seconds\nok 2 passed in 0.52s\n{\"exit_code\":0,\"wall_time_ms\":812}";
        assert_eq!(normalize_output(a), normalize_output(b));
        assert_ne!(normalize_output(a), normalize_output(c));
        assert_eq!(
            normalize_output("at 2026-11-01T10:00:00Z done"),
            normalize_output("at 2026-11-02T11:11:11+08:00 done")
        );
    }

    #[test]
    fn exit_codes() {
        assert_eq!(exit_code("Exit code 1\nboom"), Some(1));
        assert_eq!(exit_code("Process exited with code 127"), Some(127));
        assert_eq!(exit_code(r#"{"exit_code": 0, "output": "x"}"#), Some(0));
        assert_eq!(exit_code("all good"), None);
    }

    #[test]
    fn error_signatures_keep_meaning_and_drop_noise() {
        let a = error_signature(
            "error[E0425]: cannot find value `x` in this scope\n --> src/main.rs:10:5",
        )
        .unwrap();
        let b = error_signature(
            "error[E0425]: cannot find value `x` in this scope\n --> src/main.rs:99:1",
        )
        .unwrap();
        let c = error_signature("error[E0308]: mismatched types\n --> src/main.rs:10:5").unwrap();
        assert_eq!(a, b, "line numbers do not change the signature");
        assert_ne!(a.0, c.0, "different error codes stay different");
        assert_eq!(a.1, "rust");
        // Same exception type, different messages: not merged.
        let p1 = error_signature("Traceback (most recent call last):\n  File \"/x/t.py\", line 3\nAssertionError: expected 2 got 3").unwrap();
        let p2 = error_signature("Traceback (most recent call last):\n  File \"/x/t.py\", line 9\nAssertionError: list is empty").unwrap();
        assert_ne!(p1.0, p2.0);
        assert_eq!(p1.1, "python");
        // Directories are dropped, file names kept.
        let d1 = error_signature("Error: cannot open /home/alice/proj/config.toml").unwrap();
        let d2 = error_signature(r"Error: cannot open C:\Users\bob\proj\config.toml").unwrap();
        assert_eq!(d1.0, d2.0);
        assert!(!d1.0.contains("alice"));
    }

    #[test]
    fn shell_commands_that_may_write() {
        for w in [
            "python - <<'EOF'\nPath('a.py').write_text('x')\nEOF",
            "echo hi > out.txt",
            "Set-Content -Path a.txt -Value x",
            "sed -i 's/a/b/' f",
            "python build_poster.py",
            r"& 'C:\py\python.exe' tools\gen.py --all",
            "wsl -d Ubuntu -- make",
            "git checkout -- src",
            "cargo build --release",
            "rm -rf target",
        ] {
            assert!(may_write(w), "{w}");
        }
        for r in [
            "node --check app.js",
            "python -m py_compile main.py",
            "git status --short",
            "rg -n 'x' src 2>/dev/null",
            "Get-Content a.txt | Select-Object -First 5",
            "cargo test --workspace",
            "ls -la",
        ] {
            assert!(!may_write(r), "{r}");
        }
    }

    #[test]
    fn searches_whose_exit_1_means_no_match() {
        assert!(exit1_means_no_match("rg -n 'TODO' src"));
        assert!(exit1_means_no_match("grep -r x ."));
        assert!(exit1_means_no_match(r"& 'C:\tools\rg.exe' -n x"));
        assert!(!exit1_means_no_match("cargo test"));
        assert!(!exit1_means_no_match("git grep x"));
    }

    #[test]
    fn image_results_are_fingerprinted_by_their_data() {
        let img =
            |d: &str| serde_json::json!([{"type":"image","source":{"type":"base64","data":d}}]);
        assert_eq!(image_digest(&img("AAA")), image_digest(&img("AAA")));
        assert_ne!(image_digest(&img("AAA")), image_digest(&img("BBB")));
        assert_eq!(image_digest(&serde_json::json!("text only")), "");
        let a = result_payload("s", "", None, 1, &image_digest(&img("AAA")));
        let b = result_payload("s", "", None, 1, &image_digest(&img("BBB")));
        assert_ne!(a["result_fp"], b["result_fp"]);
    }

    #[test]
    fn plain_reads() {
        assert!(plain_file_reads(
            "Get-Content -Raw a.sol; Get-Content -Raw b.sol"
        ));
        assert!(plain_file_reads("cat README.md"));
        assert!(plain_file_reads(
            r#"const r = await tools.exec_command({cmd:"Get-Content -LiteralPath 'a.md'; Get-Content b.json",max_output_tokens:4000})"#
        ));
        assert!(!plain_file_reads("rg -n x src"));
        assert!(!plain_file_reads("Get-Content a.json | ConvertFrom-Json"));
        assert!(!plain_file_reads("curl.exe -L https://example.com"));
        assert!(!plain_file_reads(
            r#"await Promise.all([tools.exec_command({cmd:"Get-Content a.md"}), tools.exec_command({cmd:"rg -n x ."})])"#
        ));
    }

    #[test]
    fn truncation_markers() {
        assert_eq!(
            truncated_original_tokens(
                "Warning: truncated output (original token count: 51234)\nTotal output lines: 900"
            ),
            Some(51234)
        );
        assert_eq!(
            truncated_original_tokens(
                "<persisted-output>\nOutput too large (88.0KB). Full output saved to: x"
            ),
            Some(22528)
        );
        assert_eq!(truncated_original_tokens("all fine"), None);
        // Only a marker at the start counts, not the words in file content.
        let late = format!(
            "{}truncated output (original token count: 5)",
            "x".repeat(700)
        );
        assert_eq!(truncated_original_tokens(&late), None);
        let p = result_payload(
            "s",
            "Warning: truncated output (original token count: 9000)",
            None,
            0,
            "",
        );
        assert_eq!(p["truncated"], true);
        assert_eq!(p["original_tokens"], 9000);
    }

    #[test]
    fn syntax_errors_keep_their_line() {
        let at = |n: u32| {
            error_signature(&format!(
                "  File \"t.py\", line {n}\nSyntaxError: unterminated string literal (detected at line {n})"
            ))
            .unwrap()
            .0
        };
        assert_eq!(at(1472), at(1472));
        assert_ne!(at(1472), at(1508));
    }

    #[test]
    fn wrapper_banners_do_not_make_errors_equal() {
        let a = error_signature("Script failed\nScript error:\nExit code: 1\nERR_PNPM_RECURSIVE_RUN_FIRST_FAIL build failed").unwrap();
        let b = error_signature("Script failed\nScript error:\nExit code: 1\nGet-Content: Cannot find path package.json").unwrap();
        assert_ne!(a.0, b.0);
    }

    #[test]
    fn edit_reverse_fingerprint_detects_undo() {
        let a = call_payload(
            "s",
            "Edit",
            &serde_json::json!({"file_path":"a.rs","old_string":"x","new_string":"y"}),
            None,
        );
        let b = call_payload(
            "s",
            "Edit",
            &serde_json::json!({"file_path":"a.rs","old_string":"y","new_string":"x"}),
            None,
        );
        assert_eq!(a["reverse_edit_fp"], b["edit_fp"]);
        assert_ne!(a["edit_fp"], b["edit_fp"]);
        // No content leaks into the payload.
        let p = serde_json::to_string(&a).unwrap();
        assert!(!p.contains("a.rs"));
    }

    #[test]
    fn command_fingerprint_depends_on_cwd_and_args() {
        let c = |cmd: &str, cwd| {
            call_payload("s", "Bash", &serde_json::json!({"command": cmd}), cwd)["target_fp"]
                .clone()
        };
        assert_eq!(c("cargo  test", Some("w1")), c("cargo test", Some("w1")));
        assert_ne!(c("cargo test", Some("w1")), c("cargo test", Some("w2")));
        assert_ne!(
            c("cargo test", Some("w1")),
            c("cargo test --release", Some("w1"))
        );
        // A per-call workdir (Codex) counts as the folder.
        let w = |dir: &str| {
            call_payload(
                "s",
                "shell_command",
                &serde_json::json!({"command": "git status", "workdir": dir}),
                Some("w1"),
            )["target_fp"]
                .clone()
        };
        assert_ne!(w(r"C:\a\repo"), w(r"C:\a"));
        assert_eq!(w(r"C:\a\repo"), w("c:/a/repo"));
    }

    #[test]
    fn result_payload_marks_failures() {
        let ok = result_payload("s", "{\"exit_code\":0}", None, 0, "");
        assert_eq!(ok["is_error"], false);
        assert!(ok.get("error_sig").is_none());
        let bad = result_payload(
            "s",
            "Exit code 1\nerror[E0425]: cannot find value",
            None,
            0,
            "",
        );
        assert_eq!(bad["is_error"], true);
        assert_eq!(bad["error_class"], "rust");
        assert!(bad.get("error_sig").is_some());
    }

    #[test]
    fn classes() {
        assert_eq!(tool_class("Read"), "read");
        assert_eq!(tool_class("PowerShell"), "exec");
        assert_eq!(cmd_kind("cd crates && cargo test --workspace"), "test");
        assert_eq!(cmd_kind("cargo build --release; cargo test"), "test");
        assert_eq!(
            cmd_kind("pnpm -s lint"),
            "other",
            "only exact tool phrases count"
        );
        assert_eq!(cmd_kind("pnpm lint"), "lint");
        assert_eq!(cmd_kind("make"), "build");
        assert_eq!(cmd_kind("git status"), "vcs");
        assert_eq!(cmd_kind("ls -la"), "other");
        assert_eq!(
            cmd_kind("cat makefile"),
            "other",
            "no substring matches inside words"
        );
        assert_eq!(tool_class("wait"), "poll");
        assert_eq!(tool_class("mcp__ccd_turn__wrap_up"), "plan");
        assert_eq!(tool_class("Something"), "other");
    }
}
