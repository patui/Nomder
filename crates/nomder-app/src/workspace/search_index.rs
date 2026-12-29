//! Multi-root Quick Open path index host (#201).
//!
//! Builds bounded `PackedPaths` snapshots for workspace roots with `.gitignore`
//! respect, cooperative cancellation, and privacy-safe `app_log` diagnostics.
//! Stored in `StateSlots` so `State` field counts stay unchanged.

use crate::app_log::{Level, Value, app_log};
use crate::state_slots::{Slot, StateSlots};
use crate::workspace::State;
use nomder_core::search::{
    DEFAULT_MAX_BYTES, DEFAULT_MAX_ENTRIES,
    packed_paths::{BuildBudget, PackedPaths, PackedPathsBuilder},
    path_index::{CancelToken, GitIgnoreRules, IndexHit, PathIndex, RootId},
};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

const MAX_DEPTH: usize = 32;
const QUERY_LIMIT: usize = 64;

static SEARCH: Slot<SearchHost> = Slot::new_untracked_mut();

pub(crate) fn register_slots(slots: &mut StateSlots) {
    slots.register(&SEARCH, SearchHost::default());
}

#[derive(Default)]
pub(crate) struct SearchHost {
    pub(crate) open: bool,
    pub(crate) query: rune::TextEdit,
    pub(crate) active: usize,
    pub(crate) hits: Vec<QuickHit>,
    index: PathIndex,
    /// Folder-tree root string id -> stable numeric RootId.
    roots: BTreeMap<String, (RootId, PathBuf, u64)>,
    next_root: u64,
    /// Absolute root path -> RootId for resolving hits back to disk.
    path_by_root: HashMap<RootId, PathBuf>,
    cancel: CancelToken,
    dirty: bool,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub(crate) struct QuickHit {
    pub(crate) root_id: RootId,
    pub(crate) rel_path: String,
    pub(crate) abs_path: PathBuf,
    pub(crate) score: i32,
}

fn latency_bucket(us: u64) -> &'static str {
    match us {
        0..=999 => "lt_1ms",
        1000..=4_999 => "1_5ms",
        5_000..=19_999 => "5_20ms",
        20_000..=99_999 => "20_100ms",
        _ => "gte_100ms",
    }
}

fn log_index(event: &'static str, entries: u64, bytes: u64, roots: u64, truncated: bool) {
    app_log!(
        Level::Info,
        "search_index",
        event,
        "entries" => Value::Count(entries),
        "retained_bytes" => Value::Count(bytes),
        "roots" => Value::Count(roots),
        "truncated" => Value::Flag(truncated)
    );
}

fn log_query(results: u64, scanned: u64, bucket: &'static str, cancelled: bool) {
    app_log!(
        Level::Info,
        "search_index",
        "query",
        "result_count" => Value::Count(results),
        "candidates_scanned" => Value::Count(scanned),
        "latency_bucket" => Value::Code(bucket),
        "cancelled" => Value::Flag(cancelled)
    );
}

/// Walk one workspace root into a packed snapshot. Honors `.gitignore`, depth /
/// entry / byte caps, and cooperative cancellation.
fn build_root_paths(root: &Path, budget: BuildBudget, cancel: &CancelToken) -> Option<Arc<PackedPaths>> {
    let mut builder = PackedPathsBuilder::new(budget);
    let mut rules = GitIgnoreRules::new();
    if let Ok(text) = fs::read_to_string(root.join(".gitignore")) {
        rules.push_gitignore("", &text);
    }
    let mut stack: Vec<(PathBuf, String, usize)> = vec![(root.to_path_buf(), String::new(), 0)];
    while let Some((dir, rel_dir, depth)) = stack.pop() {
        if cancel.is_cancelled() {
            return None;
        }
        if depth > MAX_DEPTH {
            continue;
        }
        let Ok(read) = fs::read_dir(&dir) else { continue };
        let mut entries: Vec<_> = read.filter_map(|e| e.ok()).collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            if cancel.is_cancelled() {
                return None;
            }
            let name = entry.file_name();
            let Some(name_str) = name.to_str() else { continue };
            if name_str.eq_ignore_ascii_case(".git") {
                continue;
            }
            let child_rel = if rel_dir.is_empty() {
                name_str.to_owned()
            } else {
                format!("{rel_dir}/{name_str}")
            };
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                if rules.is_ignored(&child_rel, true) {
                    continue;
                }
                // Nested .gitignore files.
                if let Ok(text) = fs::read_to_string(entry.path().join(".gitignore")) {
                    rules.push_gitignore(&child_rel, &text);
                }
                stack.push((entry.path(), child_rel, depth + 1));
                continue;
            }
            if !ft.is_file() || !nomder_core::files::markdown_path(entry.path().as_path()) {
                continue;
            }
            if rules.is_ignored(&child_rel, false) {
                continue;
            }
            match builder.push(&child_rel) {
                Ok(true) => {}
                Ok(false) => {
                    // Budget reached; stop walking this root.
                    let packed = builder.build();
                    return Some(Arc::new(packed));
                }
                Err(_) => continue,
            }
        }
    }
    Some(Arc::new(builder.build()))
}

impl SearchHost {
    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

        /// Sync indexed roots with the live folder tree. Evicts removed roots so
    /// `Weak<PackedPaths>` observers drop cleanly.
    pub(crate) fn sync_roots(&mut self, live: &[(String, PathBuf)]) {
        let live_ids: std::collections::BTreeSet<&str> =
            live.iter().map(|(id, _)| id.as_str()).collect();
        let stale: Vec<String> = self
            .roots
            .keys()
            .filter(|id| !live_ids.contains(id.as_str()))
            .cloned()
            .collect();
        for id in stale {
            if let Some((root_id, _, _)) = self.roots.remove(&id) {
                self.index.remove_root(root_id);
                self.path_by_root.remove(&root_id);
                let stats = self.index.stats();
                log_index(
                    "evict",
                    stats.entries as u64,
                    stats.retained_bytes as u64,
                    stats.roots as u64,
                    stats.truncated_roots > 0,
                );
                self.dirty = true;
            }
        }
        for (id, path) in live {
            match self.roots.get(id) {
                Some((_, existing, _)) if existing == path => {}
                Some(_) | None => {
                    self.dirty = true;
                    // Insert placeholder; actual pack happens in ensure_index.
                    self.next_root = self.next_root.saturating_add(1);
                    let root_id = RootId(self.next_root);
                    if let Some((old_id, _, _)) = self.roots.insert(id.clone(), (root_id, path.clone(), 0)) {
                        self.index.remove_root(old_id);
                        self.path_by_root.remove(&old_id);
                    }
                    self.path_by_root.insert(root_id, path.clone());
                }
            }
        }
    }

    pub(crate) fn ensure_index(&mut self) {
        if !self.dirty {
            return;
        }
        self.cancel.cancel();
        self.cancel = CancelToken::new();
        let cancel = self.cancel.clone();
        let budget = BuildBudget {
            max_entries: DEFAULT_MAX_ENTRIES,
            max_bytes: DEFAULT_MAX_BYTES,
        };
        let started = Instant::now();
        let pending: Vec<(String, RootId, PathBuf)> = self
            .roots
            .iter()
            .map(|(id, (rid, path, _))| (id.clone(), *rid, path.clone()))
            .collect();
        for (id, root_id, path) in pending {
            if cancel.is_cancelled() {
                log_index("cancel", 0, 0, 0, false);
                return;
            }
            let Some(packed) = build_root_paths(&path, budget, &cancel) else {
                log_index("cancel", 0, 0, 0, false);
                return;
            };
            let generation = self.index.upsert_root(root_id, packed);
            if let Some(slot) = self.roots.get_mut(&id) {
                slot.2 = generation;
            }
        }
        self.dirty = false;
        let stats = self.index.stats();
        log_index(
            "build",
            stats.entries as u64,
            stats.retained_bytes as u64,
            stats.roots as u64,
            stats.truncated_roots > 0,
        );
        let _ = started;
    }

    pub(crate) fn refresh_hits(&mut self, recent: &[PathBuf]) {
        let started = Instant::now();
        self.ensure_index();
        let q = self.query.text.as_str();
        let cancel = CancelToken::new();
        let out = self.index.query(q, QUERY_LIMIT, &cancel);

        let mut hits: Vec<QuickHit> = out
            .hits
            .into_iter()
            .filter_map(|hit: IndexHit| {
                let root = self.path_by_root.get(&hit.root_id)?;
                let abs = root.join(hit.rel_path.replace('/', std::path::MAIN_SEPARATOR_STR));
                Some(QuickHit {
                    root_id: hit.root_id,
                    rel_path: hit.rel_path,
                    abs_path: abs,
                    score: hit.score,
                })
            })
            .collect();

        // Merge Recent Files rankings when the query is empty or they fuzzy-match.
        if !recent.is_empty() {
            use nomder_core::search::file_rank::rank_titled_paths;
            use nomder_core::search::fuzzysort::PreparedQuery;
            let prepared = PreparedQuery::new(q);
            let titles: Vec<(String, String)> = recent
                .iter()
                .map(|p| {
                    let name = p
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let detail = p
                        .parent()
                        .map(|p| p.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    (name, detail)
                })
                .collect();
            let ranked = if prepared.is_empty() {
                (0..recent.len()).collect::<Vec<_>>()
            } else {
                rank_titled_paths(titles.len(), q, |i| {
                    (titles[i].0.as_str(), titles[i].1.as_str())
                })
            };
            let mut recent_hits = Vec::new();
            for idx in ranked.into_iter().take(16) {
                let path = &recent[idx];
                if hits.iter().any(|h| &h.abs_path == path) {
                    continue;
                }
                recent_hits.push(QuickHit {
                    root_id: RootId(0),
                    rel_path: titles[idx].0.clone(),
                    abs_path: path.clone(),
                    score: i32::MAX - (recent_hits.len() as i32),
                });
            }
            if !recent_hits.is_empty() {
                recent_hits.append(&mut hits);
                hits = recent_hits;
            }
            hits.truncate(QUERY_LIMIT);
        }

        self.hits = hits;
        if self.active >= self.hits.len() {
            self.active = self.hits.len().saturating_sub(1);
        }
        log_query(
            self.hits.len() as u64,
            out.candidates_scanned as u64,
            latency_bucket(started.elapsed().as_micros() as u64),
            out.cancelled,
        );
    }
}

impl State {
    pub(crate) fn search_host(&self) -> &SearchHost {
        self.slots.get(&SEARCH)
    }

    pub(crate) fn search_host_mut(&mut self) -> &mut SearchHost {
        self.slots.poll_mut(&SEARCH)
    }

    pub(crate) fn touch_search_host(&mut self) {
        self.slots.touch(&SEARCH);
    }

    /// Post-first-frame deferred warmup of the Quick Open path index (#176, #201).
    /// Only indexes when workspace roots are already mounted; bounded by `BuildBudget`.
    pub(crate) fn warm_search_index_if_roots(&mut self) -> bool {
        let live: Vec<(String, PathBuf)> = self
            .folders
            .tree
            .children(None)
            .filter_map(|id| {
                self.folders
                    .tree
                    .get(id)
                    .map(|n| (id.to_owned(), n.path.clone()))
            })
            .collect();
        if live.is_empty() {
            return false;
        }
        let host = self.search_host_mut();
        host.sync_roots(&live);
        host.ensure_index();
        true
    }

    /// Open Quick Open (Go to File). Entry point is the Mod+P shortcut / More menu
    /// command — no toolbar button is added or moved.
    pub(crate) fn open_quick_open(&mut self, tx: &mut rune::Tx) {
        if self.search_host().is_open() {
            return;
        }
        let live: Vec<(String, PathBuf)> = self
            .folders
            .tree
            .children(None)
            .filter_map(|id| {
                self.folders
                    .tree
                    .get(id)
                    .map(|n| (id.to_owned(), n.path.clone()))
            })
            .collect();
        let recent = self.recent.paths().to_vec();
        {
            let host = self.search_host_mut();
            host.sync_roots(&live);
            host.open = true;
            host.query = rune::TextEdit::new("");
            host.active = 0;
            host.refresh_hits(&recent);
        }
        self.touch_search_host();
        self.modal_note_open(
            crate::workspace::modal::ModalKind::QuickOpen,
            0,
            "quick-open-query",
        );
        tx.focus("quick-open-query", true);
    }

    pub(crate) fn close_quick_open(
        &mut self,
        reason: crate::workspace::modal::ModalCloseReason,
        tx: &mut rune::Tx,
    ) {
        if !self.search_host().is_open() {
            return;
        }
        {
            let host = self.search_host_mut();
            host.open = false;
            host.query = rune::TextEdit::new("");
            host.hits.clear();
            host.active = 0;
            host.cancel.cancel();
        }
        self.touch_search_host();
        self.modal_note_close(
            crate::workspace::modal::ModalKind::QuickOpen,
            reason,
            "none",
        );
        let _ = tx;
    }

    pub(crate) fn quick_open_choose(&mut self, index: usize, tx: &mut rune::Tx) {
        let path = self.search_host().hits.get(index).map(|h| h.abs_path.clone());
        self.close_quick_open(crate::workspace::modal::ModalCloseReason::Confirm, tx);
        if let Some(path) = path {
            self.open_recent(path, tx);
        }
    }

    /// Called when a workspace root is removed so the packed snapshot is freed.
    pub(crate) fn note_workspace_root_removed(&mut self) {
        let live: Vec<(String, PathBuf)> = self
            .folders
            .tree
            .children(None)
            .filter_map(|id| {
                self.folders
                    .tree
                    .get(id)
                    .map(|n| (id.to_owned(), n.path.clone()))
            })
            .collect();
        self.search_host_mut().sync_roots(&live);
        self.touch_search_host();
    }
}
