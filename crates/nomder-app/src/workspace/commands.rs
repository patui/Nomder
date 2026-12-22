use super::{Close, Document, Mode, State};
use nomder_core::files::{MARKDOWN_EXTENSIONS, canonical_destination, markdown_path, save_disk};
use rune::{FileDialogOptions, Tx};
use std::path::PathBuf;

const READ_ONLY: &str =
    "This large file is open read-only. Editing and saving are limited to 16 MiB.";

const SAVE_TYPE_ERROR: &str =
    "Choose a Markdown or text extension: .md, .markdown, .mdown, or .txt.";

pub(super) fn markdown_dialog_options(title: &str, file_name: Option<String>) -> FileDialogOptions {
    FileDialogOptions {
        title: title.into(),
        filters: vec![(
            "Markdown and text".into(),
            MARKDOWN_EXTENSIONS.into_iter().map(str::to_owned).collect(),
        )],
        file_name,
        ..Default::default()
    }
}

impl State {
    pub(crate) fn go_to_page(&mut self, requested: Option<usize>, tx: &mut Tx) {
        let Some(d) = self.active_doc_mut() else {
            return;
        };
        let Some(r) = &mut d.large else { return };
        let Some(page) = requested.or_else(|| r.jump.text.trim().parse().ok()) else {
            self.status = "Type a page number and press Enter.".into();
            return;
        };
        if !(1..=r.pages.len()).contains(&page) {
            self.status = format!("Choose a page between 1 and {}.", r.pages.len());
            return;
        }
        if let Err(error) = d.load_reader_page(page - 1) {
            self.status = error;
            return;
        }
        d.reading_position.session = None;
        let id = d.id;
        self.status.clear();
        self.search_index = None;
        tx.scroll_to_instant(format!("scroll-{id}"), 0., 0.);
    }

    pub(crate) fn show_recent(&mut self, tx: &mut Tx) {
        self.menu = false;
        self.tab_context = None;
        self.recent_menu = true;
        if !self.recent.paths().is_empty() {
            tx.focus("recent-item-0", true);
        }
    }

    pub(crate) fn persist_recent(&mut self) {
        if let Err(err) = self.recent.save() {
            if self.status.is_empty() {
                self.status = format!("Recent files could not be saved: {err}");
            }
        }
    }

    pub(crate) fn open_recent(&mut self, path: PathBuf, tx: &mut Tx) {
        self.recent_menu = false;
        if let Some(i) = self
            .docs
            .iter()
            .position(|d| d.path.as_deref() == Some(&path))
        {
            self.activate_tab(self.docs[i].id);
            if self.recent.remember(&path) {
                self.persist_recent();
            }
            tx.scroll_into_view(format!("tab-{}", self.docs[i].id));
        } else if path.try_exists().is_ok_and(|exists| !exists) {
            self.recent.remove(&path);
            self.status = format!("File no longer exists: {}", path.display());
            self.persist_recent();
        } else {
            self.open(&[path]);
            self.reveal_active_tab(tx);
        }
    }

    pub(crate) fn clear_recent(&mut self) {
        self.recent_menu = false;
        self.recent.clear();
        self.status.clear();
        self.persist_recent();
    }

    pub(crate) fn defer_exit_if_dirty(&mut self) -> bool {
        self.persist_session();
        self.menu = false;
        self.recent_menu = false;
        self.tab_context = None;
        if self.autosave && self.flush_autosave() {
            return false;
        }
        if self.docs.iter().any(Document::dirty) {
            self.pending_close = Some(Close::Window);
            true
        } else {
            false
        }
    }

    /// App-owned Exit and titlebar Close both make the same decision immediately. Do
    /// not round-trip through host quit consent for an action we already handle here.
    pub(crate) fn request_exit(&mut self, tx: &mut Tx) {
        if !self.defer_exit_if_dirty() {
            tx.quit();
        }
    }

    pub(crate) fn save_at(&mut self, i: usize, path: PathBuf) -> Result<(), String> {
        if self.docs[i].large.is_some() {
            return Err(READ_ONLY.into());
        }
        if !self.docs[i].resident() {
            return Err("Cannot save a document that has not been opened.".into());
        }
        if !markdown_path(&path) {
            return Err(SAVE_TYPE_ERROR.into());
        }
        let path = canonical_destination(&path)?;
        if !markdown_path(&path) {
            return Err(SAVE_TYPE_ERROR.into());
        }
        if self
            .docs
            .iter()
            .enumerate()
            .any(|(j, d)| j != i && d.path.as_ref() == Some(&path))
        {
            return Err("That file is already open in another tab".into());
        }
        let d = &mut self.docs[i];
        let same_file = d.path.as_ref() == Some(&path);
        let baseline = same_file.then_some((d.saved.as_str(), d.bom));
        let (modified, len) = save_disk(&path, &d.editor().text, d.bom, baseline)?;
        d.mark_editor_saved();
        d.modified = modified;
        d.len = len;
        d.path = Some(path.clone());
        d.recovered_title = None;
        d.untitled = None;
        d.autosave_due = None;
        d.autosave_note = None;
        d.disk_changed = false;
        self.remove_draft_at(i);
        self.image_handles.borrow_mut().clear();
        if !same_file {
            self.sync_file_watch();
        }
        if !same_file && self.recent.remember(&path) {
            // Do not turn a successful document save into a failed save when
            // the local history directory is unwritable.
            if let Err(err) = self.recent.save() {
                eprintln!("nomder: could not store recent files: {err}");
            }
        }
        Ok(())
    }

    pub(super) fn save_dialog_at(&mut self, i: usize, mut path: PathBuf) -> Result<(), String> {
        if path.extension().is_none() {
            path.set_extension("md");
        }
        self.save_at(i, path)
    }

    pub(crate) fn save(&mut self, tx: &mut Tx, copy: bool) {
        self.menu = false;
        let Some(d) = self.active_doc() else { return };
        let id = d.id;
        if d.large.is_some() {
            self.status = READ_ONLY.into();
            return;
        }
        if let Some(path) = d.path.clone().filter(|_| !copy) {
            if !d.dirty() {
                return;
            }
            self.status = self.save_at(self.active_index().expect("active document"), path).err().unwrap_or_default();
            return;
        }
        let file_name = if let Some(tab) = d.untitled {
            super::untitled::name(tab)
        } else if copy {
            "Untitled.md".into()
        } else {
            d.title()
        };
        self.hold_save_dialog(id);
        tx.save_file(
            markdown_dialog_options("Save Markdown", Some(file_name)),
            move |s: &mut State, result, _| {
                s.release_save_dialog(id);
                if let Some(i) = s.docs.iter().position(|d| d.id == id) {
                    match result {
                        Ok(Some(path)) => {
                            s.status = s.save_dialog_at(i, path).err().unwrap_or_default();
                        }
                        Err(e) => s.status = e.to_string(),
                        _ => {}
                    }
                }
            },
        );
    }
    pub(crate) fn set_mode(&mut self, mode: Mode, tx: &mut Tx) {
        let Some(d) = self.active_doc_mut() else {
            return;
        };
        if d.large.is_some() && mode.editor() {
            self.status = READ_ONLY.into();
            return;
        }
        d.sync_mode(mode);
        self.search_index = None;
        if mode.editor() {
            tx.focus("input", false);
        }
    }
    pub(crate) fn request_close(&mut self, i: usize) {
        let Some(doc) = self.docs.get(i) else { return };
        if doc.dirty() && !(self.autosave && self.auto_commit(i)) {
            self.pending_close = Some(Close::Tab(self.docs[i].id));
        } else {
            match self.prepare_untitled_close(i, true) {
                Ok(backup) => {
                    let untitled = self.docs[i].untitled.is_some();
                    self.close(i);
                    if untitled {
                        self.persist_session();
                    }
                    if let Some(path) = backup {
                        self.status = format!("Closed draft backed up at {}", path.display());
                    }
                }
                Err(err) => {
                    self.status =
                        format!("Could not close the draft safely: {err}. The tab remains open.")
                }
            }
        }
    }

    pub(crate) fn discard_tab(&mut self, i: usize) {
        match self.prepare_untitled_close(i, false) {
            Ok(_) => {
                let untitled = self.docs[i].untitled.is_some();
                self.remove_draft_at(i);
                self.close(i);
                if untitled {
                    self.persist_session();
                }
            }
            Err(err) => {
                self.status = format!("Could not discard the draft: {err}. The tab remains open.")
            }
        }
    }

    pub(crate) fn new_tab(&mut self, tx: &mut Tx) {
        self.tab_drag.cancel();
        self.add_untitled(None);
        self.menu = false;
        self.set_mode(Mode::Editor, tx);
        self.reveal_active_tab(tx);
    }
}
pub(crate) fn open_dialog(s: &mut State, tx: &mut Tx) {
    s.menu = false;
    if s.file_picker_is_open() {
        return;
    }
    s.open_picker_pending = true;
    let opts = markdown_dialog_options("Open Markdown", None);
    tx.open_files(opts, |s: &mut State, result, tx| {
        s.open_picker_pending = false;
        match result {
            Ok(Some(paths)) => {
                s.open(&paths);
                s.reveal_active_tab(tx);
            }
            Ok(None) => {}
            Err(e) => s.status = format!("Could not open the file picker: {e}. Drag a Markdown file into Nomder to open it instead."),
        }
    });
}

impl State {
    pub(crate) fn cycle_tab(&mut self, back: bool, tx: &mut Tx) {
        let count = self.docs.len();
        if count < 2 {
            return;
        }
        let current = self.active_index().unwrap_or(0);
        let next = (current + if back { count - 1 } else { 1 }) % count;
        self.activate_tab(self.docs[next].id);
        self.reveal_active_tab(tx);
    }
}
