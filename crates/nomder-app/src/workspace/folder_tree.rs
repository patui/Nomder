//! Folder exploration state; independent of tabs, recent files, and settings.
mod scan;
mod create;

use nomder_core::folder_workspace::{self as saved, Root, Snapshot, Store};
use rune::{PointerPress, TextEdit, Tx, Waker};
use rune_kit::TreeModel;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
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
    pub(crate) import: bool,
    pub(crate) name: TextEdit,
    pub(crate) parent_label: String,
    pub(crate) error: Option<String>,
    pub(crate) writing: bool,
    pub(crate) cancelled: bool,
    ticket: Option<create::Ticket>,
    receiver: Option<Receiver<CreateReply>>,
    epoch: u64,
    root_id: String,
}
impl CreateForm {
    pub(crate) fn ready(&self) -> bool { self.ticket.is_some() && self.receiver.is_none() }
    pub(crate) fn preparing(&self) -> bool { self.receiver.is_some() && !self.writing }
}
enum CreateReply {
    Prepared(Result<create::Ticket, String>),
    Done(create::Ticket, Result<PathBuf, String>),
    Imported(create::ImportReport),
}

pub(crate) struct TrashPrompt {
    node_id:String,
    root_id:String,
    pub(crate) path:PathBuf,
    pub(crate) directory:bool,
    held:std::fs::File,
}

pub(crate) struct FolderTree {
    pub(crate) shown: bool,
    pub(crate) tree: TreeModel<Node>,
    pub(crate) notice: Option<String>,
    pub(crate) action_notice: Option<String>,
    pub(crate) persistence_error: Option<String>,
    pub(crate) create_form: Option<CreateForm>,
    pub(crate) menu_open: bool,
    pub(crate) context: Option<(String,PointerPress)>,
    pub(crate) trash: Option<TrashPrompt>,
    pub(crate) trash_running: bool,
    store: Store,
    pending_expanded: HashMap<PathBuf, BTreeSet<PathBuf>>,
    restore_cursor: Option<(PathBuf,PathBuf)>,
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
            shown: true, tree: TreeModel::new().key("workspace-files-tree"), notice: None, action_notice: None, persistence_error:None, create_form: None, menu_open: false, context:None, trash:None, trash_running:false,
            store: Store::default(), pending_expanded: HashMap::new(), restore_cursor: None, epoch: 0, next: 0, queued: VecDeque::new(), working: None, wake: None, poll_cursor: 0, error_parent: None,
        }
    }
}

impl FolderTree {
    pub(crate) fn set_waker(&mut self, wake: Waker) { self.wake = Some(wake); }

    pub(crate) fn begin(&mut self, selected: PathBuf, tx: &mut Tx) {
        self.shown = true;
        self.action_notice=None;
        let pending_roots=self.queued.iter().filter(|job| matches!(job.source,Source::Root(_))).count()
            +usize::from(self.working.as_ref().is_some_and(|(job,_)|matches!(job.source,Source::Root(_))));
        if self.tree.children(None).count()+pending_roots>=saved::MAX_ROOTS || self.queued.len()>=MAX_QUEUE || self.tree.len()>=MAX_NODES {
            self.notice=Some("The workspace folder limit was reached. Remove an unused folder first.".into());
            return;
        }
        self.notice = Some("Reading folder…".into());
        self.queued.push_back(Job { epoch: self.epoch, source: Source::Root(selected) });
        self.start_next(tx);
    }

    fn root_id(&self,id:&str)->Option<&str>{
        let mut cursor=self.tree.children(None).find(|root|*root==id);
        if cursor.is_some(){return cursor}
        cursor=self.tree.parent(id);
        while let Some(parent)=cursor{
            if let Some(next)=self.tree.parent(parent){cursor=Some(next)}else{return Some(parent)}
        }
        None
    }
    fn root_path(&self,id:&str)->Option<PathBuf>{self.root_id(id).and_then(|root|self.tree.get(root)).map(|node|node.path.clone())}
    fn target(&self)->Option<(String,PathBuf,PathBuf)>{
        let selected=self.tree.cursor().or_else(||{
            let mut roots=self.tree.children(None);let only=roots.next()?;roots.next().is_none().then_some(only)
        })?;
        let root_id=self.root_id(selected)?.to_owned();
        let root=self.tree.get(&root_id)?.path.clone();
        let node=self.tree.get(selected)?;
        let parent=if node.dir{node.path.clone()}else{node.path.parent()?.to_owned()};
        Some((root_id,root,parent))
    }
    pub(crate) fn root_count(&self)->usize{self.tree.children(None).count()}
    pub(crate) fn selected_root(&self)->Option<String>{self.target().map(|(id,_,_)|id)}
    pub(crate) fn is_root(&self,id:&str)->bool{self.tree.contains(id)&&self.tree.parent(id).is_none()}
    pub(crate) fn can_remove_root(&self)->bool{
        self.create_form.is_none() && self.trash.is_none() && !self.trash_running && !self.queued.iter().any(|j|matches!(j.source,Source::Root(_)))
            && !self.working.as_ref().is_some_and(|(j,_)|matches!(j.source,Source::Root(_)))
    }
    // Removing a root only detaches it from the workspace. Open documents,
    // history and disk bytes are not touched.
    pub(crate) fn remove_root(&mut self,id:&str)->bool{
        if !self.can_remove_root()||!self.is_root(id){return false}
        let path=self.tree.get(id).expect("existing root").path.clone();
        self.queued.retain(|j|match &j.source{
            Source::Branch{root,..}|Source::Refresh{root,..}=>root!=&path,
            Source::Root(p)=>p!=&path,
        });
        self.pending_expanded.remove(&path);
        if self.restore_cursor.as_ref().is_some_and(|(r,_)|r==&path){self.restore_cursor=None;}
        self.error_parent=None;
        let chosen=self.tree.cursor().map(str::to_owned);
        fn copy(old:&TreeModel<Node>,new:&mut TreeModel<Node>,parent:Option<&str>,id:&str){
            let Some(node)=old.get(id).cloned()else{return};
            if node.dir{
                new.insert_branch(parent,id.to_owned(),node);
                for child in old.children(Some(id)){copy(old,new,Some(id),child);}
                new.set_expanded(id,old.is_expanded(id));
            }else{new.insert(parent,id.to_owned(),node);}
        }
        let mut replacement=TreeModel::new().key("workspace-files-tree");
        for root in self.tree.children(None).filter(|r|*r!=id){copy(&self.tree,&mut replacement,None,root);}
        if let Some(cursor)=chosen.filter(|c|replacement.contains(c)){replacement.select(&cursor);}
        self.tree=replacement;
        self.action_notice=Some("Folder removed from workspace. Files on disk were not changed.".into());
        true
    }
    pub(crate) fn remove_selected_root(&mut self)->bool{
        self.selected_root().is_some_and(|id|self.remove_root(&id))
    }

    pub(crate) fn expand(&mut self, id: &str, tx: &mut Tx) {
        let Some(root) = self.root_path(id) else { return; };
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

    pub(crate) fn checked_node(&self,id:&str)->Result<(PathBuf,bool),String>{
        let root=self.root_path(id).ok_or("Folder is no longer in the workspace.")?;
        let node=self.tree.get(id).ok_or("File or folder is no longer listed.")?;
        scan::checked(&root,&node.path,node.dir).map(|path|(path,node.dir))
            .map_err(|_|"The selected path moved, is unavailable, or is now a link.".into())
    }
    pub(crate) fn root_is_nested_under(&self,path:&Path)->bool{
        self.tree.children(None).filter_map(|id|self.tree.get(id)).any(|n|n.path.starts_with(path))
    }
    pub(crate) fn prepare_trash(&mut self,id:&str)->Result<(),String>{
        if self.is_root(id)||self.create_dialog_open()||self.trash_running||self.trash.is_some(){return Err("Remove project roots from the workspace instead.".into())}
        let (path,directory)=self.checked_node(id)?;
        let root_id=self.root_id(id).ok_or("The workspace folder is unavailable.")?.to_owned();
        let held=create::capture_node(&path,directory).map_err(|e|e.to_string())?;
        self.trash=Some(TrashPrompt{node_id:id.to_owned(),root_id,path,directory,held});Ok(())
    }
    pub(crate) fn trash_node(&self)->Option<&str>{self.trash.as_ref().map(|p|p.node_id.as_str())}
    pub(crate) fn verified_trash(&mut self)->Result<(String,PathBuf),String>{
        let prompt=self.trash.take().ok_or("Trash confirmation is no longer open.")?;
        let (path,directory)=self.checked_node(&prompt.node_id)?;
        if path!=prompt.path||directory!=prompt.directory||self.root_id(&prompt.node_id)!=Some(prompt.root_id.as_str()){return Err("The selected item changed. Reopen its menu.".into())}
        create::same_node(&path,directory,&prompt.held).map_err(|e|e.to_string())?;
        drop(prompt.held);
        Ok((prompt.root_id,path))
    }
    pub(crate) fn finish_trash(&mut self,root_id:&str,path:&Path,result:Result<(),String>,tx:&mut Tx){
        self.trash_running=false;
        match result{
            Ok(())=>{if let Some(parent)=path.parent(){self.refresh_parent(root_id,parent,tx);}self.action_notice=Some("Moved to Trash.".into());}
            Err(error)=>self.action_notice=Some(format!("Could not move to Trash: {error}")),
        }
    }

    pub(crate) fn checked_file(&self, id: &str) -> Result<PathBuf, String> {
        let root = self.root_path(id).ok_or("Open a folder first.")?;
        let node = self.tree.get(id).filter(|n| !n.dir).ok_or("Choose a Markdown or text file.")?;
        scan::checked(&root, &node.path, false)
            .map_err(|_| "The file moved, is unavailable, or is now a link. Open the folder again.".into())
    }

    pub(crate) fn can_create(&self) -> bool { self.target().is_some() && self.create_form.is_none() && self.trash.is_none() && !self.trash_running }
    pub(crate) fn create_dialog_open(&self) -> bool { self.create_form.as_ref().is_some_and(|f| !f.cancelled) }

    pub(crate) fn begin_create(&mut self, directory: bool, tx: &mut Tx) {
        if !self.can_create() { return; }
        self.action_notice=None;
        let Some((root_id,root,parent))=self.target()else{return};
        let (send, receive) = mpsc::sync_channel(1);
        let wake = self.wake.clone();
        let label = scan::label(&parent);
        let started = std::thread::Builder::new().name("nomder-create-prepare".into()).spawn(move || {
            let result = create::Ticket::capture(root, parent).map_err(|e| format!("Cannot use this folder: {e}"));
            let _ = send.send(CreateReply::Prepared(result));
            if let Some(wake) = wake { wake(); }
        });
        self.create_form = Some(CreateForm {
            directory, import: false, name: TextEdit::new(""), parent_label: label, error: started.err().map(|e| e.to_string()),
            writing: false, cancelled: false, ticket: None, receiver: None, epoch: self.epoch, root_id,
        });
        let form = self.create_form.as_mut().unwrap();
        if form.error.is_none() { form.receiver = Some(receive); tx.wake_after(Duration::from_millis(30)); }
    }

    pub(crate) fn begin_import(&mut self,tx:&mut Tx){
        if !self.can_create(){return}
        self.begin_create(false,tx);
        if let Some(form)=&mut self.create_form{form.import=true;}
    }

    /// Instance identity of the open Import dialog, for its picker receipt.
    pub(crate) fn import_owner(&self) -> Option<(u64, String)> {
        self.create_form.as_ref()
            .filter(|f| f.import && !f.cancelled && f.epoch == self.epoch && self.tree.contains(&f.root_id))
            .map(|f| (f.epoch, f.root_id.clone()))
    }

    pub(crate) fn submit_import(&mut self,mut paths:Vec<PathBuf>,tx:&mut Tx){
        let Some(form)=self.create_form.as_mut().filter(|f|f.import&&f.ready()&&!f.cancelled&&self.tree.contains(&f.root_id))else{return};
        if paths.is_empty(){return}
        if paths.len()>128{
            form.error=Some("Choose up to 128 Markdown files in one import.".into());return
        }
        let mut seen=HashSet::new();paths.retain(|p|seen.insert(p.clone()));
        if paths.iter().any(|p|!p.is_absolute()||!nomder_core::files::markdown_path(p)){
            form.error=Some("Choose only existing Markdown or text files.".into());return
        }
        let Some(ticket)=form.ticket.take()else{return};
        let wake=self.wake.clone();let (send,receive)=mpsc::sync_channel(1);
        let worker=std::thread::Builder::new().name("nomder-import".into()).spawn(move||{
            let result=ticket.import_files(paths);
            let _=send.send(CreateReply::Imported(result));
            if let Some(wake)=wake{wake();}
        });
        if let Err(e)=worker{form.error=Some(e.to_string());return}
        form.receiver=Some(receive);form.writing=true;form.error=None;
        tx.wake_after(Duration::from_millis(30));
    }

    pub(crate) fn cancel_create(&mut self) {
        let Some(form) = self.create_form.as_mut() else { return };
        if form.writing { return; }
        if form.receiver.is_some() { form.cancelled = true; } else { self.create_form = None; }
    }

    pub(crate) fn submit_create(&mut self, tx: &mut Tx) {
        let Some(form) = self.create_form.as_mut().filter(|f| !f.import && f.ready() && !f.cancelled && f.epoch == self.epoch && self.tree.contains(&f.root_id)) else { return };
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
        if form.cancelled || form.epoch != self.epoch || !self.tree.contains(&form.root_id) { self.create_form = None; return (true,None); }
        form.receiver = None; form.writing = false;
        match reply {
            CreateReply::Prepared(result) => match result {
                Ok(ticket) => { form.ticket = Some(ticket); tx.focus(if form.import{"files-import-choose"}else{"files-create-name"}, true); }
                Err(message) => form.error = Some(message),
            }
            CreateReply::Done(ticket, Err(message)) => { form.ticket = Some(ticket); form.error = Some(message); }
            CreateReply::Done(_, Ok(path)) => {
                let directory = form.directory;let root_id=form.root_id.clone();
                self.create_form = None;
                if let Some(parent)=path.parent(){self.refresh_parent(&root_id,parent,tx);}
                self.notice = Some(if directory { "Folder created.".into() } else { "Markdown file created.".into() });
                return (true, (!directory).then_some(path));
            }
            CreateReply::Imported(report)=>{
                let root_id=form.root_id.clone();self.create_form=None;
                if report.imported>0{self.refresh_parent(&root_id,&report.parent,tx);}
                let mut message=format!("Imported {} file(s).",report.imported);
                if report.failed>0{
                    message.push_str(&format!(" {} not imported.",report.failed));
                    if let Some(error)=report.first_error{message.push(' ');message.push_str(&error);}
                }
                self.action_notice=Some(message);
            }
        }
        (true,None)
    }

    fn refresh_parent(&mut self,root_id:&str,parent:&Path,tx:&mut Tx){
        fn lookup(tree:&TreeModel<Node>, parent:Option<&str>, path:&Path)->Option<String>{
            for id in tree.children(parent){
                let Some(node)=tree.get(id)else{continue};
                if node.dir&&node.path==path{return Some(id.to_owned())}
                if node.dir&&path.starts_with(&node.path){
                    if let Some(hit)=lookup(tree,Some(id),path){return Some(hit)}
                }
            }
            None
        }
        let id=self.tree.get(root_id).filter(|n|n.path==parent).map(|_|root_id.to_owned())
            .or_else(||lookup(&self.tree,Some(root_id),parent));
        if let Some(id)=id{
            self.tree.expand_to(&id);
            self.tree.set_expanded(&id,true);
            self.expand(&id,tx);
        }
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
                    if let Some(root)=self.root_path(&id) {
                        if let Some(node)=self.tree.get(&id) {
                            if let Ok(rel)=node.path.strip_prefix(&root) {
                                if let Some(pending)=self.pending_expanded.get_mut(&root){pending.remove(rel);}
                            }
                        }
                    }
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
                let existing=self.tree.children(None).find(|id|self.tree.get(id).is_some_and(|n|same_root(&n.path,&root))).map(str::to_owned);
                if let Some(existing)=existing{
                    self.tree.select(&existing);
                    self.pending_expanded.entry(root.clone()).or_default().insert(PathBuf::new());
                    self.notice=Some("This folder is already in the workspace.".into());
                    return true;
                }
                if self.root_count()>=saved::MAX_ROOTS||self.tree.len()>=MAX_NODES{
                    self.notice=Some("Workspace folder limit reached.".into());return true
                }
                let id = self.key();
                let title = scan::label(&root);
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
        if root_job { self.tree.set_expanded(&id, true); self.tree.select(&id); self.restore_cursor=None; }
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
        let Some(root) = self.root_path(&id) else { return };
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

    /// Returns the single Files workspace visibility. Legacy states stored one
    /// bit per mode group (Preview vs Editor/Split); they migrate to visible
    /// only when both were visible, so a sidebar the user had hidden in either
    /// group never pops back open (#51).
    pub(crate) fn restore_workspace(&mut self,store:Store)->bool{
        let value=store.value().clone();
        self.persistence_error=store.error().map(|error|format!("Could not read folder workspace: {error}"));
        use crate::diagnostics::{Event,Trace};
        Trace::default().emit(if self.persistence_error.is_some(){Event::WorkspaceReadFailed}else{Event::WorkspaceLoaded},value.roots.len() as u64);
        self.store=store;
        let visibility=value.reading_visible&&value.editing_visible;
        self.restore_cursor=value.selected;
        for root in value.roots{
            let id=self.key();
            let title=scan::label(&root.path);
            self.pending_expanded.insert(root.path.clone(),root.expanded.into_iter().collect());
            self.tree.insert_branch(None,id,Node{path:root.path,title,dir:true,load:Load::Unseen});
        }
        visibility
    }
    /// Mounts `<Documents>/Nomder` once, on a genuine first-ever launch.
    /// `documents` is the resolved Documents directory (`None` disables it).
    /// Returns whether the default folder was mounted.
    pub(crate) fn initialize_default_folder(&mut self,documents:Option<PathBuf>,visible:bool)->bool{
        use super::default_folder as default;
        let Some(state)=self.store.file().and_then(Path::parent).map(Path::to_owned)else{return false};
        if self.store.error().is_some(){return false}
        if default::marker_present(&state){return false}
        if self.store.existed()||self.root_count()>0{
            // Existing profile (or roots already mounted): never add the default later.
            let _=default::write_marker(&state);
            return false
        }
        let Some(documents)=documents else{return false};
        let folder=default::default_folder(&documents);
        if let Err(error)=default::ensure_folder(&folder){
            self.notice=Some(format!("Could not create the default folder {}: {error}",folder.display()));
            return false
        }
        let path=std::fs::canonicalize(&folder).unwrap_or(folder);
        let id=self.key();
        let title=scan::label(&path);
        self.pending_expanded.insert(path.clone(),std::iter::once(PathBuf::new()).collect());
        self.tree.insert_branch(None,id,Node{path,title,dir:true,load:Load::Unseen});
        self.persist_workspace(visible,visible);
        // Only record initialization once the mounted root is durable, so a failed
        // save can retry on the next launch instead of silently losing the folder.
        if self.persistence_error.is_none(){let _=default::write_marker(&state);}
        true
    }
    pub(crate) fn user_selected(&mut self){self.restore_cursor=None;}
    pub(crate) fn collapsed(&mut self,id:&str){
        if let Some(root)=self.root_path(id){
            if let Some(node)=self.tree.get(id){
                if let Ok(relative)=node.path.strip_prefix(&root){
                    if let Some(pending)=self.pending_expanded.get_mut(&root){pending.remove(relative);}
                }
            }
        }
    }
    // Pending saved expansion is consumed only when the Files workspace is
    // visible and the containing branch is already loaded.
    pub(crate) fn resume_restore(&mut self,tx:&mut Tx)->bool{
        if self.pending_expanded.values().all(|s|s.is_empty())&&self.restore_cursor.is_none(){return false}
        fn visit(tree:&TreeModel<Node>,parent:Option<&str>,visible:&mut Vec<String>){
            for id in tree.children(parent){
                visible.push(id.to_owned());
                if tree.is_expanded(id){visit(tree,Some(id),visible);}
            }
        }
        let mut ids=Vec::new();visit(&self.tree,None,&mut ids);let mut changed=false;
        for id in ids{
            let Some(root)=self.root_path(&id)else{continue};
            let Some(node)=self.tree.get(&id)else{continue};
            let Ok(relative)=node.path.strip_prefix(&root)else{continue};
            let relative=relative.to_owned();
            if self.restore_cursor.as_ref().is_some_and(|(r,p)|r==&root&&p==&relative){
                self.tree.select(&id);self.restore_cursor=None;changed=true;
            }
            let Some(node)=self.tree.get(&id)else{continue};
            if !node.dir||!self.pending_expanded.get(&root).is_some_and(|p|p.contains(&relative)){continue}
            match node.load{
                Load::Unseen if self.queued.len()<MAX_QUEUE&&self.tree.len()<MAX_NODES=>{
                    self.tree.set_expanded(&id,true);self.expand(&id,tx);changed=true;
                }
                Load::Loaded=>{
                    self.pending_expanded.get_mut(&root).expect("pending root").remove(&relative);
                    if !self.tree.is_expanded(&id){self.tree.set_expanded(&id,true);changed=true;}
                }
                _=>{}
            }
        }
        changed
    }

    pub(crate) fn persist_workspace(&mut self,reading_visible:bool,editing_visible:bool)->bool{
        let mut roots=Vec::new();
        for id in self.tree.children(None){
            let Some(root)=self.tree.get(id)else{continue};
            let path=root.path.clone();
            let mut expanded=self.pending_expanded.get(&path).cloned().unwrap_or_default();
            fn collect(tree:&TreeModel<Node>,id:&str,root:&Path,out:&mut BTreeSet<PathBuf>){
                if tree.is_expanded(id){
                    if let Some(n)=tree.get(id){if let Ok(rel)=n.path.strip_prefix(root){out.insert(rel.to_owned());}}
                }
                for child in tree.children(Some(id)){collect(tree,child,root,out);}
            }
            collect(&self.tree,id,&path,&mut expanded);
            roots.push(Root{path,expanded:expanded.into_iter().collect()});
        }
        let selected=self.tree.cursor().and_then(|id|{
            let root=self.root_path(id)?;let relative=self.tree.get(id)?.path.strip_prefix(&root).ok()?.to_owned();
            Some((root,relative))
        }).or_else(||self.restore_cursor.clone());
        let value=Snapshot{roots,selected,reading_visible,editing_visible};
        if self.store.value()==&value{return false}
        let count=value.roots.len() as u64;
        use crate::diagnostics::{Event,Trace};
        if let Err(error)=self.store.save(value){
            let message=format!("Workspace not saved: {error}");
            let changed=self.persistence_error.as_ref()!=Some(&message);
            self.persistence_error=Some(message);
            if changed{Trace::default().emit(Event::WorkspaceSaveFailed,count);}
            return changed
        }
        Trace::default().emit(Event::WorkspaceSaved,count);
        self.persistence_error.take().is_some()
    }

    fn key(&mut self) -> String {
        self.next += 1;
        format!("files-{}-{}", self.epoch, self.next)
    }
}

fn same_root(a:&Path,b:&Path)->bool{
    #[cfg(windows)]
    {a.as_os_str().eq_ignore_ascii_case(b.as_os_str())}
    #[cfg(not(windows))]
    {a==b}
}
