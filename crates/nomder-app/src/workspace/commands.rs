use super::{Close, Document, Mode, State};
use crate::app_log::{Level, Value, app_log};
use nomder_core::files::{MARKDOWN_EXTENSIONS, canonical_destination, markdown_path, save_disk_classified};
use rune::{FileDialogOptions, Tx};
use std::{path::{Path, PathBuf}, time::Instant};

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
        d.reading_position.cancel_continuous();
        let id = d.id;
        self.status.clear();
        self.search_index = None;
        tx.scroll_to_instant(format!("scroll-{id}"), 0., 0.);
    }

    pub(crate) fn show_recent(&mut self, tx: &mut Tx) {
        self.tab_context = None;
        self.menu.show_recent();
        self.dismiss_table_grid(crate::workspace::formatting::table_grid::DismissReason::ModeChange);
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
        if let Some(i) = self
            .docs
            .iter()
            .position(|d| d.path.as_deref() == Some(&path))
        {
            if self.activate_tab(self.docs[i].id) {
                crate::ui::motion::begin_tab_transition(self, tx);
            }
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
        self.recent.clear();
        self.status.clear();
        self.persist_recent();
    }

    pub(crate) fn defer_exit_if_dirty(&mut self) -> bool {
        if self.docs.iter().any(Document::live_guarded) {
            self.status = "Resolve the unapplied Live Edit before closing.".into();
            app_log!(Level::Info, "window_exit", "deferred", "reason" => Value::Code("live_guard"));
            return true;
        }
        if self.folders.trash_running {
            app_log!(Level::Info, "window_exit", "deferred", "reason" => Value::Code("trash_busy"));
            return true;
        }
        self.persist_session();
        self.menu.close("exit");
        self.tab_context = None;
        if self.autosave && self.flush_autosave() {
            return false;
        }
        if self.docs.iter().any(Document::dirty) {
            self.pending_close = Some(Close::Window);
            app_log!(Level::Info, "window_exit", "deferred", "reason" => Value::Code("unsaved"));
            true
        } else {
            false
        }
    }

    /// App-owned Exit and titlebar Close both make the same decision immediately. Do
    /// not round-trip through host quit consent for an action we already handle here.
    pub(crate) fn request_exit(&mut self, tx: &mut Tx) {
        self.dismiss_source_insert();
        self.dismiss_slash();
        self.dismiss_table_grid(crate::workspace::formatting::table_grid::DismissReason::ModeChange);
        if !self.defer_exit_if_dirty() {
            tx.quit();
            app_log!(Level::Info, "window_exit", "quit_requested");
        }
    }

    pub(crate) fn cancel_pending_close(&mut self, tx: &mut Tx) {
        let pending = self.pending_close.take();
        tx.cancel_quit();
        if pending == Some(Close::Window) {
            app_log!(Level::Info, "window_exit", "cancelled");
        }
    }

    pub(crate) fn save_at(&mut self, i: usize, path: PathBuf) -> Result<(), String> {
        self.save_to(i, path, None, true)
    }

    pub(super) fn auto_save_at(&mut self, i: usize, path: PathBuf) -> Result<(), String> {
        self.save_to(i,path,None,false)
    }

    pub(super) fn save_conflict_copy_at(
        &mut self,
        i: usize,
        mut path: PathBuf,
        original: &Path,
    ) -> Result<(), String> {
        if path.extension().is_none() {
            path.set_extension("md");
        }
        self.save_to(i, path, Some(original), true)
    }

    fn save_to(&mut self, i: usize, path: PathBuf, conflict_source: Option<&Path>, explicit:bool) -> Result<(), String> {
        if self.docs[i].large.is_some() {
            return Err(READ_ONLY.into());
        }
        if !self.docs[i].resident() {
            return Err("Cannot save a document that has not been opened.".into());
        }
        if !markdown_path(&path) {
            return Err(SAVE_TYPE_ERROR.into());
        }
        let requested_original = self.docs[i].path.as_ref() == Some(&path);
        if requested_original && conflict_source.is_none() && self.docs[i].has_disk_conflict() {
            return Err(super::conflict::PROTECTED_SOURCE.into());
        }
        let path = match canonical_destination(&path) {
            Ok(resolved) if requested_original && resolved != path => {
                self.flag_save_conflict(i);
                return Err("Cannot verify original file: its path now points elsewhere. Use Save As.".into());
            }
            Ok(resolved) => resolved,
            Err(error) if requested_original => {
                self.flag_save_conflict(i);
                return Err(format!("Cannot verify original file: {error}. Use Save As."));
            }
            Err(error) => return Err(error),
        };
        if let Some(original) = conflict_source {
            super::conflict::check_copy_destination(original, &path)?;
        }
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
        if same_file && d.has_disk_conflict() {
            return Err(super::conflict::PROTECTED_SOURCE.into());
        }
        let baseline = (same_file && conflict_source.is_none()).then_some((d.saved.as_str(), d.bom));
        let (modified, len) = match save_disk_classified(&path, &d.editor().text, d.bom, baseline) {
            Ok(result) => result,
            Err(error) => {
                if error.protects_source() {
                    self.flag_save_conflict(i);
                }
                crate::app_log::app_log!(crate::app_log::Level::Warn, "files", if error.protects_source() { "save_conflict" } else { "save_failed" },
                    "reason" => crate::app_log::Value::Code(crate::app_log::classify(&error.to_string())));
                return Err(error.to_string());
            }
        };
        // Observe the successful write; a full, failed or disabled history store cannot change this outcome.
        if !same_file { self.history.flush_document(d); }
        self.history.commit(d.id, &path, same_file.then(|| (d.disk_source(),d.bom)), &d.editor().text,d.bom,explicit);
        d.mark_editor_saved();
        d.modified = modified;
        d.len = len;
        d.path = Some(path.clone());
        d.recovered_title = None;
        d.untitled = None;
        d.autosave_due = None;
        d.autosave_note = None;
        d.disk_changed = false;
        crate::app_log::app_log!(crate::app_log::Level::Info, "files", "save_ok",
            "same_file" => crate::app_log::Value::Flag(same_file),
            "bytes" => crate::app_log::Value::Count(len));
        self.remove_draft_at(i);
        self.image_handles.borrow_mut().clear();
        self.preview_search.invalidate_surface();
        if !same_file {
            self.sync_file_watch();
        }
        if !same_file && self.recent.remember(&path) {
            // Do not turn a successful document save into a failed save when
            // the local history directory is unwritable.
            if let Err(err) = self.recent.save() {
                crate::diag_eprintln!("nomder: could not store recent files: {err}");
            }
        }
        Ok(())
    }

    fn flag_save_conflict(&mut self, i: usize) {
        let d = &mut self.docs[i];
        if d.dirty() {
            d.disk_changed = true;
            if self.autosave {
                d.autosave_due = Some(Instant::now());
            }
        }
    }

    fn finish_manual_save(&mut self, i: usize, result: Result<(), String>) -> String {
        let Err(error) = result else { return String::new() };
        if !self.docs[i].has_disk_conflict() {
            return error;
        }
        // Do not acknowledge the conflict while an older recovery record
        // could still reattach to the source after a sudden interruption.
        match self.checkpoint(i) {
            Ok(()) => {
                self.docs[i].autosave_due = None;
                error
            }
            Err(recovery) => format!("{error} Recovery draft unavailable: {recovery}. Your edits are still open."),
        }
    }

    pub(super) fn save_dialog_at(&mut self, i: usize, mut path: PathBuf) -> Result<(), String> {
        if path.extension().is_none() {
            path.set_extension("md");
        }
        self.save_at(i, path)
    }

    pub(crate) fn save(&mut self, tx: &mut Tx, copy: bool) {
        if self.active_doc().is_some_and(super::Document::live_cell_guarded){self.log_table_save_guard();self.status="Resolve the current table cell before saving.".into();return;}
        self.menu.close("save");
        let Some(d) = self.active_doc() else { return };
        let id = d.id;
        if d.has_disk_conflict() {
            if copy {
                self.begin_conflict_copy(tx);
            } else {
                let i = self.active_index().expect("active conflicted document");
                crate::app_log::app_log!(crate::app_log::Level::Warn, "files", "save_blocked_by_conflict");
                self.status = self.finish_manual_save(i, Err(super::conflict::PROTECTED_SOURCE.into()));
            }
            return;
        }
        if d.large.is_some() {
            self.status = READ_ONLY.into();
            return;
        }
        if let Some(path) = d.path.clone().filter(|_| !copy) {
            if !d.dirty() {
                let i=self.active_index().expect("active document");
                self.history.flush_document(&self.docs[i]);
                return;
            }
            let i = self.active_index().expect("active document");
            let result = self.save_at(i, path);
            self.status = self.finish_manual_save(i, result);
            return;
        }
        let file_name = if let Some(tab) = d.untitled {
            super::untitled::name(tab)
        } else if copy {
            "Untitled.md".into()
        } else {
            d.title()
        };
        let selected = self.selection();
        let original = d.path.clone();
        self.hold_save_dialog(id);
        let request = self.open_picker_pending.issue_save(super::picker_receipt::PickerKind::Save, id);
        tx.save_file(
            markdown_dialog_options("Save Markdown", Some(file_name)),
            move |s: &mut State, result, _| {
                use super::picker_receipt::{PickerKind, PickerReceipt};
                s.release_save_dialog(id);
                if s.consume_save_picker(PickerKind::Save, request, id) != PickerReceipt::Accepted {
                    return;
                }
                if let Some(i) = s.docs.iter().position(|d| d.id == id) {
                    match result {
                        Ok(Some(path)) if s.docs[i].has_disk_conflict() => {
                            // This ordinary dialog may predate discovery of
                            // the conflict. Do not fall back to original save
                            // or apply its result to a different selection.
                            if s.selection() == selected
                                && s.docs[i].path == original
                                && s.docs[i].editor().preedit().is_none()
                                && let Some(original) = original.as_deref()
                            {
                                s.finish_conflict_copy(i, path, original);
                            }
                        }
                        Ok(Some(path)) => {
                            let result = s.save_dialog_at(i, path);
                            s.status = s.finish_manual_save(i, result);
                        }
                        Err(e) => s.status = e.to_string(),
                        _ => {}
                    }
                }
            },
        );
    }
    pub(crate) fn set_mode(&mut self, mode: Mode, tx: &mut Tx) {
        self.dismiss_source_insert();
        self.dismiss_table_grid(crate::workspace::formatting::table_grid::DismissReason::ModeChange);
        self.dismiss_slash();
        #[cfg(feature = "table-structure-edit")]
        self.dismiss_table_edit();
        let Some(d) = self.active_doc_mut() else {
            return;
        };
        if d.large.is_some() && mode.editor() {
            self.status = READ_ONLY.into();
            return;
        }
        if let Some((notice,focus))=d.live_switch_guard(mode){
            self.status=notice.into();
            if let Some(key)=focus{tx.focus(key,true);}
            return;
        }
        if d.resident() && d.editor().is_composing() {
            self.status="Finish the current input before switching views.".into(); return;
        }
        if mode==Mode::Live && !d.supports_live() {self.status="Live Edit currently supports documents up to 256 KiB.".into();return}
        let from = d.mode;
        let id = d.id;
        d.sync_mode(mode);
        if from != mode {
            self.preview_search.clear_steps();
            self.collapse_multi_carets(id, "mode_switch");
        }
        if from != mode {
            self.menu.close("mode_change");
            crate::op_log::operation(crate::app_log::Level::Info, "mode_switch", &[
                ("from", crate::app_log::Value::Code(crate::op_log::mode_name(from))),
                ("to", crate::app_log::Value::Code(crate::op_log::mode_name(mode)))]);
        }
        // Keep the active Find match across Preview/Split switches while Find is
        // open, and re-check that it is still visible in the new geometry (#12).
        let keep_find = self.find_open
            && matches!(from, Mode::Preview | Mode::Split)
            && matches!(mode, Mode::Preview | Mode::Split);
        self.preview_search.reveal_epoch.set(self.preview_search.reveal_epoch.get().wrapping_add(1));
        if keep_find {
            self.preview_search.reveal_after_mode.set(self.search_index.map(|index| (id, index)));
        } else {
            self.search_index = None;
            self.preview_search.reveal_after_mode.set(None);
        }
        if mode.editor() {
            let key=self.active_doc().and_then(|d|d.live.as_ref()).map(|l|l.focus_key()).unwrap_or_else(||"input".into());
            tx.focus(key,false);
        }
    }
    pub(crate) fn request_close(&mut self, i: usize) {
        self.menu.close("tab_close");
        if self.docs.get(i).is_some_and(Document::live_guarded){self.status="Resolve the unapplied Live Edit before closing.".into();return}
        self.dismiss_source_insert();
        self.dismiss_slash();
        self.dismiss_table_grid(crate::workspace::formatting::table_grid::DismissReason::ModeChange);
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
        self.menu.close("new_tab");
        self.request_mode(Mode::Editor, tx);
        self.reveal_active_tab(tx);
    }
}
pub(crate) fn open_dialog(s: &mut State, tx: &mut Tx) {
    s.menu.close("open_dialog");
    if s.file_picker_is_open() {
        return;
    }
    let request = s.issue_open_picker(super::picker_receipt::PickerKind::OpenFiles);
    let opts = markdown_dialog_options("Open Markdown", None);
    tx.open_files(opts, move |s: &mut State, result, tx| {
        use super::picker_receipt::{PickerKind, PickerReceipt};
        if s.consume_open_picker(PickerKind::OpenFiles, request) != PickerReceipt::Accepted {
            return;
        }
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
        if self.activate_tab(self.docs[next].id) {
            crate::ui::motion::begin_tab_transition(self, tx);
        }
        self.reveal_active_tab(tx);
    }
}
