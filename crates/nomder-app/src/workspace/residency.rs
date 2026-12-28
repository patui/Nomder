//! Budget for background preview buffers, not a whole-process RAM cap.
use super::{Document, Mode, State, session::saved_reading};
use std::{collections::HashMap, fs};

const HOT_DOCUMENTS: usize = 4;
const HOT_BYTES: usize = 64 * 1024 * 1024;
// Wake is still synchronous. Do not evict expensive-to-reopen large or paged sources yet.
const MAX_SAFE_PREVIEW: usize = 512 * 1024;

#[derive(Default)]
pub(crate) struct Residency {
    pending: bool,
    saves: HashMap<u64, usize>,
}

#[derive(Default)]
pub(super) struct DocumentResidency {
    pub(super) seq: u64,
    pub(super) preview_mounted: bool,
    pub(super) was_editor: bool,
}

impl State {
    pub(super) fn touch_resident(&mut self, id: u64, generation: u64) {
        if let Some(d) = self.docs.iter_mut().find(|d| d.id == id) {
            d.residency.seq = generation;
            self.residency.pending = true;
        }
    }

    pub(crate) fn note_preview_mount(&mut self, id: u64, mounted: bool) {
        if let Some(d) = self.docs.iter_mut().find(|d| d.id == id) {
            d.residency.preview_mounted = mounted;
            if !mounted {
                self.residency.pending = true;
            }
        }
    }

    pub(crate) fn file_picker_is_open(&self) -> bool {
        self.open_picker_pending.open_pending() || !self.residency.saves.is_empty()
    }

    pub(super) fn hold_save_dialog(&mut self, id: u64) {
        *self.residency.saves.entry(id).or_default() += 1;
    }

    pub(super) fn release_save_dialog(&mut self, id: u64) {
        if let Some(n) = self.residency.saves.get_mut(&id) {
            *n -= 1;
            if *n == 0 {
                self.residency.saves.remove(&id);
            }
            self.residency.pending = true;
        }
    }

    pub(super) fn forget_residency(&mut self, id: u64) {
        self.residency.saves.remove(&id);
    }

    pub(crate) fn poll_residency(&mut self) -> bool {
        // Tabs hydrated or opened after startup may still carry a hidden mode (#82).
        let modes_changed = self.enforce_view_modes_if_needed();
        if self.pending_close.is_some() || !std::mem::take(&mut self.residency.pending) {
            return modes_changed;
        }
        self.trim_background(HOT_DOCUMENTS, HOT_BYTES) | modes_changed
    }

    fn trim_background(&mut self, count_limit: usize, byte_limit: usize) -> bool {
        let active = self.active_id();
        let renaming = self.tab_rename.as_ref().map(|pending| pending.id());
        let mut optional = self.docs.iter().enumerate().filter_map(|(i, d)| {
            (Some(d.id) != active
                && Some(d.id) != renaming
                && !self.residency.saves.contains_key(&d.id)
                && can_sleep(d))
                .then(|| (i, d.residency.seq, d.estimated_body_bytes()))
        }).collect::<Vec<_>>();
        optional.sort_unstable_by_key(|&(i, seq, _)| (seq, self.docs[i].id));
        let mut count = optional.len();
        let mut bytes = optional.iter().map(|&(_, _, bytes)| bytes).sum::<usize>();
        let mut changed = false;
        for (i, _, estimate) in optional {
            if count <= count_limit && bytes <= byte_limit {
                break;
            }
            let d = &mut self.docs[i];
            // A pending reflow may still lack a usable semantic anchor.
            let reading = saved_reading(d);
            if d.preview_key().is_some()
                && d.reading_position.snapshot.as_ref().is_some_and(|p| p.position.offset[1] > 0.5)
                && reading.is_none_or(|p| p.anchor.is_none())
            {
                continue;
            }
            let Some(path) = d.path.as_deref() else { continue };
            // Never throw away the last known-good body on a lost mount or an
            // external change that the watcher has not reported yet.
            if !fs::symlink_metadata(path).is_ok_and(|m| m.is_file()
                && m.len() == d.len && m.modified().ok().is_some_and(|t| Some(t) == d.modified))
            {
                continue;
            }
            if !self.history.flush_document(d) {continue;}
            d.sleep_preview(reading);
            count -= 1;
            bytes = bytes.saturating_sub(estimate);
            changed = true;
        }
        if changed {
            self.sync_file_watch();
        }
        changed
    }
}

fn can_sleep(d: &Document) -> bool {
    if !d.editable()
        || d.path.is_none()
        || d.mode != Mode::Preview
        || d.residency.preview_mounted
        || d.residency.was_editor
        || d.draft_key.is_some()
        || d.autosave_due.is_some()
        || d.disk_changed
        || d.editor().text.len() > MAX_SAFE_PREVIEW
        || d.dirty()
        || d.editor().has_history()
        || d.editor().preedit().is_some() || d.live_guarded()
    {
        return false;
    }

    if d.preview_key().is_some()
        && d.reading_position.snapshot.as_ref().is_some_and(|p|
            p.position.offset[1] > 0.5 && (p.anchor.is_none() || p.revision != d.preview_revision))
    {
        return false;
    }
    let text = &d.editor().text;
    // First pass is deliberately text-only. Do not change the ownership of
    // decoded media, async formula/diagram work or URL fetch eligibility.
    !text.contains("![")
        && !text.contains('<')
        && !text.contains('$')
        && !text.as_bytes().windows(7).any(|b| b.eq_ignore_ascii_case(b"mermaid"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu_tests::Fixture;

    #[test]
    fn byte_pressure_drops_capacity_without_using_pin_as_a_residency_rule() {
        let f = Fixture::new();
        let a = f.file("old.md", &("# Section\n\nSample.\n\n".repeat(90)));
        let b = f.file("protected.md", "# Save as in progress");
        let c = f.file("active.md", "# Current");
        let mut s = State::default();
        s.open(&[a.clone(), b.clone(), c.clone()]);
        assert!(s.set_tab_pinned(1, true));
        s.hold_save_dialog(2);
        assert!(s.trim_background(10, 128));
        let old = s.docs.iter().find(|d| d.id == 1).unwrap();
        assert!(!old.resident());
        assert_eq!(old.saved.capacity(), 0);
        assert_eq!(old.outline.capacity(), 0);
        assert_eq!(old.blocks.capacity(), 0);
        assert!(old.pinned);
        assert!(s.docs.iter().find(|d| d.id == 2).unwrap().resident());
        assert_eq!(s.active_doc().unwrap().path.as_ref(), Some(&c));
        s.release_save_dialog(2);
        assert!(s.trim_background(10, 128));
        assert!(!s.docs.iter().find(|d| d.id == 2).unwrap().resident());
        assert!(s.activate_tab(1));
        assert_eq!(s.active_doc().unwrap().editor().text, fs::read_to_string(a).unwrap());
        assert_eq!(fs::read_to_string(b).unwrap(), "# Save as in progress");
    }

    #[test]
    fn autosave_does_not_make_a_retained_undo_history_disposable() {
        let f = Fixture::new();
        let original = f.file("edited.md", "# Original");
        let other = f.file("active.md", "# Current");
        let mut s = State::default();
        s.autosave = true;
        s.open(std::slice::from_ref(&original));
        s.active_doc_mut().unwrap().editor_mut().insert("Saved update ");
        assert!(s.auto_commit(1));
        let written = fs::read_to_string(&original).unwrap();
        assert!(written.contains("Saved update"));
        assert!(!s.active_doc().unwrap().dirty());
        s.open(&[other]);
        assert!(!s.trim_background(0, 0));
        assert!(s.docs[1].resident() && s.docs[1].editor().has_history());
        assert!(s.activate_tab(1));
        s.active_doc_mut().unwrap().editor_mut().undo();
        assert_eq!(s.active_doc().unwrap().editor().text, "# Original");
        assert_eq!(fs::read_to_string(original).unwrap(), written);
    }

    #[test]
    fn changed_or_missing_file_keeps_its_last_good_body() {
        let f = Fixture::new();
        let a = f.file("old.md", "# Known original");
        let b = f.file("active.md", "# Current");
        let mut s = State::default();
        s.open(&[a.clone(), b]);
        fs::remove_file(a).unwrap();
        assert!(!s.trim_background(0, 0));
        assert_eq!(s.docs[1].editor().text, "# Known original");
    }
}
