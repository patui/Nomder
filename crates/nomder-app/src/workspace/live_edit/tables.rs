//! Native table-cell input lens. Markdown source remains the only write,
//! undo, history and recovery owner. The outer field contains a display-only
//! object anchor; only this exact active cell may address its hidden source.
use super::*;
use super::table_diag::{self as diag, Outcome, Operation, Stamp};
use nomder_core::{
    live_edit::{CellAddress, CellChange, CellLens, Refusal, TableObject},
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
pub(crate) fn cell_text_key(a: CellAddress) -> String {
    format!("{}-text", cell_key(a))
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
#[derive(Clone, Copy, PartialEq, Eq)]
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
/// Stamped native field selection. A toolbar command may outlive the
/// cell, source, or directed selection that made it available.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct CellFormatTarget {
    target: CellTarget,
    doc_selection: crate::workspace::Selection,
    field_revision: u64,
    local: (usize,usize),
    canonical: (usize,usize),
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
    diag_rate: diag::Rate,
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
        let mut field = TextEdit::new(lens.visible());
        field.set_selection(local.0, local.1);
        Some(Self {
            field_revision: field.content_revision(),
            field,
            lens,
            before: local,
            return_main,
            pin: None,
            diag_rate: Default::default(),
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
        let local = view.cell_local_selection(raw, &lens, sel).ok()?;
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
    fn stamp(&self,l:&Surface,source:&TextEdit)->Stamp {
        Stamp{address:self.lens.address,model:source.model_id(),revision:source.content_revision(),
            epoch:l.input_epoch,field_revision:self.field_revision,
            local:(self.field.anchor,self.field.focus),source:(source.anchor,source.focus),
            source_bytes:source.text.len(),visible_bytes:self.lens.visible().len()}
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
/// A native selected Delete is more specific than any resulting shorter
/// string. Verify the actual prior directed selection, every unchanged
/// visible prefix/suffix byte, and the precise collapsed resulting caret.
/// Paste, typing, IME and programmatic replacement never call the explicit
/// rich deletion planner. The broader pure-delete route uses exact_removed.
#[cfg(test)]
fn exact_selected_delete(
    original: &str,
    prior: (usize, usize),
    proposed: &str,
    after: (usize, usize),
) -> bool {
    let (a, b) = (prior.0.min(prior.1), prior.0.max(prior.1));
    if a == b || after != (a, a) {
        return false;
    }
    match (original.get(..a), original.get(b..)) {
        (Some(prefix), Some(suffix)) => {
            proposed.len() == prefix.len() + suffix.len()
                && proposed.get(..a) == Some(prefix)
                && proposed.get(a..) == Some(suffix)
        }
        _ => false,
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
    pub(super) fn pin_cell(&mut self, doc: u64, source_bytes:usize) -> bool {
        let Some(c) = &mut self.cell else {
            return false;
        };
        if c.field.is_composing()
            && c.field.content_revision() == c.field_revision
            && self.pending_cell.is_none()
        {
            let next=c.origin(doc,self.source_model,self.source_revision,self.input_epoch);
            if c.pin.as_ref()!=Some(&next){
                c.diag_rate.flush();
                let stamp=Stamp{address:c.lens.address,model:self.source_model,revision:self.source_revision,
                    epoch:self.input_epoch,field_revision:c.field_revision,local:c.before,
                    source:self.canonical_selection,source_bytes,visible_bytes:c.lens.visible().len()};
                diag::transaction(Operation::ImePin,Outcome::Accepted,stamp,stamp,std::time::Instant::now(),1,true);
            }
            c.pin=Some(next);
            true
        } else {
            false
        }
    }
    pub(super) fn log_canceled_pin_refresh(&self,new_rev:u64){
        if let Some(c)=&self.cell && c.pin.is_some()&&!c.field.is_composing(){
            diag::structural(c.lens.address,self.source_model,self.source_revision,new_rev,
                self.canonical_selection,"external_ime_cancel_refresh",Outcome::ImeCanceled,std::time::Instant::now());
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
    fn plan_cell_delete_intent(
        &self,d:&Document,c:&CellSurface,range:std::ops::Range<usize>,
    )->Result<Option<CellChange>,Refusal>{
        let source=d.editor();
        if !self.current(source)||!d.editable()||d.disk_changed||self.pending.is_some()
            ||self.pending_cell.is_some()||self.field.is_composing()||c.field.is_composing()
            ||c.field.has_extra_carets()||c.field_revision!=c.field.content_revision()
            ||c.field.text!=c.lens.visible()||c.lens.is_verbatim(){
            return Err(Refusal::Stale)
        }
        let prior=(c.field.anchor,c.field.focus);
        let (lo,hi)=(prior.0.min(prior.1),prior.0.max(prior.1));
        if range.start>range.end||(lo!=hi&&range!=(lo..hi))
          ||(lo==hi&&lo!=range.start&&lo!=range.end){return Err(Refusal::Boundary)}
        let before=self.view.cell_selection(&source.text,&c.lens,prior)?;
        if before!=(source.anchor,source.focus)||before!=self.canonical_selection
            ||self.view.cell_local_selection(&source.text,&c.lens,before)?!=prior{
            return Err(Refusal::Stale)
        }
        if range.is_empty(){return Ok(None)}
        let directed=if lo!=hi{prior}else if lo==range.end{(range.end,range.start)}
            else{(range.start,range.end)};
        let mut ch=self.view.plan_cell_delete(&source.text,&c.lens,directed)?;
        if let Some(change)=ch.as_mut(){change.source_before=before;}
        Ok(ch)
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
        let want = ch.lens.visible().to_owned();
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

    /// One actual pointer press on the inactive static text. Resolve the
    /// native shaped layout before swapping to the child editor. A stale
    /// callback cannot authorize a different physical cell or guessed caret.
    pub(crate) fn activate_live_cell_press(&mut self, hit: CellHitTarget, tx: &mut Tx) {
        let started = std::time::Instant::now();
        let xy = tx.press_point().map(|p| (p.window_x, p.window_y));
        let Some(d) = self.active_doc().filter(|d| hit.matches(d)) else {
            diag::pointer(hit.address,hit.source_model,hit.source_rev,None,xy,Outcome::Stale,started);
            return;
        };
        let Some(point) = xy else {
            self.activate_live_cell_hit(hit, tx);
            return;
        };
        let Some(lens) = d.live.as_ref().and_then(|l| l.view.cell_lens(hit.address)) else {
            diag::pointer(hit.address,hit.source_model,hit.source_rev,None,xy,Outcome::Stale,started);
            return;
        };
        if lens.visible().is_empty() {
            let outcome = self.activate_live_cell_at(hit.outer, hit.address, Some(0), tx);
            diag::pointer(hit.address,hit.source_model,hit.source_rev,Some(0),xy,outcome,started);
            return;
        }
        let selection = self.selection();
        tx.text_offset_at(cell_text_key(hit.address), point.0, point.1, move |s: &mut State, offset, tx| {
            let outcome = if s.selection() != selection || !s.active_doc().is_some_and(|d| hit.matches(d)) {
                Outcome::Stale
            } else if let Some(at) = offset {
                s.activate_live_cell_at(hit.outer, hit.address, Some(at), tx)
            } else {
                if let Some(l) = s.active_doc().and_then(|d| d.live.as_ref()) {
                    tx.focus(l.focus_key(), false);
                }
                s.status = "The table cell's text geometry is no longer available.".into();
                Outcome::MissingGeometry
            };
            diag::pointer(hit.address,hit.source_model,hit.source_rev,offset,xy,outcome,started);
        });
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
        &mut self, target: InputTarget, address: CellAddress, tx: &mut Tx,
    ) {
        let _ = self.activate_live_cell_at(target,address,None,tx);
    }
    fn activate_live_cell_at(
        &mut self, target: InputTarget, address: CellAddress, at: Option<usize>, tx: &mut Tx,
    ) -> Outcome {
        let Some(d) = self.active_doc_mut().filter(|d| target.matches(d) && d.editable()) else {
            return Outcome::Stale;
        };
        let Some(mut l) = d.live.take() else { return Outcome::Stale; };
        if d.disk_changed || !l.current(d.editor()) || l.guarded()
            || l.field_revision != l.field.content_revision()
        {
            let why = if d.disk_changed { Outcome::ExternalConflict }
            else if l.pending.is_some() || l.pending_cell.is_some() { Outcome::Pending }
            else if l.field.is_composing() || l.cell.as_ref().is_some_and(|c|c.field.is_composing()) { Outcome::ImeActive }
            else { Outcome::Guarded };
            let key = l.focus_key();
            d.live = Some(l);
            self.status = "Resolve the current input or external change before editing this table.".into();
            tx.focus(&key, false);
            return why;
        }
        let Some(lens) = l.view.cell_lens(address) else {
            d.live = Some(l); return Outcome::Stale;
        };
        let n = at.unwrap_or(lens.visible().len());
        let keep = l.cell_return_main().unwrap_or((l.field.anchor,l.field.focus));
        let Some(c) = CellSurface::new(&l.view,&d.editor().text,lens,(n,n),keep) else {
            let key = l.focus_key(); d.live = Some(l); tx.focus(&key,false);
            self.status = "That cell position cannot be mapped safely to Markdown.".into();
            return Outcome::InvalidOffset;
        };
        let Ok(sel)=l.view.cell_selection(&d.editor().text,&c.lens,(n,n)) else {
            let key = l.focus_key();d.live=Some(l);tx.focus(&key,false);
            return Outcome::InvalidOffset;
        };
        let anchor=l.view.table(address.table_start).expect("certified cell").anchor;
        d.editor_mut().set_selection(sel.0,sel.1);
        l.canonical_selection=sel;
        l.field.set_selection(anchor,anchor);
        l.before=(anchor,anchor);
        l.field.clear_history();
        l.cell=Some(c);l.rows.invalidate();d.live=Some(l);
        self.status.clear();tx.focus(&input_key(address),false);
        Outcome::Accepted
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
    fn cell_refuse(l: &mut Surface, c: &mut CellSurface, attempt: String) {
        // Restore the accepted display certificate. It is never safe to
        // read the previous raw range against a newer external source.
        let original=c.lens.visible();
        c.field.replace_text(original);
        c.field.set_selection(c.before.0.min(original.len()),c.before.1.min(original.len()));
        c.finish();
        l.pending_cell=Some(attempt);
        l.input_epoch=l.input_epoch.wrapping_add(1);
        l.rows.invalidate();
    }
    pub(crate) fn live_cell_changed(&mut self, target: CellTarget, tx: &mut Tx) {
        let can_recover=self.autosave&&self.drafts.is_some();
        let Some(d)=self.active_doc_mut().filter(|d|target.matches(d))else{return;};
        let Some(mut l)=d.live.take()else{return;};
        let Some(mut c)=l.cell.take()else{d.live=Some(l);return;};
        let started=std::time::Instant::now();
        let mut before=c.stamp(&l,d.editor());before.local=c.before;
        let pure_delete=if tx.input_cause()==Some(rune::InputCause::Delete)
            && !c.field.is_composing() && c.pin.is_none(){
            super::delete_intent::exact_removed(c.lens.visible(),c.before,&c.field.text,(c.field.anchor,c.field.focus))
        }else{None};
        let operation=match tx.input_cause(){
            Some(rune::InputCause::Delete) => Operation::Delete,
            Some(rune::InputCause::ImeCommit)=>Operation::ImeCommit,
            Some(rune::InputCause::Paste)=>Operation::Paste,
            _=>Operation::Input,
        };
        let pin=c.pin.take();
        let same_origin=d.disk_changed&&tx.input_cause()==Some(rune::InputCause::ImeCommit)
            &&pin==Some(c.origin(d.id,l.source_model,l.source_revision,l.input_epoch));
        let local_conflict=same_origin&&can_recover;
        let mut applied=false;
        let mut outcome=if same_origin&&!can_recover{Outcome::RecoveryUnavailable}
            else if d.disk_changed&&!local_conflict{Outcome::ExternalConflict}else{Outcome::Guarded};
        if l.current(d.editor())&&!c.lens.is_verbatim()&&!c.field.is_composing()
            &&!c.field.has_extra_carets()&&l.pending_cell.is_none()&&(!d.disk_changed||local_conflict){
            let local_after = (c.field.anchor, c.field.focus);
            let plan = if let Some(range)=pure_delete.clone(){
                let selection=c.before;
                c.field.replace_text(c.lens.visible());
                c.field.set_selection(selection.0,selection.1);
                c.finish();
                l.plan_cell_delete_intent(d,&c,range)
            }else if operation==Operation::Delete{
                // No permission to infer Rich plain deletion from unknown
                // native mutation. Preserve the actual attempted payload.
                Err(Refusal::Structural)
            }else{
                l.view.plan_cell(&d.editor().text,&c.lens,c.before,&c.field.text,local_after)
            };
            let mut plan = plan;
            let mut literal_outer = None;
            let literal_before = super::newline_diag::Snapshot::read(d);
            if matches!(plan, Err(Refusal::Structural))
                && pure_delete.is_none()
                && operation != Operation::Delete
            {
                // Framework 1 (#119): certify the literal cell edit, escaping a
                // typed pipe, as one canonical source transaction.
                match l.view.literal_cell_input(&d.editor().text, &c.lens, c.before, &c.field.text, local_after) {
                    Ok(nomder_core::live_edit::CellLiteral::Cell(ch)) => plan = Ok(Some(ch)),
                    Ok(nomder_core::live_edit::CellLiteral::Outer(ch)) => literal_outer = Some(ch),
                    Err(_) => {}
                }
            }
            if let Some(ch) = literal_outer {
                let committed = l.apply_literal_cell_outer(d.editor_mut(), ch);
                if committed {
                    super::newline_diag::literal_input(literal_before, super::newline_diag::Snapshot::read(d), "table_cell_raw", tx.input_cause(), super::newline_diag::Outcome::Accepted, started);
                    l.cell = None;
                    d.live = Some(l);
                    self.status.clear();
                    self.finish_live_source_commit(target.outer.doc, local_conflict, tx);
                    tx.focus("input", false);
                    return;
                }
            }
            match plan {
                Ok(Some(ch))=>{applied=l.apply_cell_source(d.editor_mut(),&mut c,ch);outcome=if applied{Outcome::Accepted}else{Outcome::Stale};}
                Ok(None)=>{
                    c.finish();
                    if operation!=Operation::Input{
                        c.diag_rate.flush();let after=c.stamp(&l,d.editor());
                        diag::transaction(operation,Outcome::Noop,before,after,started,1,d.disk_changed);
                    }
                    l.cell=Some(c);d.live=Some(l);return;
                }
                Err(reason)=>outcome=reason.into(),
            }
        }
        if applied {
            let after=c.stamp(&l,d.editor());
            if operation==Operation::Input{c.diag_rate.input(before,after,started,d.disk_changed);}
            else{c.diag_rate.flush();diag::transaction(operation,outcome,before,after,started,1,d.disk_changed);}
            l.cell=Some(c);d.live=Some(l);self.status.clear();
            self.finish_live_source_commit(target.outer.doc,local_conflict,tx);
            if operation == Operation::Delete {
                // A complete selected deletion may remove all wrapped text;
                // expose the new row and neighboring hit geometry together.
                tx.instant();
            }
        }else{
            if pure_delete.is_some(){
                // A true removal generates no new text that needs recovery.
                // Restore the original certified cell and directed selection,
                // retaining other guards (including real external conflicts).
                let selection=c.before;
                c.field.replace_text(c.lens.visible());
                c.field.set_selection(selection.0,selection.1);
                c.finish();
                l.input_epoch=l.input_epoch.wrapping_add(1);
                l.rows.invalidate();
            }else{
                let attempted=c.field.text.clone();
                Self::cell_refuse(&mut l,&mut c,attempted);
            }
            let after=c.stamp(&l,d.editor());c.diag_rate.flush();
            diag::transaction(operation,outcome,before,after,started,1,d.disk_changed);
            let key=input_key(c.lens.address);
            l.cell=Some(c);d.live=Some(l);
            self.status=if pure_delete.is_some(){"Cannot safely delete this table cell range. Your Markdown is unchanged. Use Source for this structure."}
              else if same_origin&&!can_recover{"Local recovery unavailable. The cell edit was not applied; copy or discard the attempted text."}
              else{"The cell edit would change protected Markdown. Copy or discard the attempted cell text, or edit in Source."}.into();
            if pure_delete.is_some(){tx.focus(&key,false);}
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
        let started=std::time::Instant::now();
        let before=c.stamp(&l,d.editor());
        let (a, b) = c.field.range();
        let text = content.text();
        let guard = c.lens.is_verbatim() || l.pending_cell.is_some()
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
            c.diag_rate.flush();
            diag::transaction(Operation::Paste,if d.disk_changed{Outcome::ExternalConflict}else if c.lens.is_verbatim(){Outcome::Unsupported}else{Outcome::Guarded},before,before,started,1,d.disk_changed);
            l.cell = Some(c);
            d.live = Some(l);
            self.status="The paste is unavailable in this table cell; the file and clipboard are unchanged.".into();
            return true;
        }
        // A pasted pipe is certified (escaped) by the cell change handler.
        if text.contains(['\r', '\n']) {
            let mut attempt = c.field.text.clone();
            attempt.replace_range(a..b, text);
            c.before = (c.field.anchor, c.field.focus);
            Self::cell_refuse(&mut l, &mut c, attempt);
            let after=c.stamp(&l,d.editor());c.diag_rate.flush();
            diag::transaction(Operation::Paste,Outcome::Structural,before,after,started,1,d.disk_changed);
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
        let started=std::time::Instant::now();
        c.diag_rate.flush();let before=c.stamp(&l,d.editor());
        l.input_epoch = l.input_epoch.wrapping_add(1);
        let sel = (c.field.anchor, c.field.focus);
        let (a, b) = c.field.range();
        if c.lens.is_verbatim() || !l.current(d.editor())
            || l.pending_cell.is_some() || l.pending.is_some()
            || c.field.is_composing() || c.field.has_extra_carets()
            || c.field_revision != c.field.content_revision()
            || c.field.text != c.lens.visible()
            || l.canonical_selection != (d.editor().anchor, d.editor().focus)
            || d.disk_changed
            || a == b
        {
            diag::transaction(Operation::Cut,if d.disk_changed{Outcome::ExternalConflict}else if c.lens.is_verbatim(){Outcome::Unsupported}else{Outcome::Guarded},before,before,started,1,d.disk_changed);
            l.cell = Some(c);
            d.live = Some(l);
            return None;
        }
        let copied = c.field.selected().to_owned();
        // Explicit Cut has the same source proof as selected Delete. The
        // clipboard changes only after the one canonical source transaction.
        let (accepted,outcome)=match l.view.plan_cell_delete(&d.editor().text, &c.lens, sel) {
            Ok(Some(ch))=>{let ok=l.apply_cell_source(d.editor_mut(),&mut c,ch);(ok,if ok{Outcome::Accepted}else{Outcome::Stale})},
            Ok(None)=>(false,Outcome::Noop),Err(reason)=>(false,reason.into()),
        };
        let after=c.stamp(&l,d.editor());diag::transaction(Operation::Cut,outcome,before,after,started,1,d.disk_changed);
        l.cell = Some(c);
        d.live = Some(l);
        if accepted {
            self.status.clear();
            self.note_source_change(target.outer.doc, tx);
            tx.instant();
            tx.copy(copied);
        } else {
            self.status =
                "Cannot cut protected table syntax. The document and clipboard are unchanged."
                    .into();
        }
        None
    }
    pub(crate) fn live_cell_format_target(&self,action:nomder_core::formatting::Action)->Option<CellFormatTarget>{
        use nomder_core::formatting::Action;
        if !matches!(action,Action::Bold|Action::Italic|Action::Strike|Action::Code)||!self.live_cell_format_context(){return None;}
        #[cfg(feature="table-structure-edit")]
        if self.table_edit.live.open(){return None;}
        let d=self.active_doc().filter(|d|d.mode==Mode::Live&&d.editable()&&!d.disk_changed)?;
        let l=d.live.as_ref()?;
        let c=l.cell.as_ref()?;
        let source=d.editor();
        let local=(c.field.anchor,c.field.focus);
        let canonical=(source.anchor,source.focus);
        if !l.current(source)||l.guarded()||c.lens.is_verbatim()
            ||c.field_revision!=c.field.content_revision()||c.field.has_extra_carets()
            ||c.field.text!=c.lens.visible()||l.canonical_selection!=canonical
            ||l.view.cell_selection(&source.text,&c.lens,local).ok()!=Some(canonical)
            ||source.is_composing()||source.is_secure()||source.is_rich()||!source.is_plain()
            ||source.has_extra_carets()||source.has_display_transforms()
        {return None;}
        Some(CellFormatTarget{target:CellTarget::bind(d)?,doc_selection:self.selection(),field_revision:c.field_revision,local,canonical})
    }
    pub(crate) fn format_live_cell(&mut self,target:CellFormatTarget,action:nomder_core::formatting::Action,tx:&mut Tx){
        let started=std::time::Instant::now();
        if self.live_cell_format_target(action)!=Some(target){
            diag::structural(target.target.address,target.target.source_model,target.target.source_rev,target.target.source_rev,target.canonical,"inline_format",Outcome::Stale,started);
            self.status="The table cell or selection changed. Try formatting again.".into();
            return;
        }
        let Some(d)=self.active_doc_mut().filter(|d|target.target.matches(d))else{return;};
        let Some(mut l)=d.live.take()else{return;};
        let Some(mut c)=l.cell.take()else{d.live=Some(l);return;};
        c.diag_rate.flush();let before=c.stamp(&l,d.editor());
        let sel=target.local;
        let chosen=if sel.0==sel.1 {
            super::super::formatting::word_inside(c.lens.visible(),sel.0).map_or(sel,|w|(w[0],w[1]))
        }else{sel};
        let (applied,outcome)=match l.view.plan_cell_format(&d.editor().text,&c.lens,sel,chosen,action){
            Ok(Some(ch))=>{let ok=l.apply_cell_source(d.editor_mut(),&mut c,ch);(ok,if ok{Outcome::Accepted}else{Outcome::Stale})},
            Ok(None)=>(false,Outcome::Noop),Err(reason)=>(false,reason.into()),
        };
        let after=c.stamp(&l,d.editor());
        diag::transaction(Operation::Format,outcome,before,after,started,1,d.disk_changed);
        let key=input_key(c.lens.address);
        l.cell=Some(c);d.live=Some(l);
        if applied{
            self.status.clear();
            self.finish_live_source_commit(target.target.outer.doc,false,tx);
            // Inline metrics can reflow the active row and following objects.
            tx.instant();
        }else{
            self.status="This selection cannot be formatted safely in a table cell.".into();
        }
        tx.focus(&key,false);
    }
    fn live_cell_delete_key(&mut self,target:CellTarget,ev:&KeyEvent,tx:&mut Tx)->bool{
        let started=std::time::Instant::now();
        let Some(d)=self.active_doc_mut().filter(|d|target.matches(d))else{return true};
        let Some(mut l)=d.live.take()else{return true};
        let Some(mut c)=l.cell.take()else{d.live=Some(l);return true};
        let before=c.stamp(&l,d.editor());
        let outcome=if d.disk_changed{Outcome::ExternalConflict}
            else if l.pending_cell.is_some()||l.pending.is_some(){Outcome::Pending}
            else{match super::delete_intent::native_request(&c.field,ev,tx.key_platform()){
                Err(e)=>e.into(),
                Ok(request)=>match l.plan_cell_delete_intent(d,&c,request.range){
                    Ok(Some(ch))=>if l.apply_cell_source(d.editor_mut(),&mut c,ch){Outcome::Accepted}else{Outcome::Stale},
                    Ok(None)=>Outcome::Noop,
                    Err(e)=>e.into(),
                }
            }};
        let after=c.stamp(&l,d.editor());
        if tx.key_repeat()&&outcome==Outcome::Accepted{
            c.diag_rate.delete_repeat(before,after,started,d.disk_changed);
        }else{
            c.diag_rate.flush();
            diag::delete_intent(outcome,before,after,started,d.disk_changed,tx.key_repeat());
        }
        let key=input_key(c.lens.address);
        l.cell=Some(c);d.live=Some(l);
        match outcome{
            Outcome::Accepted=>{self.status.clear();tx.instant();self.finish_live_source_commit(target.outer.doc,false,tx);tx.focus(&key,false);}
            Outcome::Noop=>{self.status.clear();}
            _=>self.status=if outcome==Outcome::Pending{"Review the unapplied cell edit above before deleting."}
                else if outcome==Outcome::ExternalConflict{"Resolve the external change before deleting cell text. Your Markdown is unchanged."}
                else{"Cannot safely delete this table cell range. Your Markdown is unchanged. Use Source for this structure."}.into()
        }
        true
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
                .is_some_and(|c| matches!(c, 'a' | 'c' | 'x' | 'v') || super::super::formatting::editor_commands::shortcut(c).is_some())
                || matches!(ev.key, Key::Tab | Key::Function(6))
            {
                if ev.edit_command().and_then(super::super::formatting::editor_commands::shortcut).is_some(){
                    diag::structural(target.address,target.source_model,target.source_rev,target.source_rev,l.canonical_selection,"inline_format",Outcome::ImeActive,std::time::Instant::now());
                }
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
        if ev.key==Key::Function(6)&&!ev.mods.shift&&!ev.mods.alt&&!ev.mods.ctrl&&!ev.mods.cmd&&!ev.mods.logo{
            tx.focus("format-visibility",true);
            return true;
        }
        if let Some(spec)=ev.edit_command().and_then(super::super::formatting::editor_commands::shortcut){
            if let Some(action)=spec.cell_inline_action(){
                if let Some(stamp)=self.live_cell_format_target(action){
                    self.run_cell_editor_command(stamp,spec,"shortcut",tx);
                }else{
                    diag::structural(target.address,target.source_model,target.source_rev,target.source_rev,l.canonical_selection,"inline_format",if c.lens.is_verbatim(){Outcome::Unsupported}else{Outcome::Guarded},std::time::Instant::now());
                    self.status="This cell cannot be formatted while input is protected.".into();
                }
                return true;
            }
        }
        if super::delete_intent::key_command(ev,tx.key_platform()).is_some(){
            return self.live_cell_delete_key(target,ev,tx);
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
    pub(crate) fn log_table_save_guard(&self){
        if let Some(d)=self.active_doc()&&let Some(l)=d.live.as_ref()&&let Some(c)=l.cell.as_ref(){
            let stamp=c.stamp(l,d.editor());diag::structural(stamp.address,stamp.model,stamp.revision,stamp.revision,stamp.source,"save_guard",if l.pending_cell.is_some(){Outcome::Pending}else{Outcome::ImeActive},std::time::Instant::now());
        }
    }
    pub(crate) fn copy_pending_cell(&mut self, target: InputTarget, tx: &mut Tx) {
        if let Some(text) = self
            .active_doc()
            .filter(|d| target.matches(d))
            .and_then(|d| d.live.as_ref())
            .and_then(|l| l.pending_cell.as_ref())
        {
            if let Some(d)=self.active_doc()&&let Some(l)=d.live.as_ref()&&let Some(c)=l.cell.as_ref(){
                diag::structural(c.lens.address,l.source_model,l.source_revision,l.source_revision,l.canonical_selection,"copy_pending_requested",Outcome::Accepted,std::time::Instant::now());
            }
            tx.copy(text.clone())
        }
    }
    pub(crate) fn discard_pending_cell(&mut self, target: InputTarget, tx: &mut Tx) {
        if let Some(l) = self
            .active_doc_mut()
            .filter(|d| target.matches(d))
            .and_then(|d| d.live.as_mut())
        {
            if let Some(c)=l.cell.as_ref(){diag::structural(c.lens.address,l.source_model,l.source_revision,l.source_revision,l.canonical_selection,"discard_pending",Outcome::Accepted,std::time::Instant::now());}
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

#[cfg(all(test,feature="table-structure-edit"))]
mod rich_proof_tests;

#[cfg(all(test, feature = "table-structure-edit"))]
mod delete_proof_tests;
