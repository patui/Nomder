//! External-edit conflict resolution. No action in this module writes the source.
use super::{Selection, State, commands::markdown_dialog_options};
use nomder_core::files::{Disk, canonical_destination, read_disk};
use rune::Tx;
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) const PROTECTED_SOURCE: &str = "File changed on disk. Use Save As to keep your edits.";

#[derive(Default)]
pub(crate) struct Actions {
    counter: u64,
    reload: Option<Ticket>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Ticket {
    serial: u64,
    selected: Selection,
    id: u64,
    editor_revision: u64,
    original: PathBuf,
}

impl Actions {
    pub(crate) fn reload(&self) -> Option<&Ticket> {
        self.reload.as_ref()
    }

    pub(super) fn cancel_reload(&mut self) {
        self.reload = None;
    }
}

pub(super) fn check_copy_destination(original: &Path, destination: &Path) -> Result<(), String> {
    fn possible_source_alias(a: &Path, b: &Path) -> bool {
        a == b
            || (a.parent() == b.parent()
                && a.file_name().zip(b.file_name()).is_some_and(|(a, b)| {
                    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
                }))
    }
    // An absent source has no file identity to canonicalize. Resolving its
    // parent plus a conservative name comparison also covers case-folding
    // filesystems and rejects a copy differing only in its spelling's case.
    if possible_source_alias(original, destination)
        || canonical_destination(original)
            .is_ok_and(|path| possible_source_alias(&path, destination))
    {
        return Err(
            "Choose a different filename. Save As cannot replace the original file.".into(),
        );
    }
    // A dangling symlink at the original path could indirectly become a
    // reference to a new copy. Refuse if we cannot establish its destination.
    if fs::symlink_metadata(original).is_ok_and(|m| m.is_symlink())
        && fs::canonicalize(original).is_err()
    {
        return Err(
            "The original link no longer resolves; restore the link or retry after saving the draft."
                .into(),
        );
    }
    Ok(())
}

fn read_conflict_disk(path: &Path) -> Result<Disk, String> {
    // This is the already-canonical path of a resident editable document. Do
    // not use a new symlink target or switch to the large read-only tier here.
    if fs::canonicalize(path).map_err(|error| error.to_string())? != path {
        return Err("The original path now points to a different file.".into());
    }
    read_disk(path)
}

impl State {
    fn conflict_ticket(&mut self) -> Option<Ticket> {
        if self.file_picker_is_open()
            || self.pending_close.is_some()
            || self.tab_rename.is_some()
            || self.settings.is_open()
            || self.viewing_image.is_some()
            || self.viewing_diagram.is_some()
            || self.conflict_actions.reload.is_some()
        {
            return None;
        }
        let d = self.active_doc().filter(|d| d.has_disk_conflict())?;
        let id = d.id;
        let original = d.path.clone()?;
        if d.editor().preedit().is_some() || d.live_guarded() {
            self.status = "Finish entering text before resolving the file conflict.".into();
            return None;
        }
        let editor_revision = d.editor().content_revision();
        self.conflict_actions.counter = self.conflict_actions.counter.wrapping_add(1);
        Some(Ticket {
            serial: self.conflict_actions.counter,
            selected: self.selection(),
            id,
            editor_revision,
            original,
        })
    }

    fn conflict_index(&self, ticket: &Ticket) -> Option<usize> {
        if self.selection() != ticket.selected
            || self.settings.is_open()
            || self.pending_close.is_some()
        {
            return None;
        }
        let i = self.active_index()?;
        let d = &self.docs[i];
        (d.id == ticket.id
            && d.path.as_ref() == Some(&ticket.original)
            && d.has_disk_conflict()
            && d.editor().preedit().is_none() && !d.live_guarded())
        .then_some(i)
    }

    fn checkpoint_before_conflict_copy(&mut self, i: usize) -> Result<(), String> {
        // A user who opted out of autosave can still choose a new file
        // explicitly. No recovery policy has been bypassed here: no journal
        // exists, no source will be written, and cancel/error leaves the edit.
        if !self.autosave && self.drafts.is_none() && self.docs[i].draft_key.is_none() {
            return Ok(());
        }
        self.checkpoint(i)
    }

    pub(crate) fn begin_conflict_copy(&mut self, tx: &mut Tx) {
        self.menu.close("conflict");
        let Some(ticket) = self.conflict_ticket() else {
            return;
        };
        let Some(i) = self.conflict_index(&ticket) else {
            return;
        };
        if let Err(error) = self.checkpoint_before_conflict_copy(i) {
            self.status =
                format!("Could not store a recovery draft: {error}. Your edits are still open.");
            return;
        }
        let stem = ticket
            .original
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Document");
        let ext = ticket
            .original
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("md");
        let name = format!("{stem} (local copy).{ext}");
        self.status.clear();
        self.hold_save_dialog(ticket.id);
        let request = self.open_picker_pending.issue_save(super::picker_receipt::PickerKind::ConflictCopy, ticket.id);
        tx.save_file(
            markdown_dialog_options("Save a separate copy", Some(name)),
            move |s: &mut State, result, _| {
                use super::picker_receipt::{PickerKind, PickerReceipt};
                s.release_save_dialog(ticket.id);
                if s.consume_save_picker(PickerKind::ConflictCopy, request, ticket.id) != PickerReceipt::Accepted {
                    return;
                }
                let Some(i) = s.conflict_index(&ticket) else {
                    return;
                };
                match result {
                    Ok(Some(path)) => s.finish_conflict_copy(i, path, &ticket.original),
                    Ok(None) => {}
                    Err(error) => s.status = format!("Could not open the save picker: {error}"),
                }
            },
        );
    }

    pub(super) fn finish_conflict_copy(&mut self, i: usize, path: PathBuf, original: &Path) {
        self.status = match self
            .checkpoint_before_conflict_copy(i)
            .and_then(|_| self.save_conflict_copy_at(i, path, original))
        {
            Ok(()) => {
                self.persist_session();
                "Saved a separate copy. The original was not changed.".into()
            }
            Err(error) => format!("Could not save a separate copy: {error}"),
        };
    }

    pub(crate) fn begin_conflict_reload(&mut self, tx: &mut Tx) {
        let Some(ticket) = self.conflict_ticket() else {
            return;
        };
        self.menu.close("conflict");
        self.status.clear();
        self.conflict_actions.reload = Some(ticket);
        tx.focus("conflict-keep-editing", true);
    }

    pub(crate) fn cancel_conflict_reload(&mut self, tx: &mut Tx) -> bool {
        let Some(ticket) = self.conflict_actions.reload.take() else {
            return false;
        };
        self.focus_after_conflict(&ticket, tx);
        true
    }

    pub(crate) fn confirm_conflict_reload(&mut self, ticket: &Ticket, tx: &mut Tx) {
        if self.conflict_actions.reload.as_ref() != Some(ticket) {
            return;
        }
        self.conflict_actions.cancel_reload();
        if let Some(i) = self.conflict_index(ticket) {
            self.status = if self.docs[i].editor().content_revision() != ticket.editor_revision {
                "Your edits changed. Review them and request Reload again.".into()
            } else {
                match self.reload_conflicted_copy(i, &ticket.original) {
                    Ok(()) => {
                        "Reloaded from disk. Your edits were kept as a separate recovery draft."
                            .into()
                    }
                    Err(error) => {
                        format!("Could not reload safely: {error}. Your edits are still open.")
                    }
                }
            };
        }
        self.focus_after_conflict(ticket, tx);
    }

    fn focus_after_conflict(&self, ticket: &Ticket, tx: &mut Tx) {
        if self.selection() == ticket.selected
            && let Some(d) = self.active_doc()
        {
            if d.mode.editor() {
                tx.focus("input", false);
            } else {
                tx.focus(format!("select-{}", ticket.id), false);
            }
        }
    }

    fn reload_conflicted_copy(&mut self, i: usize, original: &Path) -> Result<(), String> {
        let first = read_conflict_disk(original)?;
        // The existing journal is atomically replaced with a pathless record
        // containing the latest editor bytes before we can lose that editor.
        self.checkpoint(i)?;
        let latest = read_conflict_disk(original)?;
        if first.text != latest.text || first.bom != latest.bom {
            return Err("The file changed again. Review it and retry".into());
        }
        let d = &mut self.docs[i];
        // Detach, never remove. Subsequent saves or clean shutdown must not
        // clean up this independent recovery copy.
        d.draft_key = None;
        d.autosave_due = None;
        d.autosave_note = None;
        self.history.external(d, &latest);
        d.replace_disk_preserving_position(latest);
        self.search_index = None;
        self.preview_search.clear();
        self.image_handles.borrow_mut().clear();
        self.preview_search.invalidate_surface();
        self.persist_session();
        Ok(())
    }
}
