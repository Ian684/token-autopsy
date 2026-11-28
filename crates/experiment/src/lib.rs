//! Agent Arena (AGENTS.md §6.5): experiment manifests, the free replay
//! runner, and comparisons between arms.
//!
//! * An [`Manifest`] fixes the task, baseline, acceptance spec (by content
//!   version), arms, agent, environment, repeats, seed, order and limits
//!   before anything runs. Its ID is a hash of all of that plus the digests
//!   of every input file, so a changed input is a different experiment.
//! * The **replay** runner feeds recorded traces through the normal ingest
//!   and progress pipeline. It validates the experiment machinery for free;
//!   it can never show that a strategy makes a model use fewer tokens.
//! * Every run keeps its status (succeeded, failed, unverified, censored,
//!   cancelled, error). Success rates always use all runs as denominator.

pub mod compare;
pub mod live;
pub mod manual;
pub mod optimize;
pub mod record;
pub mod replay;
pub mod stats;

/// Current UTC time as RFC 3339 with seconds (`2026-11-28T10:00:00Z`).
pub fn now_rfc3339() -> String {
    let s = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (d, rem) = (s.div_euclid(86_400), s.rem_euclid(86_400));
    // Days → civil date (H. Hinnant).
    let z = d + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let dd = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{dd:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use token_autopsy_analysis::progress::AcceptanceSpec;

pub const SCHEMA: &str = "token-autopsy-experiment/1";
const MAX_MANIFEST: u64 = 1024 * 1024;
const MAX_TRACE: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    pub task_id: String,
    /// Baseline commit or tree hash every arm starts from.
    pub baseline: String,
    /// Acceptance spec file, relative to the manifest.
    pub acceptance: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentInfo {
    pub name: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
}

/// Conditions that cannot be controlled are recorded, not hidden (§6.5).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Environment {
    #[serde(default)]
    pub tools_permissions: Option<String>,
    #[serde(default)]
    pub machine: Option<String>,
    #[serde(default)]
    pub dependency_lock: Option<String>,
    #[serde(default)]
    pub network: Option<String>,
    #[serde(default)]
    pub cache: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Baseline,
    Candidate,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Arm {
    pub arm_id: String,
    pub role: Role,
    /// Human description of the strategy (e.g. "original AGENTS.md").
    pub strategy: String,
    /// Optional StrategyPatch / config file, relative to the manifest. Only
    /// its digest is recorded; replay never applies it.
    #[serde(default)]
    pub patch: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Order {
    /// Each repeat round runs every arm once, arms shuffled per round.
    #[default]
    Interleaved,
    /// The whole schedule is shuffled.
    Random,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// Known tokens per run. Checked at request boundaries, so the request
    /// that crosses the limit is still counted (the run may exceed it).
    #[serde(default)]
    pub max_tokens_per_run: Option<u64>,
    #[serde(default)]
    pub max_wall_s_per_run: Option<u64>,
    /// Known tokens over the whole batch; remaining runs are cancelled.
    #[serde(default)]
    pub max_total_tokens: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QualityGate {
    /// Candidate success rate may be at most this much lower (0 = no loss).
    #[serde(default)]
    pub non_inferiority_margin: f64,
    /// Set when the margin was fixed before any run (required for a
    /// "verified improvement").
    #[serde(default)]
    pub pre_registered: bool,
    /// Below this many runs per arm results are exploratory.
    #[serde(default = "default_min_runs")]
    pub min_runs_per_arm: u32,
}

fn default_min_runs() -> u32 {
    10
}

impl Default for QualityGate {
    fn default() -> Self {
        QualityGate {
            non_inferiority_margin: 0.0,
            pre_registered: false,
            min_runs_per_arm: default_min_runs(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Replay {
    /// `claude_code` or `codex`.
    pub provider: String,
    /// arm_id → one recorded trace per repeat (relative to the manifest).
    /// Traces are never reused to inflate the sample size.
    pub traces: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema: String,
    pub experiment_id: String,
    #[serde(default)]
    pub hypothesis: Option<String>,
    pub task: Task,
    pub agent: AgentInfo,
    #[serde(default)]
    pub environment: Environment,
    pub arms: Vec<Arm>,
    pub repeats: u32,
    #[serde(default)]
    pub seed: u64,
    #[serde(default)]
    pub order: Order,
    #[serde(default)]
    pub limits: Limits,
    #[serde(default)]
    pub quality_gate: QualityGate,
    #[serde(default)]
    pub replay: Option<Replay>,
}

/// A manifest with its inputs resolved, digested and validated.
#[derive(Debug, Clone)]
pub struct Loaded {
    pub manifest: Manifest,
    pub dir: PathBuf,
    pub spec: AcceptanceSpec,
    /// Hash over the manifest and every input digest.
    pub manifest_id: String,
    /// Relative path → sha256 (hex, first 16 bytes) of every input file.
    pub digests: BTreeMap<String, String>,
    /// The manifest file itself (empty when rebuilt from a stored record).
    pub path: PathBuf,
}

impl Loaded {
    /// Rebuilds a manifest from its stored record (see `record::manifest_record`).
    /// No file is read; `path` points at the registered manifest file.
    pub fn from_record(manifest_id: &str, record: &serde_json::Value) -> Result<Self, String> {
        let manifest: Manifest =
            serde_json::from_value(record["manifest"].clone()).map_err(|e| e.to_string())?;
        let spec: AcceptanceSpec =
            serde_json::from_value(record["spec"].clone()).map_err(|e| e.to_string())?;
        let digests: BTreeMap<String, String> =
            serde_json::from_value(record["digests"].clone()).unwrap_or_default();
        let path = PathBuf::from(record["path"].as_str().unwrap_or_default());
        Ok(Loaded {
            dir: path.parent().map(Path::to_path_buf).unwrap_or_default(),
            manifest,
            spec,
            manifest_id: manifest_id.to_owned(),
            digests,
            path,
        })
    }
}

pub(crate) fn digest_hex(bytes: &[u8], n: usize) -> String {
    Sha256::digest(bytes)
        .iter()
        .take(n)
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Resolves `rel` inside `dir`, refusing absolute paths, `..` and anything
/// (including symlinks) that ends up outside the manifest's folder.
pub fn resolve_inside(dir: &Path, rel: &str) -> Result<PathBuf, String> {
    let p = Path::new(rel);
    // Manifests must mean the same thing on every OS: forward slashes only,
    // and no drive letters (on Unix `C:\x` would otherwise be a file name).
    let drive =
        rel.len() >= 2 && rel.as_bytes()[1] == b':' && rel.as_bytes()[0].is_ascii_alphabetic();
    if rel.is_empty()
        || rel.contains('\\')
        || drive
        || p.is_absolute()
        || p.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(format!(
            "path {rel:?} must be relative and stay inside the manifest folder"
        ));
    }
    let full = dir
        .join(p)
        .canonicalize()
        .map_err(|e| format!("{rel}: {e}"))?;
    if !full.starts_with(dir) {
        return Err(format!("path {rel:?} resolves outside the manifest folder"));
    }
    if !full.is_file() {
        return Err(format!("{rel}: not a file"));
    }
    Ok(full)
}

fn read_limited(path: &Path, max: u64) -> Result<Vec<u8>, String> {
    let len = std::fs::metadata(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .len();
    if len > max {
        return Err(format!("{}: larger than {max} bytes", path.display()));
    }
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Self, String> {
        let m: Manifest = serde_json::from_str(text).map_err(|e| format!("manifest: {e}"))?;
        m.validate()?;
        Ok(m)
    }

    fn validate(&self) -> Result<(), String> {
        let err = |s: String| Err(format!("manifest: {s}"));
        if self.schema != SCHEMA {
            return err(format!("schema must be {SCHEMA:?}"));
        }
        if !valid_id(&self.experiment_id) {
            return err("experiment_id must be 1–128 characters of A-Z a-z 0-9 - _ .".into());
        }
        if self.task.baseline.trim().is_empty() {
            return err("task.baseline (commit or tree hash) is required".into());
        }
        if self.agent.name.trim().is_empty() {
            return err("agent.name is required".into());
        }
        if !(2..=8).contains(&self.arms.len()) {
            return err("2–8 arms are needed".into());
        }
        let mut ids = BTreeSet::new();
        for a in &self.arms {
            if !valid_id(&a.arm_id) || a.arm_id.contains(':') {
                return err(format!("bad arm_id {:?}", a.arm_id));
            }
            if !ids.insert(a.arm_id.as_str()) {
                return err(format!("duplicate arm_id {:?}", a.arm_id));
            }
        }
        if self
            .arms
            .iter()
            .filter(|a| a.role == Role::Baseline)
            .count()
            != 1
        {
            return err("exactly one arm must have role \"baseline\"".into());
        }
        if !(1..=1000).contains(&self.repeats) {
            return err("repeats must be 1..1000".into());
        }
        let m = self.quality_gate.non_inferiority_margin;
        if !(m.is_finite() && (0.0..=1.0).contains(&m)) {
            return err("quality_gate.non_inferiority_margin must be in 0..1".into());
        }
        if self.limits.max_tokens_per_run == Some(0)
            || self.limits.max_wall_s_per_run == Some(0)
            || self.limits.max_total_tokens == Some(0)
        {
            return err("limits must be > 0 when set".into());
        }
        if let Some(r) = &self.replay {
            if !matches!(r.provider.as_str(), "claude_code" | "codex") {
                return err("replay.provider must be \"claude_code\" or \"codex\"".into());
            }
            let keys: BTreeSet<&str> = r.traces.keys().map(String::as_str).collect();
            if keys != ids {
                return err("replay.traces must list exactly the arm IDs".into());
            }
            for (arm, list) in &r.traces {
                if list.len() != self.repeats as usize {
                    return err(format!(
                        "replay.traces.{arm} has {} traces but repeats is {} (one trace per run, never reused)",
                        list.len(),
                        self.repeats
                    ));
                }
                let distinct: BTreeSet<&String> = list.iter().collect();
                if distinct.len() != list.len() {
                    return err(format!("replay.traces.{arm} lists a trace twice"));
                }
            }
        }
        Ok(())
    }

    pub fn baseline_arm(&self) -> &Arm {
        self.arms
            .iter()
            .find(|a| a.role == Role::Baseline)
            .expect("validated")
    }
}

/// Reads and validates a manifest file and all of its inputs.
pub fn load(path: &Path) -> Result<Loaded, String> {
    let text = String::from_utf8(read_limited(path, MAX_MANIFEST)?)
        .map_err(|_| "manifest is not UTF-8".to_owned())?;
    let manifest = Manifest::parse(&text)?;
    let dir = path
        .parent()
        .unwrap_or(Path::new("."))
        .canonicalize()
        .map_err(|e| format!("manifest folder: {e}"))?;
    let mut digests = BTreeMap::new();
    let spec_path = resolve_inside(&dir, &manifest.task.acceptance)?;
    let spec_bytes = read_limited(&spec_path, MAX_MANIFEST)?;
    let spec = AcceptanceSpec::parse(
        std::str::from_utf8(&spec_bytes).map_err(|_| "acceptance spec is not UTF-8")?,
    )?;
    if spec.task_id != manifest.task.task_id {
        return Err(format!(
            "acceptance spec is for task {:?}, manifest for {:?}",
            spec.task_id, manifest.task.task_id
        ));
    }
    digests.insert(
        manifest.task.acceptance.clone(),
        digest_hex(&spec_bytes, 16),
    );
    for a in &manifest.arms {
        if let Some(p) = &a.patch {
            let full = resolve_inside(&dir, p)?;
            digests.insert(
                p.clone(),
                digest_hex(&read_limited(&full, MAX_MANIFEST)?, 16),
            );
        }
    }
    if let Some(r) = &manifest.replay {
        for t in r.traces.values().flatten() {
            let full = resolve_inside(&dir, t)?;
            digests.insert(t.clone(), digest_hex(&read_limited(&full, MAX_TRACE)?, 16));
        }
    }
    let canonical = serde_json::json!({
        "manifest": manifest,
        "spec_version": spec.version(),
        "digests": digests,
    })
    .to_string();
    let manifest_id = format!(
        "{}@{}",
        manifest.experiment_id,
        digest_hex(canonical.as_bytes(), 6)
    );
    Ok(Loaded {
        manifest,
        dir,
        spec,
        manifest_id,
        digests,
        path: path.canonicalize().map_err(|e| e.to_string())?,
    })
}

/// One planned run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Slot {
    pub seq: u32,
    pub arm_id: String,
    /// 0-based repeat index (selects the trace in replay).
    pub repeat: u32,
}

/// SplitMix64: tiny, seedable and reproducible across platforms.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed)
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// Uniform in 0..n (n > 0), without modulo bias.
    pub fn below(&mut self, n: usize) -> usize {
        let n = n as u64;
        let zone = u64::MAX - u64::MAX % n;
        loop {
            let x = self.next_u64();
            if x < zone {
                return (x % n) as usize;
            }
        }
    }
    pub fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            let j = self.below(i + 1);
            v.swap(i, j);
        }
    }
}

/// The run order, fixed by the seed.
pub fn schedule(m: &Manifest) -> Vec<Slot> {
    let mut rng = Rng::new(m.seed);
    let mut slots: Vec<(String, u32)> = Vec::new();
    match m.order {
        Order::Interleaved => {
            for r in 0..m.repeats {
                let mut round: Vec<(String, u32)> =
                    m.arms.iter().map(|a| (a.arm_id.clone(), r)).collect();
                rng.shuffle(&mut round);
                slots.extend(round);
            }
        }
        Order::Random => {
            for r in 0..m.repeats {
                slots.extend(m.arms.iter().map(|a| (a.arm_id.clone(), r)));
            }
            rng.shuffle(&mut slots);
        }
    }
    slots
        .into_iter()
        .enumerate()
        .map(|(i, (arm_id, repeat))| Slot {
            seq: i as u32,
            arm_id,
            repeat,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn manifest_json(repeats: u32) -> String {
        format!(
            r#"{{"schema":"token-autopsy-experiment/1","experiment_id":"t","task":{{"task_id":"x","baseline":"abc","acceptance":"spec.json"}},
            "agent":{{"name":"claude-code"}},"arms":[{{"arm_id":"A","role":"baseline","strategy":"orig"}},{{"arm_id":"B","role":"candidate","strategy":"new"}}],
            "repeats":{repeats},"seed":3}}"#
        )
    }

    #[test]
    fn validation_rejects_bad_manifests() {
        assert!(Manifest::parse(&manifest_json(3)).is_ok());
        let bad = [
            manifest_json(0),
            manifest_json(3).replace("\"role\":\"candidate\"", "\"role\":\"baseline\""),
            manifest_json(3).replace("\"arm_id\":\"B\"", "\"arm_id\":\"A\""),
            manifest_json(3).replace("\"baseline\":\"abc\"", "\"baseline\":\" \""),
            manifest_json(3).replace("\"seed\":3", "\"seed\":3,\"surprise\":1"),
            manifest_json(3).replace("\"seed\":3", "\"seed\":3,\"limits\":{\"max_tokens_per_run\":0}"),
            manifest_json(2).replace(
                "\"seed\":3",
                "\"seed\":3,\"replay\":{\"provider\":\"claude_code\",\"traces\":{\"A\":[\"a\",\"a\"],\"B\":[\"b1\",\"b2\"]}}",
            ),
            manifest_json(2).replace(
                "\"seed\":3",
                "\"seed\":3,\"replay\":{\"provider\":\"claude_code\",\"traces\":{\"A\":[\"a\"],\"B\":[\"b1\",\"b2\"]}}",
            ),
        ];
        for b in bad {
            assert!(Manifest::parse(&b).is_err(), "accepted: {b}");
        }
    }

    #[test]
    fn schedule_is_seeded_and_complete() {
        let m = Manifest::parse(&manifest_json(5)).unwrap();
        let s1 = schedule(&m);
        assert_eq!(s1, schedule(&m), "same seed, same order");
        assert_eq!(s1.len(), 10);
        // Interleaved: every round of 2 contains both arms.
        for pair in s1.chunks(2) {
            assert_ne!(pair[0].arm_id, pair[1].arm_id);
            assert_eq!(pair[0].repeat, pair[1].repeat);
        }
        let mut m2 = m.clone();
        m2.seed = 4;
        assert_ne!(s1, schedule(&m2), "different seed, different order");
    }

    #[test]
    fn paths_cannot_escape() {
        let dir = std::env::temp_dir().canonicalize().unwrap();
        for bad in ["../x", "/etc/passwd", "a/../../b", ""] {
            assert!(resolve_inside(&dir, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn rng_below_is_in_range() {
        let mut r = Rng::new(1);
        for n in 1..50 {
            assert!(r.below(n) < n);
        }
    }
}
