//! Folder exploration state; independent of tabs, recent files, and settings.
mod scan;

use rune::{Tx, Waker};
use rune_kit::TreeModel;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

const MAX_NODES: usize = 4096;
const MAX_QUEUE: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Load { Unseen, Pending, Loaded }

pub(crate) struct Node {
    pub(crate) path: PathBuf,
    pub(crate) title: String,
    pub(crate) dir: bool,
    load: Load,
}

#[derive(Clone)]
enum Source {
    Root(PathBuf),
    Branch { root: PathBuf, path: PathBuf, id: String },
}

struct Job {
    epoch: u64,
    source: Source,
}

type ScanResult = Result<(PathBuf, scan::Listing), String>;

pub(crate) struct FolderTree {
    pub(crate) shown: bool,
    pub(crate) tree: TreeModel<Node>,
    pub(crate) notice: Option<String>,
    root: Option<PathBuf>,
    epoch: u64,
    next: u32,
    queued: VecDeque<Job>,
    working: Option<(Job, Receiver<ScanResult>)>,
    wake: Option<Waker>,
}

impl Default for FolderTree {
    fn default() -> Self {
        Self {
            shown: false, tree: TreeModel::new().key("workspace-files-tree"), notice: None,
            root: None, epoch: 0, next: 0, queued: VecDeque::new(), working: None, wake: None,
        }
    }
}

impl FolderTree {
    pub(crate) fn set_waker(&mut self, wake: Waker) { self.wake = Some(wake); }

    pub(crate) fn begin(&mut self, selected: PathBuf, tx: &mut Tx) {
        self.shown = true;
        self.epoch = self.epoch.wrapping_add(1);
        self.queued.clear();
        self.root = None;
        self.tree.clear();
        self.next = 0;
        self.notice = Some("Reading folder…".into());
        self.queued.push_back(Job { epoch: self.epoch, source: Source::Root(selected) });
        self.start_next(tx);
    }

    pub(crate) fn expand(&mut self, id: &str, tx: &mut Tx) {
        let Some(root) = self.root.clone() else { return; };
        let at_limit = self.queued.len() >= MAX_QUEUE || self.tree.len() >= MAX_NODES;
        let Some(node) = self.tree.get_mut(id).filter(|n| n.dir && n.load == Load::Unseen) else { return; };
        if at_limit {
            self.tree.set_expanded(id, false);
            self.notice = Some("The folder limit was reached. Open this subfolder directly to view it.".into());
            return;
        }
        node.load = Load::Pending;
        self.queued.push_back(Job { epoch: self.epoch, source: Source::Branch {
            root, path: node.path.clone(), id: id.to_owned(),
        } });
        self.notice = Some("Reading folder…".into());
        self.start_next(tx);
    }

    pub(crate) fn checked_file(&self, id: &str) -> Result<PathBuf, String> {
        let root = self.root.as_ref().ok_or("Open a folder first.")?;
        let node = self.tree.get(id).filter(|n| !n.dir).ok_or("Choose a Markdown or text file.")?;
        scan::checked(root, &node.path, false)
            .map_err(|_| "The file moved, is unavailable, or is now a link. Open the folder again.".into())
    }

    fn start_next(&mut self, tx: &mut Tx) {
        if self.working.is_some() { return; }
        let Some(job) = self.queued.pop_front() else { return; };
        let source = job.source.clone();
        let wake = self.wake.clone();
        let (sender, receiver) = mpsc::sync_channel(1);
        // At most one worker, even if the user picks a new root mid-scan.
        let worker = std::thread::Builder::new().name("nomder-folder".into()).spawn(move || {
            let result = match source {
                Source::Root(selected) => scan::select_root(&selected)
                    .and_then(|root| scan::list(&root, &root).map(|list| (root, list))),
                Source::Branch { root, path, .. } => scan::list(&root, &path).map(|list| (root, list)),
            }.map_err(|e| format!("Cannot read this folder: {e}"));
            let _ = sender.send(result);
            if let Some(wake) = wake { wake(); }
        });
        if worker.is_ok() {
            self.working = Some((job, receiver));
            tx.wake_after(Duration::from_millis(30));
        } else {
            self.complete(job, Err("Could not start folder reading.".into()));
            if !self.queued.is_empty() { tx.wake_after(Duration::ZERO); }
        }
    }

    pub(crate) fn poll(&mut self, tx: &mut Tx) -> bool {
        self.start_next(tx);
        let Some((_, receiver)) = &self.working else { return false; };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => {
                if self.wake.is_none() { tx.wake_after(Duration::from_millis(30)); }
                return false;
            }
            Err(TryRecvError::Disconnected) => Err("Folder reading stopped. Retry.".into()),
        };
        let (job, _) = self.working.take().expect("pending folder scan");
        let current = job.epoch == self.epoch;
        if current { self.complete(job, result); }
        self.start_next(tx);
        current
    }

    fn complete(&mut self, job: Job, result: ScanResult) {
        let (root, list) = match result {
            Ok(result) => result,
            Err(message) => {
                if let Source::Branch { id, .. } = job.source {
                    if let Some(node) = self.tree.get_mut(&id) { node.load = Load::Unseen; }
                    self.tree.set_expanded(&id, false);
                }
                self.notice = Some(message);
                return;
            }
        };
        let root_job = matches!(&job.source, Source::Root(_));
        let id = match job.source {
            Source::Root(_) => {
                let id = self.key();
                let title = scan::label(&root);
                self.root = Some(root.clone());
                self.tree.insert_branch(None, id.clone(), Node { path: root, title, dir: true, load: Load::Loaded });
                id
            }
            Source::Branch { id, .. } => {
                if let Some(node) = self.tree.get_mut(&id) { node.load = Load::Loaded; }
                id
            }
        };
        let available = MAX_NODES.saturating_sub(self.tree.len());
        let truncated = list.limited || list.entries.len() > available;
        let empty = list.entries.is_empty();
        for entry in list.entries.into_iter().take(available) {
            let key = self.key();
            let node = Node { path: entry.path, title: entry.title, dir: entry.dir, load: Load::Unseen };
            if node.dir { self.tree.insert_branch(Some(&id), key, node); }
            else { self.tree.insert(Some(&id), key, node); }
        }
        // A successfully loaded empty directory is still a branch (never an
        // activatable file row); closing and reopening it doesn't repeat I/O.
        if root_job { self.tree.set_expanded(&id, true); }
        self.notice = if truncated {
            Some("Showing a bounded folder list. Open a subfolder directly for more.".into())
        } else {
            empty.then(|| "This folder has no visible Markdown or text files.".into())
        };
    }

    fn key(&mut self) -> String {
        self.next += 1;
        format!("files-{}-{}", self.epoch, self.next)
    }
}
