//! Polling watcher for authorized log folders (AGENTS.md §3 Live Monitor,
//! §7 `watch`).
//!
//! Each poll re-lists the folders the user already authorized with `scan`
//! and stats every log file. Only files whose size or modification time
//! changed are passed to [`Store::ingest_file`], which is incremental, so an
//! appended line is imported exactly once. Polling (instead of OS file
//! events) works the same on every OS and on network drives, and never
//! needs more than the read permission `scan` already recorded (ADR-0021).

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::SystemTime;

use serde::Serialize;
use token_autopsy_air::Provider;

use crate::{ImportReport, Result, Store, discover};

/// What one poll found. Files that did not change are not listed.
#[derive(Debug, Default, Serialize)]
pub struct Tick {
    /// Log files currently present under the authorized folders.
    pub files: usize,
    /// Files whose size or modification time changed since the last poll.
    pub changed: usize,
    /// Merged import report of the changed files.
    pub report: ImportReport,
    /// Changed files that were rewritten or truncated (read again from the start).
    pub resets: Vec<String>,
    /// Files that could not be read, with the error.
    pub failures: Vec<(String, String)>,
    /// Files that disappeared since the last poll (rotation or deletion).
    pub vanished: usize,
    /// Events and usage rows deleted by the retention setting after this poll.
    pub retention_deleted: u64,
}

impl Tick {
    /// True when the poll imported anything or saw a reset, failure or removal.
    pub fn is_news(&self) -> bool {
        let r = &self.report;
        r.events_inserted + r.usage_inserted + r.usage_updated > 0
            || !self.resets.is_empty()
            || !self.failures.is_empty()
            || self.vanished > 0
    }
}

#[derive(Default)]
pub struct Watcher {
    seen: HashMap<PathBuf, (u64, Option<SystemTime>)>,
    /// Only watch this provider (None = all authorized folders).
    pub provider: Option<Provider>,
    /// Only watch roots registered for this named adapter (e.g. `gemini`, `opencode`, `aider`).
    pub adapter_filter: Option<String>,
}

impl Watcher {
    pub fn new(provider: Option<Provider>) -> Self {
        Watcher {
            seen: HashMap::new(),
            provider,
            adapter_filter: None,
        }
    }

    pub fn for_adapter(provider: Option<Provider>, adapter: Option<String>) -> Self {
        Watcher {
            seen: HashMap::new(),
            provider,
            adapter_filter: adapter,
        }
    }

    /// Polls once. The first poll checks every file (cheap: cursors make
    /// already-imported files a no-op).
    pub fn poll(&mut self, store: &mut Store) -> Result<Tick> {
        let mut tick = Tick::default();
        let mut now_seen = HashMap::new();
        for (prov, root, adapter_name) in store.authorized_roots_with_adapters()? {
            let provider = Provider::parse(&prov);
            if self.provider.is_some_and(|p| p != provider) {
                continue;
            }
            if let Some(ref want) = self.adapter_filter
                && adapter_name.as_deref() != Some(want.as_str())
            {
                continue;
            }
            let root = PathBuf::from(root);
            // A folder that vanished (unplugged drive) is skipped, not fatal.
            let Ok(files) = discover(&root) else { continue };
            for f in files {
                let Ok(meta) = std::fs::symlink_metadata(&f) else {
                    continue;
                };
                let stamp = (meta.len(), meta.modified().ok());
                tick.files += 1;
                if self.seen.get(&f) != Some(&stamp) {
                    tick.changed += 1;
                    let res = match adapter_name.as_deref() {
                        Some(name) if !name.is_empty() && name != "air" && name != "other" => {
                            store.ingest_file_agent(name, &f)
                        }
                        _ => store.ingest_file(provider, &f),
                    };
                    match res {
                        Ok(r) => {
                            if r.source_reset {
                                tick.resets.push(f.display().to_string());
                            }
                            tick.report.merge(&r);
                        }
                        Err(e) => tick.failures.push((f.display().to_string(), e.to_string())),
                    }
                }
                now_seen.insert(f, stamp);
            }
        }
        tick.vanished = self
            .seen
            .keys()
            .filter(|k| !now_seen.contains_key(*k))
            .count();
        self.seen = now_seen;
        if tick.is_news()
            && let Some(c) = store.apply_retention(crate::purge::today_day())?
        {
            tick.retention_deleted = c.events + c.usage;
        }
        Ok(tick)
    }
}
