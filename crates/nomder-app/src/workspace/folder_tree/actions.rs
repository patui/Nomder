//! Create, Import, and Trash operations on `FolderTree`.
use super::{CreateForm, CreateReply, FolderTree, TrashPrompt, create, scan};
use rune::{TextEdit, Tx};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, TryRecvError};
use std::time::Duration;

impl FolderTree {
    pub(crate) fn checked_node(&self, id: &str) -> Result<(PathBuf, bool), String> {
        let root = self.root_path(id).ok_or("Folder is no longer in the workspace.")?;
        let node = self.tree.get(id).ok_or("File or folder is no longer listed.")?;
        scan::checked(&root, &node.path, node.dir)
            .map(|path| (path, node.dir))
            .map_err(|_| "The selected path moved, is unavailable, or is now a link.".into())
    }

    pub(crate) fn root_is_nested_under(&self, path: &Path) -> bool {
        self.tree
            .children(None)
            .filter_map(|id| self.tree.get(id))
            .any(|n| n.path.starts_with(path))
    }

    pub(crate) fn prepare_trash(&mut self, id: &str) -> Result<(), String> {
        if self.is_root(id)
            || self.create_dialog_open()
            || self.trash_running
            || self.trash.is_some()
        {
            return Err("Remove project roots from the workspace instead.".into());
        }
        let (path, directory) = self.checked_node(id)?;
        let root_id = self
            .root_id(id)
            .ok_or("The workspace folder is unavailable.")?
            .to_owned();
        let held = create::capture_node(&path, directory).map_err(|e| e.to_string())?;
        self.trash = Some(TrashPrompt { node_id: id.to_owned(), root_id, path, directory, held });
        Ok(())
    }

    pub(crate) fn trash_node(&self) -> Option<&str> {
        self.trash.as_ref().map(|p| p.node_id.as_str())
    }

    pub(crate) fn verified_trash(&mut self) -> Result<(String, PathBuf), String> {
        let prompt = self.trash.take().ok_or("Trash confirmation is no longer open.")?;
        let (path, directory) = self.checked_node(&prompt.node_id)?;
        if path != prompt.path
            || directory != prompt.directory
            || self.root_id(&prompt.node_id) != Some(prompt.root_id.as_str())
        {
            return Err("The selected item changed. Reopen its menu.".into());
        }
        create::same_node(&path, directory, &prompt.held).map_err(|e| e.to_string())?;
        drop(prompt.held);
        Ok((prompt.root_id, path))
    }

    pub(crate) fn finish_trash(
        &mut self,
        root_id: &str,
        path: &Path,
        result: Result<(), String>,
        tx: &mut Tx,
    ) {
        self.trash_running = false;
        match result {
            Ok(()) => {
                if let Some(parent) = path.parent() {
                    self.refresh_parent(root_id, parent, tx);
                }
                self.action_notice = Some("Moved to Trash.".into());
            }
            Err(error) => self.action_notice = Some(format!("Could not move to Trash: {error}")),
        }
    }

    pub(crate) fn checked_file(&self, id: &str) -> Result<PathBuf, String> {
        let root = self.root_path(id).ok_or("Open a folder first.")?;
        let node = self
            .tree
            .get(id)
            .filter(|n| !n.dir)
            .ok_or("Choose a Markdown or text file.")?;
        scan::checked(&root, &node.path, false).map_err(|_| {
            "The file moved, is unavailable, or is now a link. Open the folder again.".into()
        })
    }

    pub(crate) fn can_create(&self) -> bool {
        self.target().is_some()
            && self.create_form.is_none()
            && self.trash.is_none()
            && !self.trash_running
    }

    pub(crate) fn create_dialog_open(&self) -> bool {
        self.create_form.as_ref().is_some_and(|f| !f.cancelled)
    }

    pub(crate) fn begin_create(&mut self, directory: bool, tx: &mut Tx) {
        if !self.can_create() {
            return;
        }
        self.action_notice = None;
        let Some((root_id, root, parent)) = self.target() else { return };
        let (send, receive) = mpsc::sync_channel(1);
        let wake = self.wake.clone();
        let label = scan::label(&parent);
        let started = std::thread::Builder::new()
            .name("nomder-create-prepare".into())
            .spawn(move || {
                let result = create::Ticket::capture(root, parent)
                    .map_err(|e| format!("Cannot use this folder: {e}"));
                let _ = send.send(CreateReply::Prepared(result));
                if let Some(wake) = wake {
                    wake();
                }
            });
        self.create_form = Some(CreateForm {
            directory,
            import: false,
            name: TextEdit::new(""),
            parent_label: label,
            error: started.err().map(|e| e.to_string()),
            writing: false,
            cancelled: false,
            ticket: None,
            receiver: None,
            epoch: self.epoch,
            root_id,
        });
        let form = self.create_form.as_mut().unwrap();
        if form.error.is_none() {
            form.receiver = Some(receive);
            tx.wake_after(Duration::from_millis(30));
        }
    }

    pub(crate) fn begin_import(&mut self, tx: &mut Tx) {
        if !self.can_create() {
            return;
        }
        self.begin_create(false, tx);
        if let Some(form) = &mut self.create_form {
            form.import = true;
        }
    }

    /// Instance identity of the open Import dialog, for its picker receipt.
    pub(crate) fn import_owner(&self) -> Option<(u64, String)> {
        self.create_form
            .as_ref()
            .filter(|f| {
                f.import && !f.cancelled && f.epoch == self.epoch && self.tree.contains(&f.root_id)
            })
            .map(|f| (f.epoch, f.root_id.clone()))
    }

    pub(crate) fn submit_import(&mut self, mut paths: Vec<PathBuf>, tx: &mut Tx) {
        let Some(form) = self.create_form.as_mut().filter(|f| {
            f.import && f.ready() && !f.cancelled && self.tree.contains(&f.root_id)
        }) else {
            return;
        };
        if paths.is_empty() {
            return;
        }
        if paths.len() > 128 {
            form.error = Some("Choose up to 128 Markdown files in one import.".into());
            return;
        }
        let mut seen = HashSet::new();
        paths.retain(|p| seen.insert(p.clone()));
        if paths
            .iter()
            .any(|p| !p.is_absolute() || !nomder_core::files::markdown_path(p))
        {
            form.error = Some("Choose only existing Markdown or text files.".into());
            return;
        }
        let Some(ticket) = form.ticket.take() else { return };
        let wake = self.wake.clone();
        let (send, receive) = mpsc::sync_channel(1);
        let worker = std::thread::Builder::new().name("nomder-import".into()).spawn(move || {
            let result = ticket.import_files(paths);
            let _ = send.send(CreateReply::Imported(result));
            if let Some(wake) = wake {
                wake();
            }
        });
        if let Err(e) = worker {
            form.error = Some(e.to_string());
            return;
        }
        form.receiver = Some(receive);
        form.writing = true;
        form.error = None;
        tx.wake_after(Duration::from_millis(30));
    }

    pub(crate) fn cancel_create(&mut self) {
        let Some(form) = self.create_form.as_mut() else { return };
        if form.writing {
            return;
        }
        if form.receiver.is_some() {
            form.cancelled = true;
        } else {
            self.create_form = None;
        }
    }

    pub(crate) fn submit_create(&mut self, tx: &mut Tx) {
        let Some(form) = self.create_form.as_mut().filter(|f| {
            !f.import
                && f.ready()
                && !f.cancelled
                && f.epoch == self.epoch
                && self.tree.contains(&f.root_id)
        }) else {
            return;
        };
        if form.name.is_composing() {
            return;
        }
        let name = match create::name(&form.name.text, form.directory) {
            Ok(name) => name,
            Err(e) => {
                form.error = Some(e.to_string());
                return;
            }
        };
        let Some(ticket) = form.ticket.take() else { return };
        let directory = form.directory;
        let wake = self.wake.clone();
        let (send, receive) = mpsc::sync_channel(1);
        let started =
            std::thread::Builder::new().name("nomder-create-write".into()).spawn(move || {
                let result = ticket
                    .create(&name, directory)
                    .map_err(|e| format!("Could not create: {e}"));
                let _ = send.send(CreateReply::Done(ticket, result));
                if let Some(wake) = wake {
                    wake();
                }
            });
        if let Err(e) = started {
            form.error = Some(e.to_string());
            return;
        }
        form.error = None;
        form.writing = true;
        form.receiver = Some(receive);
        tx.wake_after(Duration::from_millis(30));
    }

    /// Returns a newly created Markdown path only for the current root.
    /// A folder creation refreshes its parent, but does not open a document tab.
    pub(crate) fn poll_create(&mut self, tx: &mut Tx) -> (bool, Option<PathBuf>) {
        let Some(form) = self.create_form.as_mut() else { return (false, None) };
        let Some(receiver) = form.receiver.as_ref() else { return (false, None) };
        let reply = match receiver.try_recv() {
            Ok(reply) => reply,
            Err(TryRecvError::Empty) => {
                if self.wake.is_none() {
                    tx.wake_after(Duration::from_millis(30));
                }
                return (false, None);
            }
            Err(TryRecvError::Disconnected) => {
                if form.cancelled {
                    self.create_form = None;
                } else {
                    form.receiver = None;
                    form.writing = false;
                    form.error = Some("Folder operation stopped.".into());
                }
                return (true, None);
            }
        };
        if form.cancelled || form.epoch != self.epoch || !self.tree.contains(&form.root_id) {
            self.create_form = None;
            return (true, None);
        }
        form.receiver = None;
        form.writing = false;
        match reply {
            CreateReply::Prepared(result) => match result {
                Ok(ticket) => {
                    form.ticket = Some(ticket);
                    tx.focus(
                        if form.import { "files-import-choose" } else { "files-create-name" },
                        true,
                    );
                }
                Err(message) => form.error = Some(message),
            },
            CreateReply::Done(ticket, Err(message)) => {
                form.ticket = Some(ticket);
                form.error = Some(message);
            }
            CreateReply::Done(_, Ok(path)) => {
                let directory = form.directory;
                let root_id = form.root_id.clone();
                self.create_form = None;
                if let Some(parent) = path.parent() {
                    self.refresh_parent(&root_id, parent, tx);
                }
                self.notice = Some(if directory {
                    "Folder created.".into()
                } else {
                    "Markdown file created.".into()
                });
                return (true, (!directory).then_some(path));
            }
            CreateReply::Imported(report) => {
                let root_id = form.root_id.clone();
                self.create_form = None;
                if report.imported > 0 {
                    self.refresh_parent(&root_id, &report.parent, tx);
                }
                let mut message = format!("Imported {} file(s).", report.imported);
                if report.failed > 0 {
                    message.push_str(&format!(" {} not imported.", report.failed));
                    if let Some(error) = report.first_error {
                        message.push(' ');
                        message.push_str(&error);
                    }
                }
                self.action_notice = Some(message);
            }
        }
        (true, None)
    }
}
