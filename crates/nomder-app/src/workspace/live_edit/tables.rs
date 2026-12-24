//! Native table-cell input lens. Markdown source remains the only write,
//! undo, history and recovery owner. The outer field contains a display-only
//! object anchor; only this exact active cell may address its hidden source.
use super::*;
use nomder_core::{
    live_edit::{CellAddress, CellChange, CellLens, TableObject},
    table_edit::{RawTable, Row},
};

#[cfg(feature = "table-structure-edit")]
mod actions;
#[cfg(feature = "table-structure-edit")]
pub(crate) use actions::{LiveTableActions,LiveTableMenu,TableActionAnchor};

pub(super) fn resolve(raw: &str, at: usize) -> Option<RawTable> {
    #[cfg(feature = "table-structure-edit")]
    {
        super::super::table_edit::raw(raw, at, None)
    }
    #[cfg(not(feature = "table-structure-edit"))]
    {
        let _ = (raw, at);
        None
    }
}

pub(crate) fn cell_key(a: CellAddress) -> String {
    let row = match a.row {
        Row::Header => 0,
        Row::Body(i) => i + 1,
    };
    format!("live-table-cell-{}-{}-{}", a.table_start, row, a.column)
}
pub(crate) fn input_key(a: CellAddress) -> String {
    format!("{}-input", cell_key(a))
}
/// A displayed cell button carries source coordinates, unlike the main
/// visible text input. It must retire on every source revision even if the
/// outer visible coordinate model did not change.
#[derive(Clone, Copy)]
pub(crate) struct CellHitTarget {
    outer: InputTarget,
    source_model: u64,
    source_rev: u64,
    address: CellAddress,
}
impl CellHitTarget {
    pub(crate) fn bind(d: &Document, outer: InputTarget, address: CellAddress) -> Option<Self> {
        let l = d.live.as_ref()?;
        if !outer.matches(d) || l.view.cell_lens(address).is_none() {
            return None;
        }
        // This ticket describes the rendered certificate, not whatever new
        // canonical model is currently being installed. matches separately
        // rejects a stale certificate, including same-length replacements.
        Some(Self {
            outer,
            source_model: l.source_model,
            source_rev: l.source_revision,
            address,
        })
    }
    fn matches(self, d: &Document) -> bool {
        self.outer.matches(d)
            && d.editor().model_id() == self.source_model
            && d.editor().content_revision() == self.source_rev
            && d.live
                .as_ref()
                .is_some_and(|l| l.current(d.editor()) && l.view.cell_lens(self.address).is_some())
    }
}
#[derive(Clone, Copy)]
pub(crate) struct CellTarget {
    outer: InputTarget,
    address: CellAddress,
    field_model: u64,
    source_model: u64,
    source_rev: u64,
}
impl CellTarget {
    pub(crate) fn bind(d: &Document) -> Option<Self> {
        let l = d.live.as_ref()?;
        let c = l.cell.as_ref()?;
        Some(Self {
            outer: InputTarget::bind(d)?,
            address: c.lens.address,
            field_model: c.field.model_id(),
            source_model: l.source_model,
            source_rev: l.source_revision,
        })
    }
    fn matches(self, d: &Document) -> bool {
        self.outer.matches(d)
            && d.editor().model_id() == self.source_model
            && d.editor().content_revision() == self.source_rev
            && d.live
                .as_ref()
                .filter(|l| l.current(d.editor()))
                .and_then(|l| l.cell.as_ref())
                .is_some_and(|c| {
                    c.lens.address == self.address && c.field.model_id() == self.field_model
                })
    }
}
#[derive(Clone, PartialEq, Eq)]
pub(super) struct CellIme {
    doc: u64,
    source_model: u64,
    source_rev: u64,
    outer_epoch: u64,
    field_model: u64,
    field_rev: u64,
    lens: CellLens,
    before: (usize, usize),
}
pub(crate) struct CellSurface {
    pub(crate) field: TextEdit,
    pub(crate) lens: CellLens,
    field_revision: u64,
    before: (usize, usize),
    return_main: (usize, usize),
    pin: Option<CellIme>,
}
impl CellSurface {
    fn new(
        view: &Projection,
        raw: &str,
        lens: CellLens,
        local: (usize, usize),
        return_main: (usize, usize),
    ) -> Option<Self> {
        view.cell_selection(raw, &lens, local).ok()?;
        let mut field = TextEdit::new(raw.get(lens.window.clone())?);
        field.set_selection(local.0, local.1);
        Some(Self {
            field_revision: field.content_revision(),
            field,
            lens,
            before: local,
            return_main,
            pin: None,
        })
    }
    pub(super) fn from_selection(
        view: &Projection,
        source: &TextEdit,
        return_main: Option<(usize, usize)>,
    ) -> Option<Self> {
        let raw = &source.text;
        let sel = (source.anchor, source.focus);
        let lens = view.cell_lens_at(raw, sel)?;
        let local = (sel.0 - lens.window.start, sel.1 - lens.window.start);
        let fallback = view
            .table(lens.address.table_start)
            .map(|t| (t.anchor, t.anchor))?;
        Self::new(view, raw, lens, local, return_main.unwrap_or(fallback))
    }
    fn origin(&self, doc: u64, source_model: u64, source_rev: u64, outer_epoch: u64) -> CellIme {
        CellIme {
            doc,
            source_model,
            source_rev,
            outer_epoch,
            field_model: self.field.model_id(),
            field_rev: self.field_revision,
            lens: self.lens.clone(),
            before: self.before,
        }
    }
    fn finish(&mut self) {
        self.pin = None;
        self.before = (self.field.anchor, self.field.focus);
        self.field_revision = self.field.content_revision();
        self.field.clear_history();
    }
    fn input(&mut self) -> &mut TextEdit {
        if self.field.content_revision() == self.field_revision {
            self.before = (self.field.anchor, self.field.focus);
        }
        &mut self.field
    }
}
fn outside(view: &Projection, t: &TableObject, after: bool) -> (usize, usize) {
    let a = t.anchor;
    let next = if view.visible[a..].starts_with("\r\n") {
        a + 2
    } else if view.visible[a..].starts_with('\n') {
        a + 1
    } else {
        a
    };
    let prev = view.visible[..a]
        .char_indices()
        .rev()
        .find(|(i, _)| view.caret(*i).is_ok())
        .map(|(i, _)| i);
    let next = (next > a && view.caret(next).is_ok()).then_some(next);
    let n = if after { next.or(prev) } else { prev.or(next) }.unwrap_or(a);
    (n, n)
}
impl Surface {
    pub(crate) fn cell_guarded(&self) -> bool {
        self.pending_cell.is_some() || self.cell.as_ref().is_some_and(|c| c.field.is_composing())
    }
    pub(super) fn guarded(&self) -> bool {
        self.pending.is_some() || self.field.is_composing() || self.cell_guarded()
    }
    pub(super) fn pin_cell(&mut self, doc: u64) -> bool {
        let Some(c) = &mut self.cell else {
            return false;
        };
        if c.field.is_composing()
            && c.field.content_revision() == c.field_revision
            && self.pending_cell.is_none()
        {
            c.pin = Some(c.origin(
                doc,
                self.source_model,
                self.source_revision,
                self.input_epoch,
            ));
            true
        } else {
            false
        }
    }
    pub(super) fn cell_return_main(&self) -> Option<(usize, usize)> {
        self.cell.as_ref().map(|c| c.return_main)
    }
    pub(crate) fn focus_key(&self) -> String {
        self.cell
            .as_ref()
            .map(|c| input_key(c.lens.address))
            .unwrap_or_else(|| "input".into())
    }
    fn apply_cell_source(
        &mut self,
        source: &mut TextEdit,
        c: &mut CellSurface,
        ch: CellChange,
    ) -> bool {
        if !self.current(source)
            || self.field.text != self.view.visible
            || self.field.content_revision() != self.field_revision
            || self.field.is_composing()
            || self.field.has_extra_carets()
            || self.pending.is_some()
            || !self.view.equivalent_outer_coordinates(&ch.next)
            || source.text != ch.expected
            || source.text == ch.candidate
            || (source.anchor, source.focus) != ch.source_before
            || source.is_secure()
            || source.is_rich()
            || !source.is_plain()
            || source.is_single_line()
            || source.is_composing()
            || source.has_extra_carets()
            || source.has_display_transforms()
            || ch.candidate.len() > MAX_SOURCE_BYTES
            || source
                .input_budget()
                .is_some_and(|b| b.measure(&ch.candidate) > b.max())
        {
            return false;
        }
        if ch
            .next
            .cell_selection(&ch.candidate, &ch.lens, ch.local_after)
            .ok()
            != Some(ch.source_after)
        {
            return false;
        }
        let Some(table) = ch.next.table(ch.lens.address.table_start) else {
            return false;
        };
        let anchor = table.anchor;
        let Some(want) = ch.candidate.get(ch.lens.window.clone()).map(str::to_owned) else {
            return false;
        };
        source.undo_group(|s| {
            s.replace_text_recorded(ch.candidate);
            s.set_selection(ch.source_after.0, ch.source_after.1);
        });
        self.source_revision = source.content_revision();
        self.canonical_selection = ch.source_after;
        // This exact cell-only transaction proved the entire logical main
        // coordinate domain unchanged, not just its text. Leave that native
        // host model/epoch intact so Rune can finish the same queued pointer
        // press after committing a child IME. CellTarget/CellHitTarget and
        // row geometry tickets independently retire on the new source rev.
        debug_assert_eq!(self.field.text, ch.next.visible);
        self.field.set_selection(anchor, anchor);
        self.view = ch.next;
        self.finish_field();
        c.lens = ch.lens;
        if c.field.text != want {
            c.field.replace_text(&want);
        }
        c.field.set_selection(ch.local_after.0, ch.local_after.1);
        c.finish();
        self.rows.invalidate();
        true
    }
}
impl State {
    pub(crate) fn activate_live_cell_hit(&mut self, hit: CellHitTarget, tx: &mut Tx) {
        if self.active_doc().is_some_and(|d| hit.matches(d)) {
            self.activate_live_cell(hit.outer, hit.address, tx);
        }
    }

    /// Actual pointer hit of the still-mounted main text. A composing or
    /// recovering cell cannot authorize a main press. After a valid child
    /// commit, Rune may use its normal native placement/drag only on a
    /// certified current visible boundary, never a protected object anchor.
    pub(crate) fn live_main_press(
        &mut self,
        target: InputTarget,
        press: &rune::InputPress,
        tx: &mut Tx,
    ) -> bool {
        let Some(d) = self.active_doc().filter(|d| target.matches(d)) else {
            return true;
        };
        let Some(l) = d.live.as_ref() else {
            return true;
        };
        if l.cell.is_none() {
            return false;
        }
        if l.cell_guarded()
            || !l.current(d.editor())
            || l.field.content_revision() != l.field_revision
            || press.offset().is_none_or(|at| l.view.caret(at).is_err())
        {
            tx.focus(l.focus_key(), false);
            return true;
        }
        // Rune resolves this same native press's actual geometry; no manual
        // pointer-to-byte estimate or replay is performed here.
        false
    }

    pub(crate) fn activate_live_cell(
        &mut self,
        target: InputTarget,
        address: CellAddress,
        tx: &mut Tx,
    ) {
        let Some(d) = self
            .active_doc_mut()
            .filter(|d| target.matches(d) && d.editable())
        else {
            return;
        };
        let Some(mut l) = d.live.take() else {
            return;
        };
        if d.disk_changed
            || !l.current(d.editor())
            || l.guarded()
            || l.field_revision != l.field.content_revision()
        {
            let key = l.focus_key();
            d.live = Some(l);
            self.status =
                "Resolve the current input or external change before editing this table.".into();
            tx.focus(&key, false);
            return;
        }
        let Some(lens) = l.view.cell_lens(address) else {
            d.live = Some(l);
            return;
        };
        let n = lens.window.len();
        let keep = l
            .cell_return_main()
            .unwrap_or((l.field.anchor, l.field.focus));
        let Some(c) = CellSurface::new(&l.view, &d.editor().text, lens, (n, n), keep) else {
            d.live = Some(l);
            return;
        };
        let Ok(sel) = l.view.cell_selection(&d.editor().text, &c.lens, (n, n)) else {
            d.live = Some(l);
            return;
        };
        let anchor = l
            .view
            .table(address.table_start)
            .expect("certified cell")
            .anchor;
        d.editor_mut().set_selection(sel.0, sel.1);
        l.canonical_selection = sel;
        l.field.set_selection(anchor, anchor);
        l.before = (anchor, anchor);
        l.field.clear_history();
        l.cell = Some(c);
        l.rows.invalidate();
        d.live = Some(l);
        self.status.clear();
        tx.focus(&input_key(address), false);
    }
    pub(crate) fn leave_live_cell(
        &mut self,
        target: InputTarget,
        backward: Option<bool>,
        tx: &mut Tx,
    ) {
        let Some(d) = self.active_doc_mut().filter(|d| target.matches(d)) else {
            return;
        };
        let Some(mut l) = d.live.take() else {
            return;
        };
        if l.cell_guarded() {
            let key = l.focus_key();
            d.live = Some(l);
            tx.focus(&key, false);
            return;
        }
        let Some(c) = l.cell.take() else {
            d.live = Some(l);
            return;
        };
        let sel = if backward.is_none()
            && l.view
                .source_selection(c.return_main.0, c.return_main.1)
                .is_ok()
        {
            c.return_main
        } else {
            l.view
                .table(c.lens.address.table_start)
                .map(|t| outside(&l.view, t, !backward.unwrap_or(false)))
                .unwrap_or((0, 0))
        };
        l.field.set_selection(sel.0, sel.1);
        l.before = sel;
        l.rows.invalidate();
        if let Ok(s) = l.view.source_selection(sel.0, sel.1) {
            d.editor_mut().set_selection(s.0, s.1);
            l.canonical_selection = s;
        }
        d.live = Some(l);
        tx.focus("input", false);
    }
    pub(crate) fn live_main_focus(&mut self, target: InputTarget, focused: bool, tx: &mut Tx) {
        if !focused {
            return;
        }
        let Some(d) = self.active_doc_mut().filter(|d| target.matches(d)) else {
            return;
        };
        let Some(mut l) = d.live.take() else {
            return;
        };
        if l.cell_guarded() {
            let key = l.focus_key();
            d.live = Some(l);
            tx.focus(&key, false);
            return;
        }
        if l.cell.take().is_some() {
            l.rows.invalidate();
            // Focus/selection callbacks can arrive in either order. Rebind
            // only a proven current ordinary selection; never guess the
            // canonical point from an object anchor.
            let shown = (l.field.anchor, l.field.focus);
            if l.current(d.editor())
                && l.field.content_revision() == l.field_revision
                && let Ok(sel) = l.view.source_selection(shown.0, shown.1)
            {
                d.editor_mut().set_selection(sel.0, sel.1);
                l.canonical_selection = sel;
                l.before = shown;
            }
        }
        d.live = Some(l);
    }
    pub(crate) fn live_cell_input(&mut self, target: CellTarget) -> Option<&mut TextEdit> {
        let d = self.active_doc_mut().filter(|d| target.matches(d))?;
        let l = d.live.as_mut()?;
        if l.pending_cell.is_some() || l.pending.is_some() {
            return None;
        }
        Some(l.cell.as_mut()?.input())
    }
    pub(crate) fn live_cell_selection(&mut self, target: CellTarget) {
        let Some(d) = self.active_doc_mut().filter(|d| target.matches(d)) else {
            return;
        };
        let Some(l) = d.live.as_ref() else {
            return;
        };
        let Some(c) = l.cell.as_ref() else {
            return;
        };
        if !l.current(d.editor()) || l.guarded() || c.field_revision != c.field.content_revision() {
            return;
        }
        if let Ok(sel) =
            l.view
                .cell_selection(&d.editor().text, &c.lens, (c.field.anchor, c.field.focus))
        {
            d.editor_mut().set_selection(sel.0, sel.1);
            if let Some(l) = d.live.as_mut() {
                l.canonical_selection = sel;
            }
        }
    }
    fn cell_refuse(l: &mut Surface, c: &mut CellSurface, raw: &str, attempt: String) {
        if let Some(original) = raw.get(c.lens.window.clone()) {
            c.field.replace_text(original);
            c.field.set_selection(
                c.before.0.min(original.len()),
                c.before.1.min(original.len()),
            );
        }
        c.finish();
        l.pending_cell = Some(attempt);
        l.input_epoch = l.input_epoch.wrapping_add(1);
        l.rows.invalidate();
    }
    pub(crate) fn live_cell_changed(&mut self, target: CellTarget, tx: &mut Tx) {
        let can_recover = self.autosave && self.drafts.is_some();
        let Some(d) = self.active_doc_mut().filter(|d| target.matches(d)) else {
            return;
        };
        let Some(mut l) = d.live.take() else {
            return;
        };
        let Some(mut c) = l.cell.take() else {
            d.live = Some(l);
            return;
        };
        let pin = c.pin.take();
        let same_origin = d.disk_changed
            && tx.input_cause() == Some(rune::InputCause::ImeCommit)
            && pin == Some(c.origin(d.id, l.source_model, l.source_revision, l.input_epoch));
        let local_conflict = same_origin && can_recover;
        let mut applied = false;
        if l.current(d.editor())
            && !c.field.is_composing()
            && !c.field.has_extra_carets()
            && l.pending_cell.is_none()
            && (!d.disk_changed || local_conflict)
        {
            if let Ok(plan) = l.view.plan_cell(
                &d.editor().text,
                &c.lens,
                c.before,
                &c.field.text,
                (c.field.anchor, c.field.focus),
            ) {
                if let Some(ch) = plan {
                    applied = l.apply_cell_source(d.editor_mut(), &mut c, ch)
                } else {
                    c.finish();
                    l.cell = Some(c);
                    d.live = Some(l);
                    return;
                }
            }
        }
        if applied {
            l.cell = Some(c);
            d.live = Some(l);
            self.status.clear();
            self.finish_live_source_commit(target.outer.doc, local_conflict, tx);
        } else {
            let attempted = c.field.text.clone();
            Self::cell_refuse(&mut l, &mut c, &d.editor().text, attempted);
            l.cell = Some(c);
            d.live = Some(l);
            self.status=if same_origin&&!can_recover{"Local recovery unavailable. The cell edit was not applied; copy or discard the attempted text."}else{"The cell edit would change protected Markdown. Copy or discard the attempted cell text, or edit in Source."}.into();
        }
    }
    pub(crate) fn live_cell_paste(
        &mut self,
        target: CellTarget,
        content: &rune::ClipboardContent,
        _tx: &mut Tx,
    ) -> bool {
        let Some(d) = self.active_doc_mut().filter(|d| target.matches(d)) else {
            return true;
        };
        let Some(mut l) = d.live.take() else {
            return true;
        };
        let Some(mut c) = l.cell.take() else {
            d.live = Some(l);
            return true;
        };
        let (a, b) = c.field.range();
        let text = content.text();
        let guard = l.pending_cell.is_some()
            || l.pending.is_some()
            || c.field.is_composing()
            || d.disk_changed
            || text.is_empty() && (content.image().is_some() || !content.files().is_empty())
            || c.field
                .text
                .len()
                .saturating_sub(b - a)
                .saturating_add(text.len())
                > MAX_SOURCE_BYTES;
        if guard {
            l.cell = Some(c);
            d.live = Some(l);
            self.status="The paste is unavailable in this table cell; the file and clipboard are unchanged.".into();
            return true;
        }
        if text.contains(['\r', '\n', '|']) {
            let mut attempt = c.field.text.clone();
            attempt.replace_range(a..b, text);
            c.before = (c.field.anchor, c.field.focus);
            Self::cell_refuse(&mut l, &mut c, &d.editor().text, attempt);
            l.cell = Some(c);
            d.live = Some(l);
            self.status="A table cell cannot contain unproved pipes or line breaks. Copy the attempted cell text or discard it.".into();
            return true;
        }
        l.cell = Some(c);
        d.live = Some(l);
        false
    }
    pub(crate) fn live_cell_copy(
        &mut self,
        target: CellTarget,
        cut: bool,
        tx: &mut Tx,
    ) -> Option<rune::ClipboardContent> {
        if !cut {
            return None;
        }
        let d = self.active_doc_mut().filter(|d| target.matches(d))?;
        let mut l = d.live.take()?;
        let Some(mut c) = l.cell.take() else {
            d.live = Some(l);
            return None;
        };
        l.input_epoch = l.input_epoch.wrapping_add(1);
        let sel = (c.field.anchor, c.field.focus);
        let (a, b) = c.field.range();
        if !l.current(d.editor())
            || l.pending_cell.is_some()
            || c.field.is_composing()
            || d.disk_changed
            || a == b
        {
            l.cell = Some(c);
            d.live = Some(l);
            return None;
        }
        let copied = c.field.selected().to_owned();
        let mut want = c.field.text.clone();
        want.replace_range(a..b, "");
        let accepted = l
            .view
            .plan_cell(&d.editor().text, &c.lens, sel, &want, (a, a))
            .ok()
            .flatten()
            .is_some_and(|ch| l.apply_cell_source(d.editor_mut(), &mut c, ch));
        l.cell = Some(c);
        d.live = Some(l);
        if accepted {
            self.status.clear();
            self.note_source_change(target.outer.doc, tx);
            tx.copy(copied);
        } else {
            self.status =
                "Cannot cut protected table syntax. The document and clipboard are unchanged."
                    .into();
        }
        None
    }
    pub(crate) fn live_cell_key(&mut self, target: CellTarget, ev: &KeyEvent, tx: &mut Tx) -> bool {
        let Some(d) = self.active_doc().filter(|d| target.matches(d)) else {
            return true;
        };
        let l = d.live.as_ref().expect("bound cell");
        let c = l.cell.as_ref().expect("bound cell");
        if ev
            .edit_command()
            .is_some_and(|x| x == 'z' || (x == 'y' && !cfg!(target_os = "macos")))
        {
            return self.live_key(target.outer, ev, tx);
        }
        if c.field.is_composing() {
            // Keep clipboard, traversal and toolbar commands from escaping
            // into the parent field (or retiring this composing child ticket).
            // Normal IME events and Escape still belong to the native child;
            // the global Save path already explicitly guards a composing cell.
            if ev
                .edit_command()
                .is_some_and(|c| matches!(c, 'a' | 'c' | 'x' | 'v'))
                || matches!(ev.key, Key::Tab | Key::Function(6))
            {
                self.status =
                    "Finish composing before using clipboard or navigation commands.".into();
                return true;
            }
            return false;
        }
        if ev.mods.ctrl && ev.key == Key::Tab {
            self.cycle_tab(ev.mods.shift, tx);
            return true;
        }
        if ev.mods.ctrl || ev.mods.cmd || ev.mods.alt || ev.mods.logo {
            return false;
        }
        if ev.key == Key::Escape {
            self.leave_live_cell(target.outer, None, tx);
            return true;
        }
        if matches!(ev.key, Key::Tab | Key::Enter) {
            let Some(t) = l.view.table(c.lens.address.table_start) else {
                return true;
            };
            let next = if ev.key == Key::Tab {
                t.neighbor(c.lens.address, ev.mods.shift)
            } else {
                let row = match c.lens.address.row {
                    Row::Header => Row::Body(0),
                    Row::Body(i) => Row::Body(i + 1),
                };
                t.cell(row, c.lens.address.column).map(|_| CellAddress {
                    row,
                    ..c.lens.address
                })
            };
            if let Some(next) = next {
                self.activate_live_cell(target.outer, next, tx)
            } else {
                self.leave_live_cell(target.outer, Some(ev.mods.shift), tx)
            }
            return true;
        }
        false
    }
    pub(crate) fn copy_pending_cell(&mut self, target: InputTarget, tx: &mut Tx) {
        if let Some(text) = self
            .active_doc()
            .filter(|d| target.matches(d))
            .and_then(|d| d.live.as_ref())
            .and_then(|l| l.pending_cell.as_ref())
        {
            tx.copy(text.clone())
        }
    }
    pub(crate) fn discard_pending_cell(&mut self, target: InputTarget, tx: &mut Tx) {
        if let Some(l) = self
            .active_doc_mut()
            .filter(|d| target.matches(d))
            .and_then(|d| d.live.as_mut())
        {
            l.pending_cell = None;
            let key = l.focus_key();
            tx.focus(&key, false);
            self.status.clear();
        }
    }
}
#[cfg(all(test, feature = "table-structure-edit"))]
mod proof_tests;

#[cfg(all(test, feature = "table-structure-edit"))]
mod structure_proof_tests;
