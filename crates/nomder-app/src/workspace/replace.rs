//! Find and Replace (#13) for editable documents in Edit or Split mode.
//!
//! Matching uses the raw Markdown source with the Find bar's Match Case and
//! Whole Word options. Every replacement goes through the editor's own undo
//! history, so one Replace or one Replace All is one Undo step, and the normal
//! edit bookkeeping (`note_source_change`) schedules autosave, which keeps the
//! existing external-modification conflict protection.
use super::{Mode, State};
use nomder_core::{
    files::MAX_BYTES,
    find_options::{replace_ranges, source_matches},
};
use rune::Tx;
use std::ops::Range;

const READ_ONLY: &str = "Replace is unavailable: this document is read-only.";
const PREVIEW_ONLY: &str = "Switch to Edit or Split mode to replace.";

impl State {
    /// Ctrl/Cmd+H: open Find with the Replace row. Preview switches to Split when
    /// the document is editable; read-only documents only get Find.
    pub(crate) fn reveal_replace(&mut self, tx: &mut Tx) {
        self.menu.close("replace");
        let Some(d) = self.active_doc() else { return };
        if d.live_guarded() {self.status="Resolve the current Live Edit before replacing source text.".into();return}
        let editable = d.editable();
        if editable && d.mode==Mode::Live {
            // Replace searches literal source, not the projected view.
            self.request_mode(Mode::Editor, tx);
        } else if editable && !d.mode.editor() {
            self.request_mode(Mode::Split, tx);
        }
        self.find_open = true;
        self.replace_open = editable;
        if !editable {
            self.status = READ_ONLY.into();
        }
        tx.focus("find", true);
    }

    pub(crate) fn toggle_replace_row(&mut self) {
        if self.replace_available() {
            self.replace_open = !self.replace_open;
        }
    }

    fn replace_guard(&mut self) -> Option<u64> {
        let Some(d) = self.active_doc() else { return None };
        if !d.editable() || d.large.is_some() {
            self.status = READ_ONLY.into();
            return None;
        }
        if !matches!(d.mode,Mode::Editor | Mode::Split) {
            self.status = if d.mode == Mode::Live { "Open in Source or Split to replace Markdown source." } else { PREVIEW_ONLY }.into();
            return None;
        }
        if d.editor().is_composing() || d.live_guarded() || !d.mapped_live_selection() {
            self.status = "Finish the current text composition before replacing.".into();
            return None;
        }
        Some(d.id)
    }

    fn source_hits(&self, id: u64) -> Vec<Range<usize>> {
        let Some(d) = self.docs.iter().find(|d| d.id == id) else { return Vec::new() };
        source_matches(&d.editor().text, &self.query.text, self.find_options())
    }

    /// Replace the current source match and select the next one.
    ///
    /// The current match is the editor selection when it is exactly a match;
    /// otherwise the first match at or after the caret (wrapping to the start).
    pub(crate) fn replace_current(&mut self, tx: &mut Tx) {
        let before = self.active_doc().map(|d| d.editor().content_revision());
        self.replace_current_inner(tx);
        let applied = self.active_doc().map(|d| d.editor().content_revision()) != before;
        crate::op_log::operation(crate::app_log::Level::Info, "replace_current", &[
            ("outcome", crate::app_log::Value::Code(if applied { "applied" } else { "noop_or_rejected" })),
            ("query_len", crate::app_log::Value::Count(self.query.text.chars().count() as u64))]);
    }

    fn replace_current_inner(&mut self, tx: &mut Tx) {
        let Some(id) = self.replace_guard() else { return };
        let query = self.query.text.clone();
        if query.is_empty() {
            self.status = "Type text to find before replacing.".into();
            return;
        }
        let hits = self.source_hits(id);
        if hits.is_empty() {
            self.status = "No matches in source.".into();
            return;
        }
        let replacement = self.replace_text.text.clone();
        let doc = self.docs.iter().find(|d| d.id == id).expect("guarded document");
        let (anchor, focus) = (doc.editor().anchor, doc.editor().focus);
        let selection = anchor.min(focus)..anchor.max(focus);
        let index = hits
            .iter()
            .position(|h| *h == selection && !selection.is_empty())
            .or_else(|| hits.iter().position(|h| h.start >= selection.start))
            .unwrap_or(0);
        let hit = hits[index].clone();
        if doc.editor().text.get(hit.clone()) == Some(replacement.as_str()) {
            // Nothing changes; just move on to the next match.
            self.select_next_after(id, hit.end, tx);
            self.status = format!("Match {} of {} already reads as the replacement.", index + 1, hits.len());
            return;
        }
        if !self.apply_source_replacements(id, std::slice::from_ref(&hit), &replacement, tx) {
            return;
        }
        let end = hit.start + replacement.len();
        self.select_next_after(id, end, tx);
        self.status = format!("Replaced 1 of {} matches.", hits.len());
    }

    fn select_next_after(&mut self, id: u64, from: usize, tx: &mut Tx) {
        let hits = self.source_hits(id);
        let Some(d) = self.docs.iter_mut().find(|d| d.id == id) else { return };
        if let Some(next) = hits.iter().find(|h| h.start >= from).or(hits.first()) {
            d.editor_mut().set_selection(next.start, next.end);
            tx.scroll_into_view("input");
        } else {
            let at = from.min(d.editor().text.len());
            if d.editor().text.is_char_boundary(at) {
                d.editor_mut().set_selection(at, at);
            }
        }
    }

    /// Replace every source match in one Undo step.
    pub(crate) fn replace_all(&mut self, tx: &mut Tx) {
        let before = self.active_doc().map(|d| d.editor().content_revision());
        self.replace_all_inner(tx);
        let applied = self.active_doc().map(|d| d.editor().content_revision()) != before;
        crate::op_log::operation(crate::app_log::Level::Info, "replace_all", &[
            ("outcome", crate::app_log::Value::Code(if applied { "applied" } else { "noop_or_rejected" })),
            ("query_len", crate::app_log::Value::Count(self.query.text.chars().count() as u64))]);
    }

    fn replace_all_inner(&mut self, tx: &mut Tx) {
        let Some(id) = self.replace_guard() else { return };
        if self.query.text.is_empty() {
            self.status = "Type text to find before replacing.".into();
            return;
        }
        let replacement = self.replace_text.text.clone();
        let hits = self.source_hits(id);
        let doc = self.docs.iter().find(|d| d.id == id).expect("guarded document");
        let changing: Vec<Range<usize>> = hits
            .iter()
            .filter(|h| doc.editor().text.get((*h).clone()) != Some(replacement.as_str()))
            .cloned()
            .collect();
        if changing.is_empty() {
            self.status = if hits.is_empty() {
                "No matches in source.".into()
            } else {
                "Every match already reads as the replacement.".into()
            };
            return;
        }
        let count = changing.len();
        if self.apply_source_replacements(id, &changing, &replacement, tx) {
            self.status = format!("Replaced {count} {}.", if count == 1 { "match" } else { "matches" });
        }
    }

    /// Apply replacements as one undo group. Returns false (with a status) when refused.
    fn apply_source_replacements(
        &mut self,
        id: u64,
        ranges: &[Range<usize>],
        replacement: &str,
        tx: &mut Tx,
    ) -> bool {
        let Some(doc) = self.docs.iter_mut().find(|d| d.id == id && d.editable()) else {
            self.status = READ_ONLY.into();
            return false;
        };
        let editor = doc.editor();
        let removed: usize = ranges.iter().map(|r| r.len()).sum();
        let new_len = editor.text.len() - removed + replacement.len() * ranges.len() + usize::from(doc.bom) * 3;
        if new_len as u64 > MAX_BYTES {
            self.status = "Replacing would exceed the document editing limit.".into();
            return false;
        }
        let next = replace_ranges(&editor.text, ranges, replacement);
        if next == editor.text {
            return false;
        }
        let editor = doc.editor_mut();
        let before = editor.content_revision();
        editor.undo_group(|edit| {
            edit.replace_text_recorded(next);
        });
        if editor.content_revision() == before {
            self.status = "The editor refused the replacement.".into();
            return false;
        }
        self.search_index = None;
        self.note_source_change(id, tx);
        true
    }
}


#[cfg(test)]
mod live_replace_mode_tests {
    use super::*;
    use crate::menu_tests::{Fixture,runtime,settle};
    #[test]
    fn stale_literal_replace_operation_cannot_write_the_live_fence() {
        let f=Fixture::new();
        let raw="```rust\nAlpha\n```\n";
        let file=f.file("fence.md",raw);
        let mut rt=runtime(&[file]);
        rt.click("mode-live");settle(&mut rt);
        assert!(rt.state.replace_guard().is_none());
        assert_eq!(rt.state.active_doc().unwrap().editor().text,raw);
        assert!(rt.state.status.contains("Source or Split"));
        rt.click("mode-editor");settle(&mut rt);
        assert!(rt.state.replace_guard().is_some());
        rt.click("mode-split");settle(&mut rt);
        assert!(rt.state.replace_guard().is_some());
    }
}
