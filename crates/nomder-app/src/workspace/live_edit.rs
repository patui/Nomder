//! One bounded, discardable native input surface. It never saves or publishes a draft.
//! Every accepted edit is a single exact-range transaction in the existing source editor.
use super::{Document, Mode, State};
use nomder_core::live_edit::{
    BodyClass, Change, MAX_SOURCE_BYTES, Projection, Refusal, StructuralChange, StructuralEdit,
};
use rune::{Key, KeyEvent, TextEdit, Tx};
mod tables;
mod images;
mod body;
pub(crate) use body::{BodyDraftState,BodyTarget,MathTarget,draft_body_key};
pub(crate) mod diagram_diag;
pub(crate) mod math_diag;
pub(crate) use images::ImageTarget;
pub(crate) mod image_diag;
pub(crate) mod table_diag;
pub(crate) use tables::{CellFormatTarget, CellHitTarget, CellTarget, cell_key, cell_text_key, input_key};
#[cfg(feature = "table-structure-edit")]
pub(crate) use tables::{LiveTableActions, LiveTableMenu, TableActionAnchor};

/// Identity of the *mounted* native input. A stale callback for an earlier
/// surface on the same document must not gate or write its replacement.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct InputTarget {
    pub(crate) doc: u64,
    field: u64,
    epoch: u64,
}
impl InputTarget {
    pub(crate) fn epoch(self) -> u64 {
        self.epoch
    }

    pub(crate) fn bind(d: &Document) -> Option<Self> {
        Some(Self {
            doc: d.id,
            field: d.live.as_ref()?.field.model_id(),
            epoch: d.live.as_ref()?.input_epoch,
        })
    }
    pub(crate) fn matches(self, d: &Document) -> bool {
        d.id == self.doc
            && d.mode == Mode::Live
            && d.live
                .as_ref()
                .is_some_and(|l| self.field == l.field.model_id() && self.epoch == l.input_epoch)
    }
}

/// Structural controls preserve the real source selection; normal text edits move it
/// to the mapped visible caret. Both share the exact same canonical undo transaction.
enum AnchorPermission {
    Mapped,
    Image(usize),
    Body(BodyClass,usize),
}
enum SelectionAfter {
    Caret(usize),
    Preserve,
}

/// Captured by the watcher only when a different disk snapshot arrives while this
/// native field is already composing. It is never a capability to write the file.
/// The eventual Rune IME-commit event must still refer to this exact retained lens.
#[derive(Clone, Copy, PartialEq, Eq)]
struct ConflictIme {
    doc: u64,
    source_model: u64,
    source_revision: u64,
    field_model: u64,
    field_revision: u64,
    epoch: u64,
    selection: (usize, usize),
}

pub(crate) struct Surface {
    conflict_ime: Option<ConflictIme>,
    pub(crate) rows: crate::ui::live_rows::RowState,
    pub(crate) image_layout:crate::ui::live_images::LayoutState,
    pub(crate) math_layout:crate::ui::live_math::LayoutState,
    pub(crate) diagram_layout:crate::ui::live_mermaid::LayoutState,
    pub(crate) field: TextEdit,
    pub(crate) cell: Option<tables::CellSurface>,
    pub(crate) pending_cell: Option<String>,
    pub(crate) view: Projection,
    pub(crate) pending: Option<String>,
    input_epoch: u64,
    source_model: u64,
    source_revision: u64,
    field_revision: u64,
    before: (usize, usize),
    canonical_selection: (usize, usize),
}

impl Surface {
    fn new(source: &TextEdit) -> Option<Self> {
        let started=std::time::Instant::now();
        let view=match Projection::parse_with_tables(&source.text,tables::resolve){
            Ok(v)=>v,Err(reason)=>{table_diag::projection_failure(source.model_id(),source.content_revision(),source.text.len(),reason,started);return None;}
        };
        table_diag::projection(&view,source.model_id(),source.content_revision(),source.text.len(),"entry",started);
        image_diag::projection(&view,source.model_id(),source.content_revision(),started);
        math_diag::projection(&view,source.model_id(),source.content_revision(),started);
        diagram_diag::projection(&view,source.model_id(),source.content_revision(),started);
        let cell = tables::CellSurface::from_selection(&view, source, None);
        let mut field = TextEdit::new(&view.visible);
        let before = (
            view.to_display(source.anchor),
            view.to_display(source.focus),
        );
        field.set_selection(before.0, before.1);
        Some(Self {
            conflict_ime: None,
            rows: Default::default(),
            image_layout:Default::default(),
            math_layout:Default::default(),
            diagram_layout:Default::default(),
            field_revision: field.content_revision(),
            field,
            cell,
            pending_cell: None,
            view,
            pending: None,
            input_epoch: 0,
            source_model: source.model_id(),
            source_revision: source.content_revision(),
            before,
            canonical_selection: (source.anchor, source.focus),
        })
    }
    pub(crate) fn guarded_for_ui(&self) -> bool {
        self.guarded()
    }
    pub(crate) fn current(&self, source: &TextEdit) -> bool {
        (self.source_model, self.source_revision) == (source.model_id(), source.content_revision())
    }
    fn ime_origin(&self, doc: u64) -> ConflictIme {
        ConflictIme {
            doc,
            source_model: self.source_model,
            source_revision: self.source_revision,
            field_model: self.field.model_id(),
            field_revision: self.field_revision,
            epoch: self.input_epoch,
            selection: self.before,
        }
    }

    fn plan_input(
        &self,
        d: &Document,
        before: (usize, usize),
        proposed: &str,
        focus: usize,
        pinned_local_commit: bool,
    ) -> Option<Change> {
        let source = d.editor();
        if !self.current(source)
            || source.is_secure()
            || source.is_rich()
            || source.is_single_line()
            || source.has_display_transforms()
            || source.is_composing()
            || source.has_extra_carets()
            || (d.disk_changed && !pinned_local_commit)
            || self.field.has_extra_carets()
            || self.pending.is_some()
            || self.cell.is_some()
            || self.cell_guarded()
        {
            return None;
        }
        self.view.plan(&source.text, before, proposed, focus).ok()
    }
    /// A structural command has no permission to infer a different canonical
    /// target or participate in a pinned IME commit. No field/clipboard/history
    /// change may precede this preflight.
    fn structural_plan(
        &self,
        d: &Document,
        command: StructuralEdit,
    ) -> Result<Option<StructuralChange>, Refusal> {
        let source = d.editor();
        let selection = (self.field.anchor, self.field.focus);
        if !d.editable()
            || d.disk_changed
            || !self.current(source)
            || self.pending.is_some()
            || self.cell.is_some()
            || self.cell_guarded()
            || self.field.is_composing()
            || self.field.has_extra_carets()
            || self.field_revision != self.field.content_revision()
            || self.field.text != self.view.visible
            || source.is_secure()
            || source.is_rich()
            || !source.is_plain()
            || source.is_single_line()
            || source.has_display_transforms()
            || source.is_composing()
            || source.has_extra_carets()
        {
            return Err(Refusal::Stale);
        }
        let plan = self
            .view
            .structural_edit(&source.text, selection, command)?;
        if plan
            .as_ref()
            .is_some_and(|p| p.source_before != (source.anchor, source.focus))
        {
            return Err(Refusal::Stale);
        }
        Ok(plan)
    }

    /// One exact source snapshot transaction, never several fallible insertions.
    /// Rune's ordinary insertion sanitizes CRLF: the validated candidate must be
    /// assigned byte-for-byte via recorded replacement, inside one source Undo
    /// group. The native lens is then reprojected, never independently edited.
    fn apply_structural_source(&mut self, source: &mut TextEdit, change: StructuralChange) -> bool {
        self.apply_certified_source(source,change,AnchorPermission::Mapped)
    }
    // Permit an otherwise unmapped anchor only for the exact protected object
    // expressly authorized by its own source-certified command.
    fn apply_certified_source(&mut self,source:&mut TextEdit,change:StructuralChange,permit:AnchorPermission)->bool{
        let StructuralChange {
            expected,
            source_before,
            candidate,
            source_after,
            next,
        } = change;
        if !self.current(source)
            || source.text != expected
            || source.text == candidate
            || source_before != (source.anchor, source.focus)
            || candidate.len() > MAX_SOURCE_BYTES
            || !candidate.is_char_boundary(source_after.0)
            || !candidate.is_char_boundary(source_after.1)
            || source.is_secure()
            || source.is_rich()
            || !source.is_plain()
            || source.is_single_line()
            || source.has_display_transforms()
            || source.is_composing()
            || source.has_extra_carets()
            || source
                .input_budget()
                .is_some_and(|b| b.measure(&candidate) > b.max())
        {
            return false;
        }
        let after = (
            next.to_display(source_after.0),
            next.to_display(source_after.1),
        );
        // This also proves the directed source endpoints have a new visible
        // mapping. The check is done before any canonical or clipboard mutation.
        let object_anchor=match permit{
            AnchorPermission::Mapped=>false,
            AnchorPermission::Image(at)=>source_after==(at,at)&&next.image_anchor_selection(source_after),
            AnchorPermission::Body(BodyClass::Math,at)=>source_after==(at,at)&&next.math_anchor_selection(source_after),
            AnchorPermission::Body(BodyClass::Mermaid,at)=>source_after==(at,at)&&next.diagram_anchor_selection(source_after),
        };
        if next.source_selection(after.0, after.1).ok() != Some(source_after)&&!object_anchor {
            return false;
        }
        source.undo_group(|s| {
            s.replace_text_recorded(candidate);
            s.set_selection(source_after.0, source_after.1);
        });
        debug_assert_eq!((source.anchor, source.focus), source_after);
        self.source_revision = source.content_revision();
        self.canonical_selection = source_after;
        self.input_epoch = self.input_epoch.wrapping_add(1);
        if self.field.text != next.visible {
            self.field.replace_text(&next.visible);
        }
        self.field.set_selection(after.0, after.1);
        debug_assert_eq!((self.field.anchor, self.field.focus), after);
        self.view = next;
        self.finish_field();
        true
    }

    /// Apply a verified display proposal only through the single source undo owner.
    /// Cut calls this *before* touching either its displayed selection or clipboard.
    fn apply_source(
        &mut self,
        source: &mut TextEdit,
        change: Change,
        after: SelectionAfter,
    ) -> bool {
        let exact_code = change.exact_code;
        let range = change.source;
        let replacement = change.replacement;
        if let Some(b) = source.input_budget()
            && b.measure(&source.text[..range.start])
                + b.measure(&source.text[range.end..])
                + b.measure(&replacement)
                > b.max()
        {
            return false;
        }
        let prior = (source.anchor, source.focus);
        let next_selection = match after {
            SelectionAfter::Caret(visible_focus) => {
                let caret = change
                    .next
                    .caret(visible_focus)
                    .unwrap_or(range.start + replacement.len());
                (caret, caret)
            }
            SelectionAfter::Preserve => prior,
        };
        let applied = if exact_code {
            // The validated body splice may contain a CRLF. Rune insert()
            // sanitizes LF and could invalidate the proven projection.
            // Use the same recorded single-source transaction as list edits.
            if !source.text.is_char_boundary(range.start)
                || !source.text.is_char_boundary(range.end)
                || range.start > range.end
            {
                return false;
            }
            let mut candidate = source.text.clone();
            candidate.replace_range(range.clone(), &replacement);
            if !candidate.is_char_boundary(next_selection.0)
                || !candidate.is_char_boundary(next_selection.1)
                || change
                    .next
                    .source_selection(
                        change.next.to_display(next_selection.0),
                        change.next.to_display(next_selection.1),
                    )
                    .ok()
                    != Some(next_selection)
            {
                return false;
            }
            source.undo_group(|s| {
                s.replace_text_recorded(candidate);
                s.set_selection(next_selection.0, next_selection.1);
            });
            true
        } else {
            source.undo_group(|s| {
                s.set_selection(range.start, range.end);
                if s.range() != (range.start, range.end) {
                    s.set_selection(prior.0, prior.1);
                    return false;
                }
                s.insert(&replacement);
                s.set_selection(next_selection.0, next_selection.1);
                true
            })
        };
        if applied {
            self.canonical_selection = (source.anchor, source.focus);
            self.source_revision = source.content_revision();
            self.view = change.next;
        }
        applied
    }
    fn finish_field(&mut self) {
        self.conflict_ime = None;
        self.before = (self.field.anchor, self.field.focus);
        self.field_revision = self.field.content_revision();
        self.field.clear_history();
    }
    fn input(&mut self) -> Option<&mut TextEdit> {
        if self.pending.is_some() || self.cell_guarded() {
            return None;
        }
        if self.field.content_revision() == self.field_revision {
            self.before = (self.field.anchor, self.field.focus);
        }
        Some(&mut self.field)
    }
}

impl Document {
    /// The canonical editor remains frozen at the local baseline during preedit.
    /// Capture the current target before publishing the disk-conflict notification.
    pub(super) fn pin_live_composition_before_disk_change(&mut self) {
        let can_pin_cell = self
            .live
            .as_ref()
            .is_some_and(|l| self.mode == Mode::Live && l.current(self.editor()));
        let id = self.id;
        let source_bytes=if can_pin_cell {self.editor().text.len()}else{0};
        if can_pin_cell && self.live.as_mut().is_some_and(|l| l.pin_cell(id,source_bytes)) {
            return;
        }
        let pin = self
            .live
            .as_ref()
            .filter(|l| {
                self.mode == Mode::Live
                    && l.current(self.editor())
                    && l.pending.is_none()
                    && l.field.is_composing()
                    && l.field.content_revision() == l.field_revision
            })
            .map(|l| l.ime_origin(self.id));
        if let Some(l) = self.live.as_mut() {
            l.conflict_ime = pin;
        }
    }

    pub(crate) fn supports_live(&self) -> bool {
        self.large.is_none() && self.resident() && self.editor().text.len() <= MAX_SOURCE_BYTES
    }
    #[cfg(test)]
    pub(crate) fn pending_live(&self) -> bool {
        self.live
            .as_ref()
            .is_some_and(|x| x.pending.is_some() || x.pending_cell.is_some())
    }
    /// Input owned by the native composition or explicitly awaiting recovery must
    /// survive bulk-close, reload, watcher, restore, and workspace Trash paths.
    pub(crate) fn live_guarded(&self) -> bool {
        self.live.as_ref().is_some_and(|l| l.guarded())
    }

    pub(crate) fn live_cell_guarded(&self) -> bool {
        self.live.as_ref().is_some_and(|l| l.cell_guarded())
    }
    /// The Markdown formatting toolbar cannot use a code-body selection as
    /// permission to edit a fence or interpret literal code as a Markdown list.
    pub(crate) fn live_code_selection(&self) -> bool {
        self.mode == Mode::Live
            && self
                .live
                .as_ref()
                .is_some_and(|l| l.view.touches_code(l.field.anchor, l.field.focus))
    }
    pub(crate) fn mapped_live_selection(&self) -> bool {
        if self.mode != Mode::Live {
            return true;
        }
        let Some(l) = &self.live else { return false };
        l.current(self.editor())
            && l.cell.is_none()
            && !self.live_guarded()
            && l.field.content_revision() == l.field_revision
            && l.view
                .source_selection(l.field.anchor, l.field.focus)
                .is_ok_and(|range| range == (self.editor().anchor, self.editor().focus))
    }
    pub(crate) fn sync_live(&mut self) -> bool {
        if self.mode != Mode::Live {
            return self.live.take().is_some();
        }
        let Some(source) = self.resident().then(|| self.editor()) else {
            return false;
        };
        if self.live.as_ref().is_some_and(|x| x.current(source)) {
            let canonical = (source.anchor, source.focus);
            let needs = self.live.as_ref().is_some_and(|l| {
                l.canonical_selection != canonical
                    && !l.guarded()
                    && l.field.content_revision() == l.field_revision
            });
            if !needs {
                return false;
            }
            let rebound = self.live.as_ref().and_then(|l| {
                tables::CellSurface::from_selection(&l.view, source, l.cell_return_main())
            });
            let l = self.live.as_mut().expect("current view");
            {
                let visible = (
                    l.view.to_display(canonical.0),
                    l.view.to_display(canonical.1),
                );
                l.field.set_selection(visible.0, visible.1);
                l.before = visible;
                l.canonical_selection = canonical;
                l.cell = rebound;
                l.rows.invalidate();
                return true;
            }
        }
        if let Some(old)=self.live.as_ref(){old.log_canceled_pin_refresh(source.content_revision());}
        let projection_started=std::time::Instant::now();
        // Canonical commands such as list Enter/Undo can change the projection
        // while the same source model is still mounted. Reuse the native lens
        // (scroll/focus) but retire every callback ticket for the old revision.
        // Never overwrite composing, tentative or explicitly unapplied input.
        let reuse = self.live.as_ref().is_some_and(|l| {
            l.source_model == source.model_id()
                && !l.guarded()
                && l.field.content_revision() == l.field_revision
        });
        if reuse
            && let Some(view) = self
                .live
                .as_ref()
                .and_then(|l| l.view.reproject(&source.text).ok())
        {
            let selection = (source.anchor, source.focus);
            let revision = source.content_revision();
            table_diag::projection(&view,source.model_id(),revision,source.text.len(),"refresh",projection_started);
            image_diag::projection(&view,source.model_id(),revision,projection_started);
            math_diag::projection(&view,source.model_id(),revision,projection_started);
            diagram_diag::projection(&view,source.model_id(),revision,projection_started);
            let visible = (view.to_display(selection.0), view.to_display(selection.1));
            let return_main = self.live.as_ref().and_then(|l| l.cell_return_main());
            let cell = tables::CellSurface::from_selection(&view, source, return_main);
            let l = self.live.as_mut().expect("reusable native surface");
            l.input_epoch = l.input_epoch.wrapping_add(1);
            if l.field.text != view.visible {
                l.field.replace_text(&view.visible);
            }
            l.field.set_selection(visible.0, visible.1);
            l.canonical_selection = selection;
            l.source_revision = revision;
            l.view = view;
            l.cell = cell;
            l.rows.invalidate();
            l.finish_field();
            return true;
        }
        let mut next = Surface::new(source);
        // No stale IME composition may be synthesized into a newly loaded
        // document. Preserve the visible attempt for explicit recovery instead.
        if let Some(old) = self.live.as_mut() {
            if old.pending.is_none() && old.field.is_composing() {
                old.pending = Some(old.field.display().0);
            }
            if old.pending_cell.is_none()
                && old.cell.as_ref().is_some_and(|c| c.field.is_composing())
            {
                old.pending_cell = old.cell.as_ref().map(|c| c.field.display().0);
            }
            if (old.pending.is_some() || old.pending_cell.is_some()) && next.is_none() {
                // Keep the recovery controls mounted even if the replacement is above
                // W1's size budget. Explicit discard will then reveal Source.
                return false;
            }
            if let Some(new) = next.as_mut() {
                new.pending = old.pending.take();
                new.pending_cell = old.pending_cell.take();
            }
        }
        if next.is_none() {
            self.mode = Mode::Editor;
            self.live_source_fallback = true;
        }
        self.live = next;
        true
    }
}

impl State {
    /// Lossless presentation fallback: no source transaction, save, or history
    /// step. The selection stays at the original canonical byte endpoints.
    pub(crate) fn fallback_live_rows(&mut self, target: InputTarget) {
        let Some(d) = self.active_doc_mut().filter(|d| target.matches(d)) else {
            return;
        };
        let Some(l) = d.live.as_ref() else { return };
        if !l.current(d.editor())
            || l.guarded()
            || l.field.content_revision() != l.field_revision
            || l.view.lines.is_empty()
        {
            return;
        }
        let Ok(view) = Projection::with_verbatim_rows(&d.editor().text) else {
            return;
        };
        let canon = (d.editor().anchor, d.editor().focus);
        let visible = (view.to_display(canon.0), view.to_display(canon.1));
        let l = d.live.as_mut().expect("validated native field");
        l.input_epoch = l.input_epoch.wrapping_add(1);
        l.field.replace_text(&view.visible);
        l.field.set_selection(visible.0, visible.1);
        l.view = view;
        l.cell = None;
        l.rows.invalidate();
        l.canonical_selection = canon;
        l.finish_field();
        self.status = "This layout displays structured blocks as original Markdown.".into();
    }
    /// Called only by a geometry-certified semantic checkbox, not by body clicks.
    pub(crate) fn apply_live_task(&mut self, target: InputTarget, row: usize, tx: &mut Tx) {
        let Some(d) = self.active_doc_mut().filter(|d| target.matches(d)) else {
            return;
        };
        let Some(l) = d.live.as_ref() else { return };
        let source = d.editor();
        if !d.editable()
            || d.disk_changed
            || !l.current(source)
            || l.guarded()
            || l.field_revision != l.field.content_revision()
            || source.is_secure()
            || source.is_rich()
            || source.is_single_line()
            || source.is_composing()
            || source.has_extra_carets()
            || source.has_display_transforms()
        {
            return;
        }
        let Ok(change) = l.view.toggle_task(&source.text, row) else {
            return;
        };
        let mut l = d.live.take().expect("validated task surface");
        let accepted = l.apply_source(d.editor_mut(), change, SelectionAfter::Preserve);
        if accepted {
            l.finish_field();
        }
        d.live = Some(l);
        if accepted {
            self.note_source_change(target.doc, tx);
        }
    }
    pub(crate) fn live_input(&mut self, target: InputTarget) -> Option<&mut TextEdit> {
        if self.body_draft().is_some(){return None}
        let d = self.active_doc_mut().filter(|d| target.matches(d))?;
        if !d.live.as_ref().is_some_and(|s| s.current(d.editor())) {
            return None;
        }
        d.live.as_mut()?.input()
    }
    pub(crate) fn live_selection(&mut self, target: InputTarget) {
        if self.body_draft().is_some(){return}
        let Some(d) = self.active_doc_mut().filter(|d| target.matches(d)) else {
            return;
        };
        let Some(l) = d.live.as_ref() else { return };
        if !l.current(d.editor())
            || l.field_revision != l.field.content_revision()
            || l.field.is_composing()
            || l.cell.is_some()
            || l.cell_guarded()
        {
            return;
        }
        if let Ok((a, b)) = l.view.source_selection(l.field.anchor, l.field.focus) {
            d.editor_mut().set_selection(a, b);
            if let Some(l) = d.live.as_mut() {
                l.canonical_selection = (a, b);
            }
        }
    }
    /// Copy exposes visible text. For Cut, the clipboard must not change until
    /// the canonical source transaction succeeds. Rune's normal field-cut
    /// writes the clipboard *before* deleting, and its hook returning None is
    /// not a veto. Consume the mutation here, then detach the old input lens
    /// before the toolkit can attempt its default cut or replace the clipboard.
    pub(crate) fn live_copy(
        &mut self,
        target: InputTarget,
        cut: bool,
        tx: &mut Tx,
    ) -> Option<rune::ClipboardContent> {
        if self.body_draft().is_some(){return None}
        // A native child currently owns composition/recovery. Do not retire
        // its exact input epoch because the outer clipboard path was invoked;
        // the outer accessor is unavailable and its anchor is collapsed.
        if let Some(l) = self
            .active_doc()
            .filter(|d| target.matches(d))
            .and_then(|d| d.live.as_ref())
            .filter(|l| l.cell_guarded())
        {
            tx.focus(l.focus_key(), false);
            return None;
        }
        if !cut {
            if let Some(l) = self
                .active_doc_mut()
                .filter(|d| target.matches(d))
                .and_then(|d| d.live.as_mut())
            {
                if l.view.touches_embedded_object(l.field.anchor, l.field.focus) {
                    l.input_epoch = l.input_epoch.wrapping_add(1);
                    self.status="Copy a table cell separately or use Source to copy across embedded objects. The clipboard is unchanged.".into();
                }
            }
            return None;
        }
        let d = self.active_doc_mut().filter(|d| target.matches(d))?;
        let mut l = d.live.take()?;
        // The normal copy path must not run after any cut decision.
        l.input_epoch += 1;
        if !l.current(d.editor()) || l.guarded() || l.cell.is_some() || !l.field.has_any_selection()
        {
            d.live = Some(l);
            return None;
        }
        if l.field.is_composing() {
            d.live = Some(l);
            self.status = "Finish composing before cutting. Your clipboard is unchanged.".into();
            return None;
        }
        let sel = (l.field.anchor, l.field.focus);
        let (a, b) = l.field.range();
        let copied = l.field.selected().to_owned();
        let mut proposed = l.field.text.clone();
        proposed.replace_range(a..b, "");
        let structural = l.structural_plan(d, StructuralEdit::Cut);
        let accepted = match structural {
            Ok(Some(change)) => l.apply_structural_source(d.editor_mut(), change),
            Ok(None) => {
                let accepted = l
                    .plan_input(d, sel, &proposed, a, false)
                    .is_some_and(|change| {
                        l.apply_source(d.editor_mut(), change, SelectionAfter::Caret(a))
                    });
                if accepted {
                    l.field.insert("");
                    l.finish_field();
                }
                accepted
            }
            Err(_) => false,
        };
        if accepted {
            d.live = Some(l);
            self.status.clear();
            self.note_source_change(target.doc, tx);
            tx.copy(copied);
        } else {
            // Do not touch the field: its identity, selection, and native focus
            // must survive the refused cut. There is no pending typed data.
            d.live = Some(l);
            self.status="Cannot cut across this Markdown structure in Live Edit. Your document and clipboard are unchanged.".into();
        }
        None
    }
    /// Do not allocate or truncate a huge clipboard payload in the native mirror.
    /// Plain text has a defined source plan; binary/file paste remains available in Source.
    pub(crate) fn live_paste_guard(
        &mut self,
        target: InputTarget,
        c: &rune::ClipboardContent,
        tx: &mut Tx,
    ) -> bool {
        if self.body_draft().is_some(){return true}
        let Some(d) = self.active_doc().filter(|d| target.matches(d)) else {
            return true;
        };
        let l = d.live.as_ref().expect("bound input");
        if !l.current(d.editor()) || l.guarded() || l.cell.is_some() {
            return true;
        }
        if l.view.touches_embedded_object(l.field.anchor, l.field.focus) {
            self.status =
                "Use a table cell or Source to paste across embedded objects. Your Markdown is unchanged.".into();
            return true;
        }
        if c.text().is_empty() && (c.image().is_some() || !c.files().is_empty()) {
            self.status = "Use Source to insert files or images. The document is unchanged.".into();
            return true;
        }
        let (a, b) = l.field.range();
        if l.field
            .text
            .len()
            .saturating_sub(b - a)
            .saturating_add(c.text().len())
            > MAX_SOURCE_BYTES
        {
            self.status="This paste exceeds Live Edit’s 256 KiB limit. Use Source; your clipboard is unchanged.".into();
            return true;
        }
        // Rune's native paste intentionally normalizes CRLF. In certified
        // code bodies, preserve the supplied CRLF payload as an exact source
        // splice instead; the same single canonical undo owner writes.
        if c.text().contains('\r') && d.live_code_selection() {
            return self.live_paste_exact_code(target, c.text(), tx);
        }
        false
    }
    fn live_paste_exact_code(&mut self, target: InputTarget, content: &str, tx: &mut Tx) -> bool {
        let Some(d) = self
            .active_doc_mut()
            .filter(|d| target.matches(d) && d.editable())
        else {
            return true;
        };
        let Some(mut l) = d.live.take() else {
            return true;
        };
        if l.field.is_composing()
            || l.pending.is_some()
            || !l.current(d.editor())
            || l.field_revision != l.field.content_revision()
            || l.field.text != l.view.visible
        {
            d.live = Some(l);
            self.status =
                "Finish the current Live Edit before pasting. Your clipboard is unchanged.".into();
            return true;
        }
        let selection = (l.field.anchor, l.field.focus);
        let (a, b) = l.field.range();
        let mut proposed = l.view.visible.clone();
        proposed.replace_range(a..b, content);
        let after = a + content.len();
        let accepted = l
            .plan_input(d, selection, &proposed, after, false)
            .is_some_and(|change| {
                change.exact_code
                    && l.apply_source(d.editor_mut(), change, SelectionAfter::Caret(after))
            });
        l.input_epoch = l.input_epoch.wrapping_add(1);
        if accepted {
            l.field.replace_text(&l.view.visible);
            l.field.set_selection(after, after);
            l.finish_field();
            d.live = Some(l);
            self.status.clear();
            self.note_source_change(target.doc, tx);
            tx.focus("input", false);
        } else {
            l.pending = Some(proposed);
            d.live = Some(l);
            self.status = "Live Edit kept the original Markdown. Review the unapplied edit.".into();
        }
        true
    }
    pub(crate) fn live_changed(&mut self, target: InputTarget, tx: &mut Tx) {
        if self.body_draft().is_some(){return}
        let can_recover = self.autosave && self.drafts.is_some();
        let Some(d) = self.active_doc_mut().filter(|d| target.matches(d)) else {
            return;
        };
        let Some(mut l) = d.live.take() else { return };
        if l.field.text == l.view.visible {
            l.conflict_ime = None;
            l.field_revision = l.field.content_revision();
            l.field.clear_history();
            d.live = Some(l);
            return;
        }
        let pin = l.conflict_ime.take();
        let same_origin_ime = d.disk_changed
            && tx.input_cause() == Some(rune::InputCause::ImeCommit)
            && pin == Some(l.ime_origin(d.id));
        let local_conflict_commit = same_origin_ime && can_recover;
        let change = l.plan_input(
            d,
            l.before,
            &l.field.text,
            l.field.focus,
            local_conflict_commit,
        );
        if change.is_some_and(|change| {
            l.apply_source(d.editor_mut(), change, SelectionAfter::Caret(l.field.focus))
        }) {
            l.finish_field();
            d.live = Some(l);
            self.finish_live_source_commit(target.doc, local_conflict_commit, tx);
            return;
        }
        // Do not repair an unsafe mutation after changing the canonical source.
        // The proposed field payload remains available to copy or explicitly discard.
        let proposed = l.field.text.clone();
        if let Some(mut restored) = Surface::new(d.editor()) {
            restored.pending = Some(proposed);
            d.live = Some(restored);
        } else {
            l.pending = Some(proposed);
            d.live = Some(l);
        }
        self.status = if same_origin_ime && !can_recover {
            "Local recovery is unavailable. Your input was not applied. Copy the attempted version before discarding it."
        } else {
            "Live Edit kept the original Markdown. Review the unapplied edit."
        }.into();
    }
    fn finish_live_source_commit(&mut self, doc: u64, local_conflict_commit: bool, tx: &mut Tx) {
        self.note_source_change(doc, tx);
        if local_conflict_commit {
            // Use journal persistence directly; this path has no source-file
            // writer. The already-scheduled recovery retry remains on error.
            if let Some(i) = self
                .active_index()
                .filter(|&i| self.docs[i].id == doc && self.docs[i].has_disk_conflict())
            {
                match self.checkpoint(i) {
                    Ok(()) => {
                        self.docs[i].autosave_due = None;
                        self.docs[i].autosave_note = Some("Local input kept in a recovery draft. The file on disk was not changed.".into());
                    }
                    Err(error) => {
                        self.status = format!(
                            "Your input is still open, but its recovery draft could not be stored: {error}. The file on disk was not changed."
                        );
                    }
                }
            }
        }
    }
    fn live_structural_key(
        &mut self,
        target: InputTarget,
        ev: &KeyEvent,
        tx: &mut Tx,
    ) -> Option<bool> {
        // Ctrl+Tab and Alt/Command navigation are not structural commands.
        if ev.mods.ctrl || ev.mods.cmd || ev.mods.alt || ev.mods.logo {
            return None;
        }
        if ev.key == Key::Enter {
            let d = self.active_doc()?;
            // Only code consumes Enter here. Outside code retain the W2 list
            // Enter/normal native route. Leave an active composition to Rune.
            if !target.matches(d)
                || !d.live_code_selection()
                || d.live.as_ref().is_some_and(|l| l.field.is_composing())
            {
                return None;
            }
        }
        let command = match ev.key {
            Key::Enter => StructuralEdit::Enter,
            Key::Backspace if !ev.mods.shift => StructuralEdit::Backspace,
            Key::Delete if !ev.mods.shift => StructuralEdit::Delete,
            Key::Tab if ev.mods.shift => StructuralEdit::Outdent,
            Key::Tab => StructuralEdit::Indent,
            _ => return None,
        };
        let Some(d) = self.active_doc_mut().filter(|d| target.matches(d)) else {
            return Some(true);
        };
        let Some(l) = d.live.as_ref() else {
            return Some(true);
        };
        let plan = l.structural_plan(d, command);
        let refusal = if l.field.is_composing() {
            "Finish or cancel the current input composition first. Your Markdown is unchanged."
        } else if l.pending.is_some() {
            "Review the unapplied edit before editing again. Your Markdown is unchanged."
        } else if d.disk_changed {
            "Resolve the external file change before editing this structure. Your Markdown is unchanged."
        } else if matches!(&plan, Err(Refusal::Limit)) {
            "This edit exceeds the Live Edit size limit. Use Source; your Markdown is unchanged."
        } else {
            "This structural edit is not available in Live Edit. Your Markdown is unchanged. Use Source for this structure."
        };
        let accepted = match plan {
            Ok(None) => return Some(false),
            Ok(Some(change)) => {
                let mut l = d.live.take().expect("validated structural lens");
                let accepted = l.apply_structural_source(d.editor_mut(), change);
                d.live = Some(l);
                accepted
            }
            Err(_) => false,
        };
        if accepted {
            self.status.clear();
            self.note_source_change(target.doc, tx);
            tx.focus("input", false);
        } else {
            self.status = refusal.into();
        }
        Some(true)
    }

    /// Only the focused native text field invokes structural keys. Checkbox
    /// chrome also invokes live_key for canonical Undo/Redo, but its Tab and
    /// Delete must never act on a retained editor selection.
    pub(crate) fn live_input_key(
        &mut self,
        target: InputTarget,
        ev: &KeyEvent,
        tx: &mut Tx,
    ) -> bool {
        if self.body_draft().is_some(){return true}
        if let Some(l) = self
            .active_doc()
            .filter(|d| target.matches(d))
            .and_then(|d| d.live.as_ref())
        {
            // A late main-field keyboard event cannot address the protected
            // anchor during the child's active composition/recovery.
            if l.cell_guarded() {
                tx.focus(l.focus_key(), false);
                return true;
            }
            if ev.edit_command() == Some('c') && l.view.touches_embedded_object(l.field.anchor, l.field.focus)
            {
                self.status =
                    "Copy a table cell separately or open Source to copy across embedded objects. Clipboard unchanged.".into();
                return true;
            }
            if ev.key == Key::Enter
                && !ev.mods.ctrl
                && !ev.mods.cmd
                && !ev.mods.alt
                && !ev.mods.logo
                && l.field.anchor == l.field.focus
            {
                if let Some(image)=l.view.images.iter().find(|i|i.anchor==l.field.focus)
                    && let Some(d)=self.active_doc()
                    && let Some(address)=ImageTarget::bind(d,image){
                    self.begin_live_image_edit(address,tx);
                    return true
                }
                if let Some(m)=l.view.math_objects.iter().find(|m|m.anchor==l.field.focus)
                    &&let Some(d)=self.active_doc()&&let Some(address)=MathTarget::bind(d,m){
                    self.begin_live_body_edit(address,tx);return true
                }
                if let Some(m)=l.view.diagram_objects.iter().find(|m|m.anchor==l.field.focus)
                    &&let Some(d)=self.active_doc()&&let Some(address)=BodyTarget::bind_diagram(d,m){
                    self.begin_live_body_edit(address,tx);return true
                }
                if let Some(t) = l.view.tables.iter().find(|t| t.anchor == l.field.focus) {
                    let a = nomder_core::live_edit::CellAddress {
                        table_start: t.source.start,
                        row: nomder_core::table_edit::Row::Header,
                        column: 0,
                    };
                    self.activate_live_cell(target, a, tx);
                    return true;
                }
            }
        }
        if let Some(handled) = self.live_structural_key(target, ev, tx) {
            return handled;
        }
        self.live_key(target, ev, tx)
    }
    pub(crate) fn live_key(&mut self, target: InputTarget, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if self.body_draft().is_some(){return true}
        let redo = match ev.edit_command() {
            Some('z') => ev.mods.shift,
            Some('y') if !cfg!(target_os = "macos") => true,
            _ => return false,
        };
        let Some(d) = self.active_doc_mut().filter(|d| target.matches(d)) else {
            return false;
        };
        if let Some(c) = d.live.as_mut().and_then(|l| l.cell.as_mut())
            && c.field.is_composing()
        {
            c.field.cancel_composition();
            return true;
        }
        if let Some(l) = d.live.as_mut()
            && l.field.is_composing()
        {
            // Match Rune Undo during composition: cancel preedit, do not undo source text.
            l.field.cancel_composition();
            return true;
        }
        if !d.live.as_ref().is_some_and(|l| {
            l.current(d.editor()) && l.pending.is_none() && l.pending_cell.is_none()
        }) {
            return true;
        }
        let rev = d.editor().content_revision();
        let model=d.editor().model_id();
        // Only a history operation changing an actual native table's
        // certified bytes needs an atomic table/widget geometry commit.
        // Comparing exact table snapshots ignores unrelated source edits
        // that merely translate their absolute offsets.
        let previous_tables: Vec<String> = d
            .live
            .as_ref()
            .map(|l| {
                l.view
                    .tables
                    .iter()
                    .map(|t| t.source_snapshot().to_owned())
                    .collect()
            })
            .unwrap_or_default();
        let previous_images:Vec<String>=d.live.as_ref().map(|l|l.view.images.iter().map(|i|i.source_snapshot().to_owned()).collect()).unwrap_or_default();
        let previous_math:Vec<String>=d.live.as_ref().map(|l|l.view.math_objects.iter().map(|m|m.source_snapshot().to_owned()).collect()).unwrap_or_default();
        let previous_diagrams:Vec<String>=d.live.as_ref().map(|l|l.view.diagram_objects.iter().map(|m|m.source_snapshot().to_owned()).collect()).unwrap_or_default();
        if redo {
            d.editor_mut().redo()
        } else {
            d.editor_mut().undo()
        }
        if rev != d.editor().content_revision() {
            d.sync_live();
            let table_changed = d.live.as_ref().map_or(!previous_tables.is_empty(), |l| {
                !l.view
                    .tables
                    .iter()
                    .map(|t| t.source_snapshot())
                    .eq(previous_tables.iter().map(String::as_str))
            });
            if !previous_tables.is_empty() || d.live.as_ref().is_some_and(|l|!l.view.tables.is_empty()){
                table_diag::history(if redo{table_diag::Operation::Redo}else{table_diag::Operation::Undo},table_diag::Outcome::Accepted,model,rev,d.editor().content_revision(),previous_tables.len(),table_changed);
            }
            let image_changed=d.live.as_ref().map_or(!previous_images.is_empty(),|l|
                !l.view.images.iter().map(|i|i.source_snapshot()).eq(previous_images.iter().map(String::as_str)));
            if !previous_images.is_empty()||d.live.as_ref().is_some_and(|l|!l.view.images.is_empty()){
                image_diag::history(redo,model,rev,d.editor().content_revision(),previous_images.len(),image_changed);
            }
            let math_changed=d.live.as_ref().map_or(!previous_math.is_empty(),|l|
                !l.view.math_objects.iter().map(|m|m.source_snapshot()).eq(previous_math.iter().map(String::as_str)));
            if !previous_math.is_empty()||d.live.as_ref().is_some_and(|l|!l.view.math_objects.is_empty()){
                math_diag::history(redo,model,rev,d.editor().content_revision(),previous_math.len(),math_changed);
            }
            let diagram_changed=d.live.as_ref().map_or(!previous_diagrams.is_empty(),|l|
                !l.view.diagram_objects.iter().map(|m|m.source_snapshot()).eq(previous_diagrams.iter().map(String::as_str)));
            if !previous_diagrams.is_empty()||d.live.as_ref().is_some_and(|l|!l.view.diagram_objects.is_empty()){
                diagram_diag::history(redo,model,rev,d.editor().content_revision(),previous_diagrams.len(),diagram_changed);
            }
            if table_changed||image_changed||math_changed||diagram_changed {
                tx.instant();
            }
            let key = d
                .live
                .as_ref()
                .map(|l| l.focus_key())
                .unwrap_or_else(|| "input".into());
            self.note_source_change(target.doc, tx);
            tx.focus(key, false);
        }
        true
    }
}

#[cfg(test)]
mod image_proof_tests;
#[cfg(test)]
mod math_proof_tests;

#[cfg(test)]
mod diagram_proof_tests;
