//! Persisting batches and comparing stored results.

use std::sync::atomic::{AtomicBool, Ordering};

use agentdoctor_analysis::pricing::PriceTable;
use agentdoctor_store::Store;
use serde_json::{Value, json};

use crate::compare::{CompareInput, Comparison, compare};
use crate::replay::{RunResult, run_replay, to_json};
use crate::{Loaded, Manifest, Role, now_rfc3339};

/// Frozen record of a manifest: the manifest itself, the acceptance spec it
/// used and the digest of every input.
pub fn manifest_record(l: &Loaded) -> Value {
    json!({
        "manifest": l.manifest,
        "spec_id": l.spec.id(),
        "spec": l.spec,
        "digests": l.digests,
    })
}

/// Runs a replay batch and stores every run as soon as it finishes, so an
/// interrupted batch still keeps the runs that were done.
pub fn run_and_record(
    store: &Store,
    loaded: &Loaded,
    prices: &PriceTable,
    cancel: &AtomicBool,
    mut on_run: impl FnMut(&RunResult),
) -> Result<(String, Vec<RunResult>), String> {
    let e = |x: agentdoctor_store::StoreError| x.to_string();
    store
        .save_manifest(
            &loaded.manifest_id,
            &loaded.manifest.experiment_id,
            &manifest_record(loaded).to_string(),
        )
        .map_err(e)?;
    let started_at = now_rfc3339();
    let compact: String = started_at.chars().filter(char::is_ascii_digit).collect();
    let mut batch_id = format!("{}-{compact}", loaded.manifest.experiment_id);
    let mut n = 1;
    while store
        .batches()
        .map_err(e)?
        .iter()
        .any(|b| b.batch_id == batch_id)
    {
        n += 1;
        batch_id = format!("{}-{compact}-{n}", loaded.manifest.experiment_id);
    }
    store
        .create_batch(&batch_id, &loaded.manifest_id, "replay", &started_at)
        .map_err(e)?;
    let mut store_err: Option<String> = None;
    let runs = run_replay(loaded, prices, cancel, |r| {
        if store_err.is_none()
            && let Err(x) = store.add_run(
                &batch_id,
                r.seq,
                &r.arm_id,
                r.repeat,
                r.status.as_str(),
                &to_json(r).to_string(),
            )
        {
            store_err = Some(x.to_string());
        }
        on_run(r);
    });
    let (status, note) = match (&runs, &store_err) {
        (Err(x), _) | (_, Some(x)) => ("failed", Some(x.clone())),
        _ if cancel.load(Ordering::Relaxed) => ("cancelled", None),
        _ => ("finished", None),
    };
    store
        .finish_batch(&batch_id, status, &now_rfc3339(), note.as_deref())
        .map_err(e)?;
    match (runs, store_err) {
        (Ok(r), None) => Ok((batch_id, r)),
        (Err(x), _) | (_, Some(x)) => Err(x),
    }
}

pub struct StoredBatch {
    pub batch_id: String,
    pub runner: String,
    pub record: Value,
    pub manifest: Manifest,
    pub runs: Vec<RunResult>,
}

pub fn load_batch(store: &Store, batch_id: &str) -> Result<StoredBatch, String> {
    let e = |x: agentdoctor_store::StoreError| x.to_string();
    let b = store
        .batches()
        .map_err(e)?
        .into_iter()
        .find(|b| b.batch_id == batch_id)
        .ok_or_else(|| format!("no experiment batch {batch_id} (see `benchmark runs`)"))?;
    let body = store
        .manifest_body(&b.manifest_id)
        .map_err(e)?
        .ok_or("manifest missing")?;
    let record: Value = serde_json::from_str(&body).map_err(|x| x.to_string())?;
    let manifest: Manifest =
        serde_json::from_value(record["manifest"].clone()).map_err(|x| x.to_string())?;
    let runs = store
        .batch_runs(batch_id)
        .map_err(e)?
        .iter()
        .map(|s| serde_json::from_str(s).map_err(|x| x.to_string()))
        .collect::<Result<_, _>>()?;
    Ok(StoredBatch {
        batch_id: b.batch_id,
        runner: b.runner,
        record,
        manifest,
        runs,
    })
}

/// `BATCH:ARM`, or `ARM` within `default_batch`.
fn split_ref<'a>(r: &'a str, default_batch: Option<&'a str>) -> Result<(&'a str, &'a str), String> {
    match r.rsplit_once(':') {
        Some((b, a)) => Ok((b, a)),
        None => default_batch
            .map(|b| (b, r))
            .ok_or_else(|| format!("{r:?}: use BATCH:ARM (no default batch)")),
    }
}

/// Compares two arms. With no refs, compares the baseline arm of the
/// latest batch with its first candidate.
pub fn compare_refs(store: &Store, a: Option<&str>, b: Option<&str>) -> Result<Comparison, String> {
    let latest = store
        .batches()
        .map_err(|x| x.to_string())?
        .last()
        .map(|b| b.batch_id.clone());
    let (ra, rb) = match (a, b) {
        (Some(a), Some(b)) => (
            split_ref(a, latest.as_deref())?,
            split_ref(b, latest.as_deref())?,
        ),
        (None, None) => {
            let id = latest.as_deref().ok_or("no experiment batches yet")?;
            let batch = load_batch(store, id)?;
            let base = batch.manifest.baseline_arm().arm_id.clone();
            let cand = batch
                .manifest
                .arms
                .iter()
                .find(|x| x.role == Role::Candidate)
                .map(|x| x.arm_id.clone())
                .ok_or("no candidate arm")?;
            return compare_loaded(&batch, &base, &batch, &cand);
        }
        _ => return Err("give both arms (A B) or neither".into()),
    };
    let ba = load_batch(store, ra.0)?;
    let bb = if ra.0 == rb.0 {
        None
    } else {
        Some(load_batch(store, rb.0)?)
    };
    compare_loaded(&ba, ra.1, bb.as_ref().unwrap_or(&ba), rb.1)
}

fn compare_loaded(
    ba: &StoredBatch,
    arm_a: &str,
    bb: &StoredBatch,
    arm_b: &str,
) -> Result<Comparison, String> {
    for (b, arm) in [(ba, arm_a), (bb, arm_b)] {
        if !b.manifest.arms.iter().any(|x| x.arm_id == arm) {
            return Err(format!("batch {} has no arm {arm:?}", b.batch_id));
        }
    }
    if ba.batch_id == bb.batch_id && arm_a == arm_b {
        return Err("compare two different arms".into());
    }
    let mut incomparable = Vec::new();
    if ba.batch_id != bb.batch_id {
        let (ma, mb) = (&ba.manifest, &bb.manifest);
        if ba.record["spec_id"] != bb.record["spec_id"] {
            incomparable.push("different acceptance spec versions".into());
        }
        if ma.task.task_id != mb.task.task_id || ma.task.baseline != mb.task.baseline {
            incomparable.push("different task or baseline".into());
        }
        if ma.agent != mb.agent {
            incomparable.push("different agent, model or version (tokens from different tokenizers are not equivalent)".into());
        }
        if ba.runner != bb.runner {
            incomparable.push("different runners".into());
        }
    }
    let notes = if ba.batch_id != bb.batch_id {
        vec![
            "arms from different batches were not interleaved; time effects are not controlled"
                .to_owned(),
        ]
    } else {
        vec![]
    };
    let gate = &ba.manifest.quality_gate;
    Ok(compare(CompareInput {
        baseline_id: arm_a,
        candidate_id: arm_b,
        baseline: ba.runs.iter().filter(|r| r.arm_id == arm_a).collect(),
        candidate: bb.runs.iter().filter(|r| r.arm_id == arm_b).collect(),
        runner: &ba.runner,
        margin: gate.non_inferiority_margin,
        pre_registered: gate.pre_registered,
        min_runs: gate.min_runs_per_arm as usize,
        seed: ba.manifest.seed,
        incomparable,
        notes,
    }))
}
