//! Policy for automatic writeback, recovery journals and conflict handling.
use super::{Document, Mode, State, untitled};
use nomder_core::{
    drafts::{Drafts, Recovery, Snapshot},
    files::read_disk,
    recent::state_dir,
};
use rune::{TextEdit, Tx};
use std::{
    path::Path,
    time::{Duration, Instant},
};

const INTERVAL: Duration = Duration::from_millis(850);
const RETRY: Duration = Duration::from_secs(5);

impl State {
    pub(crate) fn load_drafts(&mut self) {
        if !self.autosave {
            return;
        }
        let Some(path) = state_dir() else {
            self.status =
                "Local draft storage is unavailable. Named files will still try to auto-save."
                    .into();
            crate::app_log::app_log!(crate::app_log::Level::Warn, "recovery", "draft_storage_unavailable",
                "reason" => crate::app_log::Value::Code("no_state_dir"));
            return;
        };
        let before = self.docs.len();
        match self.load_drafts_at(&path) {
            Ok(()) => crate::app_log::app_log!(crate::app_log::Level::Info, "recovery", "drafts_loaded",
                "restored_tabs" => crate::app_log::Value::Count(self.docs.len().saturating_sub(before) as u64)),
            Err(err) => {
                self.status = format!("Local draft storage is unavailable: {err}");
                crate::app_log::app_log!(crate::app_log::Level::Error, "recovery", "draft_storage_unavailable",
                    "reason" => crate::app_log::Value::Code(crate::app_log::classify(&err)));
            }
        }
    }

    pub(crate) fn load_drafts_at(&mut self, profile: &Path) -> Result<(), String> {
        let (store, entries) = Drafts::open(profile)?;
        self.drafts = Some(store);
        self.reserve_untitled_numbers();
        for saved in entries
            .iter()
            .filter_map(|entry| untitled::from_hint(&entry.hint))
        {
            self.next_untitled = self.next_untitled.max(saved.number + 1);
        }
        for entry in entries {
            self.restore_draft(entry);
        }
        Ok(())
    }

    fn restore_draft(&mut self, r: Recovery) {
        if r.path.is_none()
            && let Some(key) = untitled::from_hint(&r.hint)
            && let Some(store) = &self.drafts
            && store.has_closed_backup(key.id, &r.text, r.bom)
        {
            let _ = store.remove(r.key);
            return;
        }
        let original = r.path.as_deref().and_then(|p| read_disk(p).ok());
        if original
            .as_ref()
            .is_some_and(|d| d.text == r.text && d.bom == r.bom)
        {
            if let Some(store) = &self.drafts {
                let _ = store.remove(r.key);
            }
            return;
        }
        let can_reopen_original = original
            .as_ref()
            .is_some_and(|d| d.text == r.saved && d.bom == r.bom)
            && !self
                .docs
                .iter()
                .any(|d| d.path.is_some() && d.path == r.path);
        let mut d = if can_reopen_original {
            Document::from_disk(self.next_id, r.path.unwrap(), original.unwrap())
        } else {
            let mut d = Document::new(self.next_id, None, String::new(), None, 0);
            d.bom = r.bom;
            let known = if r.path.is_none() {
                untitled::from_hint(&r.hint)
            } else {
                None
            };
            if r.path.is_none() && (known.is_some() || r.hint.is_empty() || r.hint == "Untitled.md")
            {
                let mut key = known.unwrap_or_else(|| self.new_untitled_key());
                if self
                    .docs
                    .iter()
                    .any(|d| d.untitled.is_some_and(|t| t.id == key.id))
                {
                    key = self.new_untitled_key();
                } else if self
                    .docs
                    .iter()
                    .any(|d| d.untitled.is_some_and(|t| t.number == key.number))
                {
                    key.number = self.next_untitled_number();
                }
                d.untitled = Some(key);
            } else {
                d.recovered_title = Some(if !r.hint.is_empty() {
                    r.hint
                } else {
                    r.path.as_ref().and_then(|p| p.file_name()).map_or_else(
                        || "Untitled.md".into(),
                        |name| name.to_string_lossy().into_owned(),
                    )
                });
            }
            d
        };
        d.replace_editor(TextEdit::new(r.text));
        d.editor_mut().set_caret(r.caret as usize);
        d.session_caret = (d.editor().focus > 0).then_some(d.editor().focus);
        d.mode = Mode::Editor;
        d.refresh_markdown();
        d.draft_key = Some(r.key);
        if can_reopen_original {
            d.autosave_due = Some(Instant::now() + INTERVAL);
            d.autosave_note =
                Some("Recovered changes. Nomder will save them to the original file.".into());
        } else {
            d.autosave_note =
                Some("Recovered local draft. No original file was overwritten.".into());
        }
        self.next_id += 1;
        let id = d.id;
        self.docs.push(d);
        self.select_existing(Some(id));
    }

    pub(crate) fn note_edit(&mut self, id: u64, tx: &mut Tx) {
        if !self.autosave {
            return;
        }
        let Some(d) = self.docs.iter_mut().find(|d| d.id == id) else {
            return;
        };
        // A new burst starts a deadline; continued typing does not postpone it forever.
        let now = Instant::now();
        let due = d.autosave_due.get_or_insert(now + INTERVAL);
        tx.wake_after(due.saturating_duration_since(now));
    }

    pub(crate) fn poll_autosave(&mut self, tx: &mut Tx) -> bool {
        if !self.autosave {
            return false;
        }
        let now = Instant::now();
        let mut changed = false;
        for i in 0..self.docs.len() {
            if self.docs[i].autosave_due.is_some_and(|due| due <= now) {
                changed = true;
                let _ = self.auto_commit(i);
            }
            if let Some(due) = self.docs[i].autosave_due {
                tx.wake_after(due.saturating_duration_since(now));
            }
        }
        changed
    }

    pub(crate) fn flush_autosave(&mut self) -> bool {
        let mut durable = true;
        for i in 0..self.docs.len() {
            if self.docs[i].dirty() {
                durable &= self.auto_commit(i);
            } else if self.docs[i].draft_key.is_some() {
                self.remove_draft_at(i);
            }
        }
        durable
    }

    /// Complete the disk portion of a deliberate Untitled close before
    /// removing it from the UI. An explicit discard never creates a backup.
    pub(super) fn prepare_untitled_close(
        &mut self,
        i: usize,
        keep: bool,
    ) -> Result<Option<std::path::PathBuf>, String> {
        let doc = &self.docs[i];
        let Some(identity) = doc.untitled.filter(|_| doc.path.is_none()) else {
            return Ok(None);
        };
        let contents =
            (keep && !doc.editor().text.is_empty()).then_some((doc.editor().text.as_str(), doc.bom));
        let Some(store) = &self.drafts else {
            return if contents.is_some() || doc.draft_key.is_some() {
                Err("Local draft storage is unavailable".into())
            } else {
                Ok(None)
            };
        };
        let backup = store.close_untitled(identity.id, contents)?;
        if !keep {
            store.discard_matching_closed_backup(identity.id, &doc.editor().text, doc.bom)?;
        }
        if let Some(key) = doc.draft_key {
            // A durable Markdown backup permits best-effort journal cleanup.
            // Without a backup we must not silently leave a draft to resurrect.
            let removed = store.remove(key);
            if backup.is_none() {
                removed?;
            }
        }
        self.docs[i].draft_key = None;
        Ok(backup)
    }

    pub(crate) fn remove_draft_at(&mut self, i: usize) {
        let d = &mut self.docs[i];
        if let Some(store) = &self.drafts
            && let Some(key) = d.draft_key
        {
            match store.remove(key) {
                Ok(()) => d.draft_key = None,
                Err(err) => crate::diag_eprintln!("nomder: could not clear a recovery draft: {err}"),
            }
        }
    }

    pub(super) fn checkpoint(&mut self, i: usize) -> Result<(), String> {
        let store = self
            .drafts
            .as_ref()
            .ok_or("Local draft storage is unavailable")?;
        let d = &mut self.docs[i];
        let key = d.draft_key.unwrap_or_else(|| store.new_key(d.id));
        let protect_source = d.has_disk_conflict();
        let hint = if protect_source {
            Some(format!("Conflict – {}", d.title()))
        } else {
            d.untitled.map(untitled::hint)
        };
        store.save(
            key,
            Snapshot {
                path: d.path.as_deref().filter(|_| !protect_source),
                hint: hint
                    .as_deref()
                    .or(d.recovered_title.as_deref())
                    .unwrap_or(""),
                saved: if protect_source { "" } else { &d.saved },
                text: &d.editor().text,
                bom: d.bom,
                caret: d.editor().focus as u32,
            },
        )?;
        d.draft_key = Some(key);
        Ok(())
    }

    /// True only when the latest edit reached the original file or the local journal.
    pub(crate) fn auto_commit(&mut self, i: usize) -> bool {
        self.docs[i].autosave_due = None;
        if !self.docs[i].dirty() {
            self.remove_draft_at(i);
            self.docs[i].autosave_note = None;
            return true;
        }
        // Keep recovery bytes before attempting an atomic replacement on the original.
        let mut recovery = self.checkpoint(i);
        let already_conflicted = self.docs[i].has_disk_conflict();
        let write_error = if already_conflicted {
            Some(super::conflict::PROTECTED_SOURCE.into())
        } else if let Some(path) = self.docs[i].path.clone() {
            if std::fs::metadata(&path).is_ok_and(|m| m.permissions().readonly()) {
                Some("The original is marked read-only.".into())
            } else {
                match self.auto_save_at(i, path) {
                    Ok(()) => return true,
                    Err(err) => Some(err),
                }
            }
        } else {
            None
        };
        // Save's own baseline validation can notice a conflict before the
        // watcher. Rewrite the just-created journal without an original path.
        if !already_conflicted && self.docs[i].has_disk_conflict() {
            recovery = self.checkpoint(i);
            self.docs[i].autosave_due = None;
        }
        let d = &mut self.docs[i];
        match recovery {
            Ok(()) => {
                if let Some(err) = &write_error {
                    let conflict = d.has_disk_conflict();
                    crate::app_log::app_log!(crate::app_log::Level::Warn, "autosave", if conflict { "autosave_conflict_draft_kept" } else { "autosave_failed_draft_kept" },
                        "reason" => crate::app_log::Value::Code(crate::app_log::classify(err)));
                }
                d.autosave_note = Some(match write_error {
                    Some(err) => {
                        format!("Auto-save did not complete: {err} Edits stored in a local draft.")
                    }
                    None => {
                        "Saved as a local draft. Use Save As only if you want a named file.".into()
                    }
                });
                true
            }
            Err(err) => {
                crate::app_log::app_log!(crate::app_log::Level::Error, "autosave", "autosave_and_recovery_failed",
                    "reason" => crate::app_log::Value::Code(crate::app_log::classify(write_error.as_deref().unwrap_or(&err))));
                d.autosave_note = Some(format!(
                    "Could not auto-save your changes: {}",
                    write_error.unwrap_or(err)
                ));
                d.autosave_due = Some(Instant::now() + RETRY);
                false
            }
        }
    }
}
