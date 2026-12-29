//! Folder exploration state; independent of tabs, recent files, and settings.
//! Backed by `nomder_core::file_tree` for stable collision-free node IDs,
//! cached flattened visible-row projection, coalesced incremental watcher
//! refreshes, and monotonic generation stale-result guards (#224).
mod actions;
mod create;
mod diag;
mod scan;
mod sync;
#[cfg(test)]
mod virtual_tests;

use nomder_core::file_tree::{
    ChildSpec, MultiRootProjection, RefreshCoalescer, RootId, ViewportWindow, stable_node_id,
};
use nomder_core::folder_workspace::{self as saved, Store};
use rune::{PointerPress, TextEdit, Tx, Waker};
use rune_kit::TreeModel;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

pub(super) const MAX_NODES: usize = 65_536;
pub(super) const MAX_QUEUE: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Load {
    Unseen,
    Pending,
    Loaded,
}

#[derive(Clone)]
pub(crate) struct Node {
    pub(crate) path: PathBuf,
    pub(crate) title: String,
    pub(crate) dir: bool,
    pub(super) load: Load,
}

#[derive(Clone)]
enum Source {
    Root(PathBuf),
    Branch {
        root: PathBuf,
        root_id: RootId,
        root_gen: u64,
        path: PathBuf,
        id: String,
        node_gen: u64,
    },
    Refresh {
        root: PathBuf,
        root_id: RootId,
        root_gen: u64,
        path: PathBuf,
        id: String,
        node_gen: u64,
    },
}

struct Job {
    epoch: u64,
    source: Source,
    started_at: Instant,
}

type ScanResult = Result<(PathBuf, scan::Listing), String>;

pub(crate) struct CreateForm {
    pub(crate) directory: bool,
    pub(crate) import: bool,
    pub(crate) name: TextEdit,
    pub(crate) parent_label: String,
    pub(crate) error: Option<String>,
    pub(crate) writing: bool,
    pub(crate) cancelled: bool,
    pub(super) ticket: Option<create::Ticket>,
    pub(super) receiver: Option<Receiver<CreateReply>>,
    pub(super) epoch: u64,
    pub(super) root_id: String,
}
impl CreateForm {
    pub(crate) fn ready(&self) -> bool { self.ticket.is_some() && self.receiver.is_none() }
    pub(crate) fn preparing(&self) -> bool { self.receiver.is_some() && !self.writing }
}
pub(super) enum CreateReply {
    Prepared(Result<create::Ticket, String>),
    Done(create::Ticket, Result<PathBuf, String>),
    Imported(create::ImportReport),
}

pub(crate) struct TrashPrompt {
    pub(super) node_id: String,
    pub(super) root_id: String,
    pub(crate) path: PathBuf,
    pub(crate) directory: bool,
    pub(super) held: std::fs::File,
}

pub(crate) struct FolderTree {
    pub(crate) shown: bool,
    pub(crate) tree: TreeModel<Node>,
    pub(crate) notice: Option<String>,
    pub(crate) action_notice: Option<String>,
    pub(crate) persistence_error: Option<String>,
    pub(crate) create_form: Option<CreateForm>,
    pub(crate) menu_open: bool,
    pub(crate) context: Option<(String, PointerPress)>,
    pub(crate) trash: Option<TrashPrompt>,
    pub(crate) trash_running: bool,
    pub(super) store: Store,
    pub(super) pending_expanded: HashMap<PathBuf, BTreeSet<PathBuf>>,
    pub(super) restore_cursor: Option<(PathBuf, PathBuf)>,
    pub(super) epoch: u64,
    pub(super) queued: VecDeque<Job>,
    working: Option<(Job, Receiver<ScanResult>)>,
    pub(super) wake: Option<Waker>,
    poll_cursor: usize,
    error_parent: Option<String>,
    pub(super) projection: MultiRootProjection,
    pub(super) coalescer: RefreshCoalescer,
    watched_synced_version: u64,
    stale_dropped_count: u64,
    pub(super) invalidated_folders_total: u64,
}

impl Default for FolderTree {
    fn default() -> Self {
        Self {
            shown: true,
            tree: TreeModel::new().key("workspace-files-tree"),
            notice: None,
            action_notice: None,
            persistence_error: None,
            create_form: None,
            menu_open: false,
            context: None,
            trash: None,
            trash_running: false,
            store: Store::default(),
            pending_expanded: HashMap::new(),
            restore_cursor: None,
            epoch: 0,
            queued: VecDeque::new(),
            working: None,
            wake: None,
            poll_cursor: 0,
            error_parent: None,
            projection: MultiRootProjection::new(),
            coalescer: RefreshCoalescer::default(),
            watched_synced_version: u64::MAX,
            stale_dropped_count: 0,
            invalidated_folders_total: 0,
        }
    }
}

impl FolderTree {
    pub(crate) fn set_waker(&mut self, wake: Waker) { self.wake = Some(wake); }
    #[cfg(test)]
    pub(crate) fn stale_dropped_count(&self) -> u64 { self.stale_dropped_count }
    #[cfg(test)]
    pub(crate) fn invalidated_folders_total(&self) -> u64 { self.invalidated_folders_total }
    #[cfg(test)]
    pub(crate) fn coalescer(&self) -> &RefreshCoalescer { &self.coalescer }

    #[cfg(test)]
    pub(crate) fn visible_window(
        &mut self,
        scroll_offset_px: f32,
        viewport_height_px: f32,
        row_height_px: f32,
        overscan_rows: usize,
    ) -> ViewportWindow {
        self.projection
            .visible_window(scroll_offset_px, viewport_height_px, row_height_px, overscan_rows)
            .0
    }

    pub(crate) fn begin(&mut self, selected: PathBuf, tx: &mut Tx) {
        self.shown = true;
        self.action_notice = None;
        let pending_roots = self
            .queued
            .iter()
            .filter(|job| matches!(job.source, Source::Root(_)))
            .count()
            + usize::from(
                self.working
                    .as_ref()
                    .is_some_and(|(job, _)| matches!(job.source, Source::Root(_))),
            );
        if self.tree.children(None).count() + pending_roots >= saved::MAX_ROOTS
            || self.queued.len() >= MAX_QUEUE
            || self.tree.len() >= MAX_NODES
        {
            self.notice =
                Some("The workspace folder limit was reached. Remove an unused folder first.".into());
            return;
        }
        self.notice = Some("Reading folder…".into());
        self.queued.push_back(Job {
            epoch: self.epoch,
            source: Source::Root(selected),
            started_at: Instant::now(),
        });
        self.start_next(tx);
    }

    pub(super) fn root_id(&self, id: &str) -> Option<&str> {
        let mut cursor = self.tree.children(None).find(|root| *root == id);
        if cursor.is_some() {
            return cursor;
        }
        cursor = self.tree.parent(id);
        while let Some(parent) = cursor {
            if let Some(next) = self.tree.parent(parent) {
                cursor = Some(next);
            } else {
                return Some(parent);
            }
        }
        None
    }

    pub(super) fn root_path(&self, id: &str) -> Option<PathBuf> {
        self.root_id(id)
            .and_then(|root| self.tree.get(root))
            .map(|node| node.path.clone())
    }

    pub(super) fn target(&self) -> Option<(String, PathBuf, PathBuf)> {
        let selected = self.tree.cursor().or_else(|| {
            let mut roots = self.tree.children(None);
            let only = roots.next()?;
            roots.next().is_none().then_some(only)
        })?;
        let root_id = self.root_id(selected)?.to_owned();
        let root = self.tree.get(&root_id)?.path.clone();
        let node = self.tree.get(selected)?;
        let parent = if node.dir {
            node.path.clone()
        } else {
            node.path.parent()?.to_owned()
        };
        Some((root_id, root, parent))
    }

    pub(crate) fn root_count(&self) -> usize { self.tree.children(None).count() }
    pub(crate) fn selected_root(&self) -> Option<String> { self.target().map(|(id, _, _)| id) }
    pub(crate) fn is_root(&self, id: &str) -> bool {
        self.tree.contains(id) && self.tree.parent(id).is_none()
    }
    pub(crate) fn can_remove_root(&self) -> bool {
        self.create_form.is_none() && self.trash.is_none() && !self.trash_running
    }

    /// True when a folder scan, create form, or trash operation needs poll attention.
    pub(crate) fn scan_busy(&self) -> bool {
        self.trash_running
            || self.create_form.is_some()
            || self.trash.is_some()
            || self.working.is_some()
            || !self.queued.is_empty()
            || !self.coalescer.is_empty()
    }

    // Removing a root only detaches it from the workspace. Open documents,
    // history and disk bytes are not touched.
    pub(crate) fn remove_root(&mut self, id: &str) -> bool {
        if !self.can_remove_root() || !self.is_root(id) {
            return false;
        }
        let started = Instant::now();
        let path = self.tree.get(id).expect("existing root").path.clone();
        let removed_proj = self.projection.remove_root(id);
        let prefix = removed_proj
            .map(|(rid, _, _)| format!("r{}:", rid.0))
            .unwrap_or_default();
        self.queued.retain(|j| match &j.source {
            Source::Branch { root, .. } | Source::Refresh { root, .. } => root != &path,
            Source::Root(p) => p != &path,
        });
        if !prefix.is_empty() {
            self.coalescer.remove_matching(|fid| fid.starts_with(&prefix));
        }
        self.pending_expanded.remove(&path);
        if self.restore_cursor.as_ref().is_some_and(|(r, _)| r == &path) {
            self.restore_cursor = None;
        }
        self.error_parent = None;
        let chosen = self.tree.cursor().map(str::to_owned);
        fn copy(old: &TreeModel<Node>, new: &mut TreeModel<Node>, parent: Option<&str>, id: &str) {
            let Some(node) = old.get(id).cloned() else { return };
            if node.dir {
                new.insert_branch(parent, id.to_owned(), node);
                for child in old.children(Some(id)) {
                    copy(old, new, Some(id), child);
                }
                new.set_expanded(id, old.is_expanded(id));
            } else {
                new.insert(parent, id.to_owned(), node);
            }
        }
        let mut replacement = TreeModel::new().key("workspace-files-tree");
        for root in self.tree.children(None).filter(|r| *r != id) {
            copy(&self.tree, &mut replacement, None, root);
        }
        if let Some(cursor) = chosen.filter(|c| replacement.contains(c)) {
            replacement.select(&cursor);
        }
        self.tree = replacement;
        self.action_notice =
            Some("Folder removed from workspace. Files on disk were not changed.".into());
        let visible = self.projection.visible_len();
        diag::log_event(
            "root_removed",
            visible,
            0,
            self.projection.node_count(),
            1,
            self.coalescer.total_coalesced(),
            self.projection.global_generation(),
            "applied",
            started.elapsed().as_micros() as u64,
        );
        true
    }

    pub(crate) fn remove_selected_root(&mut self) -> bool {
        self.selected_root().is_some_and(|id| self.remove_root(&id))
    }

    pub(crate) fn expand(&mut self, id: &str, tx: &mut Tx) {
        let Some(root) = self.root_path(id) else { return };
        let Some(root_id) = self.projection.root_id_of(id) else { return };
        let Some(root_gen) = self.projection.root_generation(root_id) else { return };
        let Some(node_gen) = self.projection.set_expanded(id, true) else { return };

        if self.tree.get(id).is_some_and(|n| n.dir && n.load == Load::Loaded) {
            self.coalescer.enqueue(id.to_owned());
            self.start_next(tx);
            return;
        }
        let at_limit = self.queued.len() >= MAX_QUEUE || self.tree.len() >= MAX_NODES;
        let Some(node) = self.tree.get_mut(id).filter(|n| n.dir && n.load == Load::Unseen) else {
            return;
        };
        if at_limit {
            self.tree.set_expanded(id, false);
            self.projection.set_expanded(id, false);
            self.notice = Some(
                "The folder limit was reached. Open this subfolder directly to view it.".into(),
            );
            return;
        }
        node.load = Load::Pending;
        let path = node.path.clone();
        self.queued.push_back(Job {
            epoch: self.epoch,
            source: Source::Branch {
                root,
                root_id,
                root_gen,
                path,
                id: id.to_owned(),
                node_gen,
            },
            started_at: Instant::now(),
        });
        self.notice = Some("Reading folder…".into());
        self.start_next(tx);
    }

    pub(crate) fn user_selected(&mut self) { self.restore_cursor = None; }

    pub(crate) fn collapsed(&mut self, id: &str) {
        self.projection.set_expanded(id, false);
        self.queued.retain(|j| match &j.source {
            Source::Branch { id: jid, .. } | Source::Refresh { id: jid, .. } => jid != id,
            Source::Root(_) => true,
        });
        self.coalescer.remove_matching(|fid| fid == id);
        if let Some(node) = self.tree.get_mut(id) {
            if node.load == Load::Pending {
                node.load = Load::Unseen;
            }
        }
        if let Some(root) = self.root_path(id) {
            if let Some(node) = self.tree.get(id) {
                if let Ok(relative) = node.path.strip_prefix(&root) {
                    if let Some(pending) = self.pending_expanded.get_mut(&root) {
                        let rel = relative.to_owned();
                        pending.retain(|p| p != &rel && !p.starts_with(&rel));
                    }
                }
            }
        }
    }

    pub(super) fn refresh_parent(&mut self, root_node_id: &str, parent: &Path, tx: &mut Tx) {
        let Some(root_path) = self.tree.get(root_node_id).map(|n| n.path.clone()) else { return };
        let Some(rid) = self.projection.root_id_of(root_node_id) else { return };
        let Ok(rel) = parent.strip_prefix(&root_path) else { return };
        let id = stable_node_id(rid, rel);
        if self.tree.contains(&id) {
            self.tree.expand_to(&id);
            self.tree.set_expanded(&id, true);
            self.expand(&id, tx);
        }
    }

    fn next_job(&mut self) -> Option<Job> {
        if let Some(job) = self.queued.pop_front() {
            return Some(job);
        }
        while let Some(id) = self.coalescer.pop_next() {
            let Some(node) = self.tree.get(&id).filter(|n| n.dir && n.load == Load::Loaded) else {
                continue;
            };
            let Some(root) = self.root_path(&id) else { continue };
            let Some(root_id) = self.projection.root_id_of(&id) else { continue };
            let Some(root_gen) = self.projection.root_generation(root_id) else { continue };
            let Some(node_gen) = self.projection.node_generation(&id) else { continue };
            return Some(Job {
                epoch: self.epoch,
                source: Source::Refresh {
                    root,
                    root_id,
                    root_gen,
                    path: node.path.clone(),
                    id,
                    node_gen,
                },
                started_at: Instant::now(),
            });
        }
        None
    }

    fn start_next(&mut self, tx: &mut Tx) {
        if self.working.is_some() {
            return;
        }
        let Some(job) = self.next_job() else { return };
        let source = job.source.clone();
        let wake = self.wake.clone();
        let (sender, receiver) = mpsc::sync_channel(1);
        let worker = std::thread::Builder::new().name("nomder-folder".into()).spawn(move || {
            let result = match source {
                Source::Root(selected) => scan::select_root(&selected)
                    .and_then(|root| scan::list(&root, &root).map(|list| (root, list))),
                Source::Branch { root, path, .. } | Source::Refresh { root, path, .. } => {
                    scan::list(&root, &path).map(|list| (root, list))
                }
            }
            .map_err(|e| format!("Cannot read this folder: {e}"));
            let _ = sender.send(result);
            if let Some(wake) = wake {
                wake();
            }
        });
        if worker.is_ok() {
            self.working = Some((job, receiver));
            tx.wake_after(Duration::from_millis(30));
        } else {
            self.complete(job, Err("Could not start folder reading.".into()));
            if !self.queued.is_empty() || !self.coalescer.is_empty() {
                tx.wake_after(Duration::ZERO);
            }
        }
    }

    pub(crate) fn poll(&mut self, tx: &mut Tx) -> bool {
        self.start_next(tx);
        let Some((_, receiver)) = &self.working else { return false };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => {
                if self.wake.is_none() {
                    tx.wake_after(Duration::from_millis(30));
                }
                return false;
            }
            Err(TryRecvError::Disconnected) => Err("Folder reading stopped. Retry.".into()),
        };
        let (job, _) = self.working.take().expect("pending folder scan");
        let current = job.epoch == self.epoch;
        let changed = current && self.complete(job, result);
        self.start_next(tx);
        changed
    }

    fn complete(&mut self, job: Job, result: ScanResult) -> bool {
        let elapsed_us = job.started_at.elapsed().as_micros() as u64;
        if let Source::Refresh { id, path, root_id, root_gen, node_gen, .. } = &job.source {
            if job.epoch != self.epoch
                || self.projection.is_stale(*root_id, *root_gen, Some(id), Some(*node_gen))
                || !self
                    .tree
                    .get(id)
                    .is_some_and(|n| n.dir && n.path == *path && n.load == Load::Loaded)
            {
                self.record_stale_drop(elapsed_us);
                return false;
            }
            return match result {
                Ok((_, listing)) => {
                    let clear = self.error_parent.as_deref() == Some(id);
                    if clear {
                        self.error_parent = None;
                        self.notice = None;
                    }
                    self.reconcile(id, listing, elapsed_us) || clear
                }
                Err(message) => {
                    let old_notice = self.notice.clone();
                    let changed = self.tree.has_children(id)
                        && self.reconcile(
                            id,
                            scan::Listing { entries: Vec::new(), limited: false },
                            elapsed_us,
                        );
                    let changed_notice = old_notice.as_ref() != Some(&message);
                    self.notice = Some(message);
                    self.error_parent = Some(id.clone());
                    changed || changed_notice
                }
            };
        }
        if let Source::Branch { id, path, root_id, root_gen, node_gen, .. } = &job.source {
            if self.projection.is_stale(*root_id, *root_gen, Some(id), Some(*node_gen))
                || !self
                    .tree
                    .get(id)
                    .is_some_and(|n| n.dir && n.path == *path && n.load == Load::Pending)
            {
                self.record_stale_drop(elapsed_us);
                return false;
            }
        }
        let (root, list) = match result {
            Ok(result) => result,
            Err(message) => {
                if let Source::Branch { id, .. } = job.source {
                    if let Some(root) = self.root_path(&id) {
                        if let Some(node) = self.tree.get(&id) {
                            if let Ok(rel) = node.path.strip_prefix(&root) {
                                if let Some(pending) = self.pending_expanded.get_mut(&root) {
                                    pending.remove(rel);
                                }
                            }
                        }
                    }
                    if let Some(node) = self.tree.get_mut(&id) {
                        node.load = Load::Unseen;
                    }
                    self.tree.set_expanded(&id, false);
                    self.projection.set_expanded(&id, false);
                }
                self.notice = Some(message);
                return true;
            }
        };
        let root_job = matches!(&job.source, Source::Root(_));
        let (id, rid) = match job.source {
            Source::Root(_) => {
                let existing = self
                    .tree
                    .children(None)
                    .find(|id| self.tree.get(id).is_some_and(|n| same_root(&n.path, &root)))
                    .map(str::to_owned);
                if let Some(existing) = existing {
                    self.tree.select(&existing);
                    self.pending_expanded
                        .entry(root.clone())
                        .or_default()
                        .insert(PathBuf::new());
                    self.notice = Some("This folder is already in the workspace.".into());
                    return true;
                }
                if self.root_count() >= saved::MAX_ROOTS || self.tree.len() >= MAX_NODES {
                    self.notice = Some("Workspace folder limit reached.".into());
                    return true;
                }
                let (rid, id, _) = self.projection.add_root(true, true);
                let title = scan::label(&root);
                self.tree.insert_branch(
                    None,
                    id.clone(),
                    Node { path: root.clone(), title, dir: true, load: Load::Loaded },
                );
                (id, rid)
            }
            Source::Branch { id, root_id, .. } => {
                if let Some(node) = self.tree.get_mut(&id) {
                    node.load = Load::Loaded;
                }
                self.projection.set_loaded(&id, true);
                (id, root_id)
            }
            Source::Refresh { .. } => unreachable!(),
        };
        let available = MAX_NODES.saturating_sub(self.tree.len());
        let truncated = list.limited || list.entries.len() > available;
        let empty = list.entries.is_empty();
        let mut specs = Vec::with_capacity(list.entries.len().min(available));
        let mut nodes_by_id = HashMap::with_capacity(list.entries.len().min(available));
        for entry in list.entries.into_iter().take(available) {
            let rel = entry.path.strip_prefix(&root).unwrap_or(&entry.path);
            let key = stable_node_id(rid, rel);
            specs.push(ChildSpec { id: key.clone(), is_dir: entry.dir });
            nodes_by_id.insert(
                key,
                Node { path: entry.path, title: entry.title, dir: entry.dir, load: Load::Unseen },
            );
        }
        let _ = self.projection.reconcile_children(&id, &specs);
        for spec in &specs {
            if let Some(node) = nodes_by_id.remove(&spec.id) {
                if node.dir {
                    self.tree.insert_branch(Some(&id), spec.id.clone(), node);
                } else {
                    self.tree.insert(Some(&id), spec.id.clone(), node);
                }
            }
        }
        if root_job {
            self.tree.set_expanded(&id, true);
            self.tree.select(&id);
            self.restore_cursor = None;
        }
        self.notice = if truncated {
            Some("Showing a bounded folder list. Open a subfolder directly for more.".into())
        } else {
            (root_job && empty)
                .then(|| "This folder has no visible Markdown or text files.".into())
        };
        let visible = self.projection.visible_len();
        diag::log_event(
            "branch_loaded",
            visible,
            0,
            self.projection.node_count(),
            1,
            self.coalescer.total_coalesced(),
            self.projection.global_generation(),
            if truncated { "truncated" } else { "applied" },
            elapsed_us,
        );
        true
    }

    fn record_stale_drop(&mut self, elapsed_us: u64) {
        self.stale_dropped_count += 1;
        let visible = self.projection.visible_len();
        diag::log_event(
            "stale_dropped",
            visible,
            0,
            self.projection.node_count(),
            0,
            self.coalescer.total_coalesced(),
            self.projection.global_generation(),
            "stale_dropped",
            elapsed_us,
        );
    }

    fn watched(&self) -> Vec<(String, PathBuf)> {
        fn visit(tree: &TreeModel<Node>, parent: Option<&str>, result: &mut Vec<(String, PathBuf)>) {
            for id in tree.children(parent) {
                let Some(node) = tree.get(id) else { continue };
                if node.dir && node.load == Load::Loaded && (parent.is_none() || tree.is_expanded(id))
                {
                    result.push((id.to_owned(), node.path.clone()));
                    if tree.is_expanded(id) {
                        visit(tree, Some(id), result);
                    }
                }
            }
        }
        let mut result = Vec::new();
        visit(&self.tree, None, &mut result);
        result
    }

    pub(crate) fn watched_dirs(&self) -> Vec<PathBuf> {
        self.watched().into_iter().take(256).map(|(_, path)| path).collect()
    }

    /// Returns updated watched directories only when the tree's watched set
    /// actually changed, avoiding per-poll full-tree walks in `app.rs`.
    pub(crate) fn take_watched_dirs_if_changed(&mut self) -> Option<Vec<PathBuf>> {
        let ver = self.projection.watched_version();
        if ver == self.watched_synced_version {
            return None;
        }
        self.watched_synced_version = ver;
        Some(self.watched_dirs())
    }

    pub(crate) fn refresh_notified(&mut self, ready: &HashSet<PathBuf>, tx: &mut Tx) {
        if ready.is_empty() {
            return;
        }
        let affected: Vec<String> = self
            .watched()
            .into_iter()
            .filter(|(_, path)| ready.contains(path))
            .map(|(id, _)| id)
            .collect();
        if affected.is_empty() {
            return;
        }
        let report = self.coalescer.enqueue_batch(affected);
        if report.coalesced > 0 || report.dropped > 0 {
            let visible = self.projection.visible_len();
            diag::log_event(
                "coalesced_burst",
                visible,
                0,
                self.projection.node_count(),
                report.queued_new,
                report.coalesced as u64,
                self.projection.global_generation(),
                if report.dropped > 0 { "truncated" } else { "applied" },
                0,
            );
        }
        self.start_next(tx);
    }

    pub(crate) fn refresh_polling(&mut self, tx: &mut Tx) {
        let subscribed = self.watched();
        if subscribed.is_empty() {
            return;
        }
        for _ in 0..subscribed.len().min(2) {
            let index = self.poll_cursor % subscribed.len();
            self.poll_cursor = index + 1;
            self.coalescer.enqueue(subscribed[index].0.clone());
        }
        self.start_next(tx);
    }
}

fn same_root(a: &Path, b: &Path) -> bool {
    #[cfg(windows)]
    {
        a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}
