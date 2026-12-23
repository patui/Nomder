//! Folder exploration state; independent of tabs, recent files, and settings.
mod scan;
mod create;

use rune::{TextEdit, Tx, Waker};
use rune_kit::TreeModel;
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

const MAX_NODES: usize = 4096;
const MAX_QUEUE: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Load { Unseen, Pending, Loaded }

#[derive(Clone)]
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
    Refresh { root: PathBuf, path: PathBuf, id: String },
}

struct Job {
    epoch: u64,
    source: Source,
}

type ScanResult = Result<(PathBuf, scan::Listing), String>;

pub(crate) struct CreateForm {
    pub(crate) directory: bool,
    pub(crate) name: TextEdit,
    pub(crate) parent_label: String,
    pub(crate) error: Option<String>,
    pub(crate) writing: bool,
    pub(crate) cancelled: bool,
    ticket: Option<create::Ticket>,
    receiver: Option<Receiver<CreateReply>>,
    epoch: u64,
}
impl CreateForm {
    pub(crate) fn ready(&self) -> bool { self.ticket.is_some() && self.receiver.is_none() }
    pub(crate) fn preparing(&self) -> bool { self.receiver.is_some() && !self.writing }
}
enum CreateReply {
    Prepared(Result<create::Ticket, String>),
    Done(create::Ticket, Result<PathBuf, String>),
}

pub(crate) struct FolderTree {
    pub(crate) shown: bool,
    pub(crate) tree: TreeModel<Node>,
    pub(crate) notice: Option<String>,
    pub(crate) create_form: Option<CreateForm>,
    root: Option<PathBuf>,
    epoch: u64,
    next: u32,
    queued: VecDeque<Job>,
    working: Option<(Job, Receiver<ScanResult>)>,
    wake: Option<Waker>,
    poll_cursor: usize,
    error_parent: Option<String>,
}

impl Default for FolderTree {
    fn default() -> Self {
        Self {
            shown: true, tree: TreeModel::new().key("workspace-files-tree"), notice: None, create_form: None,
            root: None, epoch: 0, next: 0, queued: VecDeque::new(), working: None, wake: None, poll_cursor: 0, error_parent: None,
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
        self.poll_cursor = 0;
        self.error_parent = None;
        self.notice = Some("Reading folder…".into());
        self.queued.push_back(Job { epoch: self.epoch, source: Source::Root(selected) });
        self.start_next(tx);
    }

    pub(crate) fn expand(&mut self, id: &str, tx: &mut Tx) {
        let Some(root) = self.root.clone() else { return; };
        if let Some(node) = self.tree.get(id).filter(|n| n.dir && n.load == Load::Loaded) {
            self.queue_refresh(id.to_owned(), node.path.clone());
            self.start_next(tx);
            return;
        }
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

    pub(crate) fn can_create(&self) -> bool { self.root.is_some() && self.create_form.is_none() }
    pub(crate) fn create_dialog_open(&self) -> bool { self.create_form.as_ref().is_some_and(|f| !f.cancelled) }

    pub(crate) fn begin_create(&mut self, directory: bool, tx: &mut Tx) {
        if !self.can_create() { return; }
        let root = self.root.clone().expect("chosen folder");
        let parent = self.tree.cursor().and_then(|id| self.tree.get(id)).and_then(|node|
            if node.dir { Some(node.path.clone()) } else { node.path.parent().map(std::path::Path::to_path_buf) })
            .unwrap_or_else(|| root.clone());
        let (send, receive) = mpsc::sync_channel(1);
        let wake = self.wake.clone();
        let label = scan::label(&parent);
        let started = std::thread::Builder::new().name("nomder-create-prepare".into()).spawn(move || {
            let result = create::Ticket::capture(root, parent).map_err(|e| format!("Cannot use this folder: {e}"));
            let _ = send.send(CreateReply::Prepared(result));
            if let Some(wake) = wake { wake(); }
        });
        self.create_form = Some(CreateForm {
            directory, name: TextEdit::new(""), parent_label: label, error: started.err().map(|e| e.to_string()),
            writing: false, cancelled: false, ticket: None, receiver: None, epoch: self.epoch,
        });
        let form = self.create_form.as_mut().unwrap();
        if form.error.is_none() { form.receiver = Some(receive); tx.wake_after(Duration::from_millis(30)); }
    }

    pub(crate) fn cancel_create(&mut self) {
        let Some(form) = self.create_form.as_mut() else { return };
        if form.writing { return; }
        if form.receiver.is_some() { form.cancelled = true; } else { self.create_form = None; }
    }

    pub(crate) fn submit_create(&mut self, tx: &mut Tx) {
        let Some(form) = self.create_form.as_mut().filter(|f| f.ready() && !f.cancelled && f.epoch == self.epoch) else { return };
        if form.name.is_composing() { return; }
        let name = match create::name(&form.name.text,form.directory) {
            Ok(name) => name,
            Err(e) => { form.error = Some(e.to_string()); return; }
        };
        let Some(ticket) = form.ticket.take() else { return };
        let directory = form.directory;
        let wake = self.wake.clone();
        let (send, receive) = mpsc::sync_channel(1);
        let started = std::thread::Builder::new().name("nomder-create-write".into()).spawn(move || {
            let result = ticket.create(&name,directory).map_err(|e| format!("Could not create: {e}"));
            let _ = send.send(CreateReply::Done(ticket,result));
            if let Some(wake) = wake { wake(); }
        });
        if let Err(e) = started { form.error = Some(e.to_string()); return; }
        form.error = None; form.writing = true; form.receiver = Some(receive);
        tx.wake_after(Duration::from_millis(30));
    }

    /// Returns a newly created Markdown path only for the current root.
    /// A folder creation refreshes its parent, but does not open a document tab.
    pub(crate) fn poll_create(&mut self, tx: &mut Tx) -> (bool, Option<PathBuf>) {
        let Some(form) = self.create_form.as_mut() else { return (false,None) };
        let Some(receiver) = form.receiver.as_ref() else { return (false,None) };
        let reply = match receiver.try_recv() {
            Ok(reply) => reply,
            Err(TryRecvError::Empty) => {
                if self.wake.is_none() { tx.wake_after(Duration::from_millis(30)); }
                return (false,None);
            }
            Err(TryRecvError::Disconnected) => {
                if form.cancelled { self.create_form = None; }
                else { form.receiver = None; form.writing = false; form.error = Some("Folder operation stopped.".into()); }
                return (true,None);
            }
        };
        if form.cancelled || form.epoch != self.epoch { self.create_form = None; return (true,None); }
        form.receiver = None; form.writing = false;
        match reply {
            CreateReply::Prepared(result) => match result {
                Ok(ticket) => { form.ticket = Some(ticket); tx.focus("files-create-name", true); }
                Err(message) => form.error = Some(message),
            }
            CreateReply::Done(ticket, Err(message)) => { form.ticket = Some(ticket); form.error = Some(message); }
            CreateReply::Done(_, Ok(path)) => {
                let directory = form.directory;
                self.create_form = None;
                if let Some(parent) = path.parent() {
                    // Select root/parent branch even if it was not expanded;
                    // do not force a scan of any unrelated directory.
                    fn lookup(tree:&TreeModel<Node>, parent:Option<&str>, path:&std::path::Path)->Option<String>{
                        for id in tree.children(parent) {
                            let Some(node)=tree.get(id)else{continue};
                            if node.dir && node.path==path{return Some(id.to_owned())}
                            if node.dir && path.starts_with(&node.path) {
                                if let Some(hit)=lookup(tree,Some(id),path){return Some(hit)}
                            }
                        }
                        None
                    }
                    if let Some(id)=lookup(&self.tree,None,parent) {
                        self.tree.expand_to(&id);
                        self.tree.set_expanded(&id,true);
                        self.expand(&id,tx);
                    }
                }
                self.notice = Some(if directory { "Folder created.".into() } else { "Markdown file created.".into() });
                return (true, (!directory).then_some(path));
            }
        }
        (true,None)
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
                Source::Branch { root, path, .. } | Source::Refresh { root, path, .. } => scan::list(&root, &path).map(|list| (root, list)),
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
        let changed = current && self.complete(job, result);
        self.start_next(tx);
        changed
    }

    fn complete(&mut self, job: Job, result: ScanResult) -> bool {
        if let Source::Refresh { id, path, .. } = &job.source {
            if &job.epoch != &self.epoch || !self.tree.get(id).is_some_and(|n| n.dir && n.path == *path && n.load == Load::Loaded) {
                return false;
            }
            return match result {
                Ok((_, listing)) => {
                    let clear = self.error_parent.as_deref() == Some(id);
                    if clear { self.error_parent = None; self.notice = None; }
                    self.reconcile(id, listing) || clear
                },
                Err(message) => {
                    // Never leave a vanished/unsafe branch sharing its stale children.
                    let old_notice = self.notice.clone();
                    let changed = self.tree.has_children(id) && self.reconcile(id, scan::Listing { entries: Vec::new(), limited: false });
                    let changed_notice = old_notice.as_ref() != Some(&message);
                    self.notice = Some(message);
                    self.error_parent = Some(id.clone());
                    changed || changed_notice
                }
            };
        }
        if let Source::Branch { id, path, .. } = &job.source {
            if !self.tree.get(id).is_some_and(|n| n.dir && n.path == *path && n.load == Load::Pending) { return false; }
        }
        let (root, list) = match result {
            Ok(result) => result,
            Err(message) => {
                if let Source::Branch { id, .. } = job.source {
                    if let Some(node) = self.tree.get_mut(&id) { node.load = Load::Unseen; }
                    self.tree.set_expanded(&id, false);
                }
                self.notice = Some(message);
                return true;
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
            Source::Refresh { .. } => unreachable!(),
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
            (root_job && empty).then(|| "This folder has no visible Markdown or text files.".into())
        };
        true
    }

    // Only directories that have already been read and are visible (or the root).
    // Closed descendants remain lazy. Bounds also keep native watch registrations finite.
    fn watched(&self) -> Vec<(String, PathBuf)> {
        fn visit(tree: &TreeModel<Node>, parent: Option<&str>, result: &mut Vec<(String, PathBuf)>) {
            for id in tree.children(parent) {
                let Some(node) = tree.get(id) else { continue };
                if node.dir && node.load == Load::Loaded && (parent.is_none() || tree.is_expanded(id)) {
                    result.push((id.to_owned(), node.path.clone()));
                    if tree.is_expanded(id) { visit(tree, Some(id), result); }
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

    pub(crate) fn refresh_notified(&mut self, ready: &HashSet<PathBuf>, tx: &mut Tx) {
        if ready.is_empty() { return; }
        for (id, path) in self.watched() {
            if ready.contains(&path) { self.queue_refresh(id, path); }
        }
        self.start_next(tx);
    }

    pub(crate) fn refresh_polling(&mut self, tx: &mut Tx) {
        let subscribed = self.watched();
        if subscribed.is_empty() { return; }
        // Fair bounded fallback: root and expanded branches, no recursive filesystem scan.
        for _ in 0..subscribed.len().min(2) {
            let index = self.poll_cursor % subscribed.len();
            self.poll_cursor = index + 1;
            self.queue_refresh(subscribed[index].0.clone(), subscribed[index].1.clone());
        }
        self.start_next(tx);
    }

    fn queue_refresh(&mut self, id: String, path: PathBuf) {
        let Some(root) = self.root.clone() else { return };
        let same = |job: &Job| job.epoch == self.epoch && match &job.source {
            Source::Branch { id: prior, .. } | Source::Refresh { id: prior, .. } => prior == &id,
            Source::Root(_) => false,
        };
        if self.queued.len() >= MAX_QUEUE || self.queued.iter().any(|job| same(job))
            || self.working.as_ref().is_some_and(|(job, _)| same(job)) { return; }
        self.queued.push_back(Job { epoch: self.epoch, source: Source::Refresh { root, path, id } });
    }

    // Rune's TreeModel owns focus and disclosure; it has no delete operation.
    // Rebuild only the bounded in-memory model, never enumerate descendants from disk.
    // Preserve IDs, data and expanded state of unchanged native path/type pairs.
    fn reconcile(&mut self, parent: &str, listing: scan::Listing) -> bool {
        let before: Vec<_> = self.tree.children(Some(parent)).filter_map(|id| self.tree.get(id)
            .map(|node| (id.to_owned(), node.path.clone(), node.dir))).collect();
        let need = listing.entries.len();
        if need == before.len() && listing.entries.iter().zip(&before)
            .all(|(e, (_, path, dir))| e.path == *path && e.dir == *dir) {
            return false;
        }
        let chosen = self.tree.cursor().map(str::to_owned);
        let mut ancestors = Vec::new();
        let mut cursor = chosen.as_deref();
        while let Some(id) = cursor {
            ancestors.push(id.to_owned());
            cursor = self.tree.parent(id);
        }
        let mut target = Vec::new();
        // Reserve unchanged subtrees and bound the new immediate entries.
        let old_subtree = self.tree.subtree(parent).count().saturating_sub(1);
        let retained: usize = before.iter().filter(|(_, path, dir)| listing.entries.iter().any(|entry| entry.path == *path && entry.dir == *dir))
            .map(|(id, _, _)| self.tree.subtree(id).count()).sum();
        let mut room = MAX_NODES.saturating_sub(self.tree.len().saturating_sub(old_subtree)).saturating_sub(retained);
        let mut truncated = listing.limited;
        for entry in listing.entries {
            let old = before.iter().find(|(_, p, dir)| *p == entry.path && *dir == entry.dir);
            let cost = usize::from(old.is_none());
            if cost > room { truncated = true; continue; }
            room -= cost;
            let (id, node) = if let Some((id, _, _)) = old {
                (id.clone(), self.tree.get(id).expect("retained entry").clone())
            } else {
                (self.key(), Node { path: entry.path, title: entry.title, dir: entry.dir, load: Load::Unseen })
            };
            target.push((id, node));
        }
        fn insert(tree: &mut TreeModel<Node>, old: &TreeModel<Node>, parent: Option<&str>, id: &str, node: Node,
            changed: &str, entries: &[(String, Node)]) {
            let dir = node.dir;
            if dir { tree.insert_branch(parent, id.to_owned(), node); }
            else { tree.insert(parent, id.to_owned(), node); }
            if !dir { return; }
            if id == changed {
                for (child, data) in entries { insert(tree, old, Some(id), child, data.clone(), changed, entries); }
            } else {
                for child in old.children(Some(id)) {
                    if let Some(data) = old.get(child) { insert(tree, old, Some(id), child, data.clone(), changed, entries); }
                }
            }
            tree.set_expanded(id, old.is_expanded(id));
        }
        let mut replacement = TreeModel::new().key("workspace-files-tree");
        for id in self.tree.children(None) {
            if let Some(data) = self.tree.get(id) {
                insert(&mut replacement, &self.tree, None, id, data.clone(), parent, &target);
            }
        }
        // Nearest surviving ancestor rather than selecting/opening a different file.
        if let Some(id) = ancestors.iter().find(|id| replacement.contains(id)) { replacement.select(id); }
        self.tree = replacement;
        self.notice = if truncated { Some("Showing a bounded folder list. Open a subfolder directly for more.".into()) }
            else { (need == 0 && self.tree.parent(parent).is_none()).then(|| "This folder has no visible Markdown or text files.".into()) };
        true
    }

    fn key(&mut self) -> String {
        self.next += 1;
        format!("files-{}-{}", self.epoch, self.next)
    }
}
