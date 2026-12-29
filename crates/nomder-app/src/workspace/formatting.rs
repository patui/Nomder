//! Native Markdown source transactions for the format toolbar and Source shortcuts.
use super::{Mode, State, selection::Selection};
use nomder_core::formatting::{Action, Patch, Rejection, plan, plan_caret};

pub(crate) mod insert;
pub(crate) mod slash;
pub(crate) mod editor_commands;
pub(crate) mod table_grid;
use rune::{Tx, edit::ImeText};

#[derive(Default)]
pub(crate) struct Formatting {
    pub(crate) hidden: bool,
    pub(crate) menu: Option<Target>,
    pub(crate) heading_menu: bool,
    pub(crate) insert: insert::Insertion,
    pub(crate) table_grid: table_grid::TableGridState,
    pub(crate) body_draft: crate::workspace::live_edit::BodyDraftState,
    slash: slash::Slash,
    pub(crate) notice: Option<(u64, &'static str)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Target {
    selected: Selection,
    id: u64,
    mode: Mode,
    model_revision: u64,
    preview_revision: u64,
    caret: [usize; 2],
}

impl Target {
    fn same_source(self, other: Self) -> bool {
        Self { preview_revision: other.preview_revision, ..self } == other
    }
}

impl State {
    pub(crate) fn can_format_source(&self) -> bool {
        self.format_surface() && self.insertion_dialog().is_none()
    }

    fn format_surface(&self) -> bool {
        self.active_doc().is_some_and(|d| d.editable() && d.mode.editor() && d.mapped_live_selection() && !d.live_code_selection())
            && self.format_modal_context()
    }
    pub(crate) fn live_cell_format_context(&self) -> bool {
        self.active_doc().is_some_and(|d|d.editable() && d.mode==Mode::Live && d.live.as_ref().is_some_and(|l|l.cell.is_some()))
            && self.format_modal_context() && self.insertion_dialog().is_none()
    }
    pub(crate) fn live_image_command_context(&self)->bool{
        self.format_modal_context()&&self.insertion_dialog().is_none()
    }
    fn format_modal_context(&self) -> bool {
        self.active_modal().is_none_or(|m| matches!(
            m,
            super::modal::ModalKind::InsertLink
                | super::modal::ModalKind::InsertImage
                | super::modal::ModalKind::EditImage
        ))
            && !self.settings.is_open()
            && !self.history.workbench.open()
            && !self.file_picker_is_open()
            && self.pending_close.is_none()
            && !self.folders.trash_running
            && self.tab_rename.is_none()
            && self.history.naming.is_none()
            && !self.tab_picker.is_open()
    }

    pub(crate) fn format_target(&self) -> Option<Target> {
        self.can_format_source().then(|| self.source_selection_stamp()).flatten()
    }

    fn source_selection_stamp(&self) -> Option<Target> {
        let doc = self.active_doc()?;
        let editor = doc.editor();
        if editor.is_composing() || editor.has_extra_carets() { return None; }
        Some(Target {
            selected: self.selection(),
            id: doc.id,
            mode: doc.mode,
            model_revision: editor.content_revision(),
            preview_revision: doc.preview_revision,
            caret: [editor.anchor, editor.focus],
        })
    }

    pub(crate) fn format_from_menu(&mut self, target: Target, action: Action, tx: &mut Tx) {
        self.formatting.menu = None;
        if self.format_target() != Some(target) {
            if let Some(id) = self.active_id() {
                self.formatting.notice = Some((id, "The document or selection changed. Try the command again."));
            }
            return;
        }
        self.format_source(target.id, action, tx);
    }

    pub(crate) fn format_source(&mut self, expected: u64, action: Action, tx: &mut Tx) {
        if !self.can_format_source() || self.active_id() != Some(expected) { return; }
        let Some(target) = self.format_target() else {
            self.formatting.notice = Some((expected, "Finish text composition or use one caret to format."));
            return;
        };
        let doc = self.active_doc().expect("same source");
        let editor = doc.editor();
        let mut selection = target.caret;
        if selection[0] == selection[1] && matches!(action, Action::Bold | Action::Italic | Action::Strike | Action::Code)
            && let Some(word) = word_inside(&editor.text, selection[0])
        {
            selection = word;
        }
        let proposal = if selection[0] == selection[1] {
            plan_caret(&editor.text, selection[0], action)
        } else { plan(&editor.text, selection, action) };
        // selection may have been widened to the word around the caret.
        let planner = if selection[0] == selection[1]
            && matches!(action, Action::Bold | Action::Italic | Action::Strike | Action::Code)
        { "plan_caret" } else { "plan" };
        let plan = match proposal {
            Ok(Some(plan)) => plan,
            Ok(None) => {
                self.formatting.notice = None;
                crate::op_log::planned(planner, "noop", None, None);
                tx.focus("input", false);
                return;
            }
            Err(error) => {
                let notice = match error {
                    Rejection::SelectText => "Select text to format.",
                    Rejection::Unsupported => "This selection cannot be formatted safely.",
                    Rejection::TooLarge => "Select a smaller range to format.",
                };
                let detail = crate::op_log::refusal_detail(&editor.text, selection, action, error);
                self.formatting.notice = Some((expected, notice));
                crate::op_log::planned(planner, "rejected", Some(crate::op_log::rejection_name(error)), Some(detail));
                tx.focus("input", false);
                return;
            }
        };
        crate::op_log::planned(planner, "planned", None, None);
        self.apply_format_patch(target, plan, tx);
    }

    fn embedded_safe_format_patch(&self,plan:&Patch)->bool{
        self.active_doc().is_some_and(|d|d.mode!=Mode::Live||d.live.as_ref().is_some_and(|l|
            l.view.preserves_images_for_explicit_patch(&d.editor().text,plan.range.clone(),&plan.replacement)
            &&l.view.preserves_body_objects_for_explicit_patch(&d.editor().text,plan.range.clone(),&plan.replacement)))
    }
    fn apply_format_patch(&mut self, target: Target, plan: Patch, tx: &mut Tx) {
        let pending = crate::op_log::take_pending();
        let expected = target.id;
        if self.format_target() != Some(target) {
            if pending.is_some() { crate::op_log::planned("", "rejected", Some("stale_target"), Some("stale_target")); }
            return;
        }
        if !self.embedded_safe_format_patch(&plan){
            self.formatting.notice=Some((expected,"This command would change an embedded object boundary. Use Source; your Markdown is unchanged."));
            if pending.is_some(){crate::op_log::planned("", "rejected", Some("unsupported"), Some("embedded_boundary"));}
            tx.focus("input",false);return
        }
        let doc = self.active_doc().expect("verified source");
        let editor = doc.editor();
        let new_len = editor.text.len() - plan.range.len() + plan.replacement.len() + usize::from(doc.bom) * 3;
        if new_len as u64 > nomder_core::files::MAX_BYTES {
            self.formatting.notice = Some((expected, "Formatting would exceed the document editing limit."));
            if pending.is_some() { crate::op_log::planned("", "rejected", Some("too_large"), Some("document_limit")); }
            return;
        }
        if let Some(budget) = editor.input_budget()
            && !plan.replacement.is_empty()
            && budget.measure(&editor.text[..plan.range.start])
                + budget.measure(&editor.text[plan.range.end..])
                + budget.measure(&plan.replacement) > budget.max()
        {
            self.formatting.notice = Some((expected, "Formatting would exceed the editor's input limit."));
            if pending.is_some() { crate::op_log::planned("", "rejected", Some("too_large"), Some("input_limit")); }
            return;
        }
        let exact_image_insert=doc.mode==Mode::Live&&doc.live.as_ref().is_some_and(|l|
            l.view.patch_creates_native_image(&editor.text,plan.range.clone(),&plan.replacement));
        let exact_body_patch=doc.mode==Mode::Live&&doc.live.as_ref().is_some_and(|l|
            !l.view.math_objects.is_empty()||!l.view.math_diagnostics.is_empty()
            ||!l.view.diagram_objects.is_empty()||!l.view.diagram_diagnostics.is_empty());
        let exact=(exact_image_insert||exact_body_patch).then(||{
            let mut text=editor.text.clone();text.replace_range(plan.range.clone(),&plan.replacement);text
        });
        if exact.as_ref().is_some_and(|text|!text.is_char_boundary(plan.selection[0])||!text.is_char_boundary(plan.selection[1])){
            self.formatting.notice=Some((expected,"Cannot place the embedded-object caret safely. Your Markdown is unchanged."));return
        }
        let editor = self.active_doc_mut().expect("same source").editor_mut();
        let prior = editor.content_revision();
        editor.undo_group(|edit| {
            if let Some(text)=exact{
                // Native object insertion/neighbor formatting includes the certified
                // local CRLF spelling. Rune's ordinary insert normalizes it;
                // record one validated exact source snapshot instead.
                edit.replace_text_recorded(text);
                edit.set_selection(plan.selection[0],plan.selection[1]);
                return
            }
            edit.set_selection(plan.range.start, plan.range.end);
            if edit.range() != (plan.range.start, plan.range.end) {
                edit.set_selection(target.caret[0], target.caret[1]);
                return;
            }
            edit.insert(&plan.replacement);
            edit.set_selection(plan.selection[0], plan.selection[1]);
        });
        if editor.content_revision() != prior {
            self.formatting.notice = None;
            self.note_source_change(expected, tx);
            if pending.is_some() { crate::op_log::planned("", "applied", None, None); }
        } else if pending.is_some() {
            crate::op_log::planned("", "noop", Some("editor_selection_refused"), Some("editor_selection_refused"));
        }
        tx.focus("input", false);
    }

    pub(crate) fn note_source_change(&mut self, id: u64, tx: &mut Tx) {
        #[cfg(feature = "table-structure-edit")]
        if self.active_id() == Some(id) { self.dismiss_table_edit(); }
        if self.active_id() == Some(id) {
            self.dismiss_source_insert();
            self.dismiss_slash();
        }
        if let Some(doc) = self.docs.iter_mut().find(|d| d.id == id) {
            if doc.mode==super::Mode::Live {
                if doc.live.as_ref().is_some_and(|l|l.current(doc.editor())){
                    // Already accepted by the canonical Live transaction; do
                    // not clone image payloads for every ordinary keystroke.
                    doc.sync_live();
                }else{
                    let images:Vec<String>=doc.live.as_ref().map(|l|l.view.images.iter().map(|i|i.source_snapshot().to_owned()).collect()).unwrap_or_default();
                    let math:Vec<String>=doc.live.as_ref().map(|l|l.view.math_objects.iter().map(|m|m.source_snapshot().to_owned()).collect()).unwrap_or_default();
                    let diagrams:Vec<String>=doc.live.as_ref().map(|l|l.view.diagram_objects.iter().map(|m|m.source_snapshot().to_owned()).collect()).unwrap_or_default();
                    doc.sync_live();
                    if doc.live.as_ref().map_or(!images.is_empty()||!math.is_empty()||!diagrams.is_empty(),|l|
                        !l.view.images.iter().map(|i|i.source_snapshot()).eq(images.iter().map(String::as_str))
                        ||!l.view.math_objects.iter().map(|m|m.source_snapshot()).eq(math.iter().map(String::as_str))
                        ||!l.view.diagram_objects.iter().map(|m|m.source_snapshot()).eq(diagrams.iter().map(String::as_str))){
                        if let Some(l)=doc.live.as_mut(){l.rows.invalidate();}
                        tx.instant();
                    }
                }
            }
            if let Some(delay) = doc.edit_preview(std::time::Instant::now()) {
                tx.wake_after(delay);
            } else {
                self.search_index = None;
            }
            crate::workspace::incremental_md::observe_source_edit(self, id);
            self.note_edit(id, tx);
        }
    }
}

pub(crate) fn word_inside(source: &str, at: usize) -> Option<[usize; 2]> {
    if !source.is_char_boundary(at) { return None; }
    let lo = source.ceil_char_boundary(at.saturating_sub(1024));
    let hi = source.floor_char_boundary(at.saturating_add(1024).min(source.len()));
    let rel = at - lo;
    let bounded = ImeText { text: source[lo..hi].to_owned(), start: lo, selection: rel..rel };
    let word = bounded.word_at(rel);
    let start = lo + word.start;
    let end = lo + word.end;
    (start < at && at < end
        && (word.start > 0 || lo == 0) && (word.end < bounded.text.len() || hi == source.len())
        && source[start..end].chars().any(char::is_alphanumeric)).then_some([start, end])
}

#[cfg(test)]
mod tests;
