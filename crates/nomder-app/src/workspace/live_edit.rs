//! One bounded, discardable native input surface. It never saves or publishes a draft.
//! Every accepted edit is a single exact-range transaction in the existing source editor.
use super::{Document, Mode, State};
use nomder_core::live_edit::{Change, MAX_SOURCE_BYTES, Projection};
use rune::{KeyEvent, TextEdit, Tx};

/// Identity of the *mounted* native input. A stale callback for an earlier
/// surface on the same document must not gate or write its replacement.
#[derive(Clone, Copy)]
pub(crate) struct InputTarget {
    pub(crate) doc: u64,
    field: u64,
    epoch: u64,
}
impl InputTarget {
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

pub(crate) struct Surface {
    pub(crate) field: TextEdit,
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
        let view = Projection::parse(&source.text).ok()?;
        let mut field = TextEdit::new(&view.visible);
        let before = (
            view.to_display(source.anchor),
            view.to_display(source.focus),
        );
        field.set_selection(before.0, before.1);
        Some(Self {
            field_revision: field.content_revision(),
            field,
            view,
            pending: None,
            input_epoch: 0,
            source_model: source.model_id(),
            source_revision: source.content_revision(),
            before,
            canonical_selection: (source.anchor, source.focus),
        })
    }
    pub(crate) fn current(&self, source: &TextEdit) -> bool {
        (self.source_model, self.source_revision) == (source.model_id(), source.content_revision())
    }
    fn plan_input(
        &self,
        d: &Document,
        before: (usize, usize),
        proposed: &str,
        focus: usize,
    ) -> Option<Change> {
        let source = d.editor();
        if !self.current(source)
            || source.is_secure()
            || source.is_rich()
            || source.is_single_line()
            || source.has_display_transforms()
            || source.is_composing()
            || source.has_extra_carets()
            || d.disk_changed
            || self.field.has_extra_carets()
            || self.pending.is_some()
        {
            return None;
        }
        self.view.plan(&source.text, before, proposed, focus).ok()
    }
    /// Apply a verified display proposal only through the single source undo owner.
    /// Cut calls this *before* touching either its displayed selection or clipboard.
    fn apply_source(
        &mut self,
        source: &mut TextEdit,
        change: Change,
        visible_focus: usize,
    ) -> bool {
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
        let new_caret = change
            .next
            .caret(visible_focus)
            .unwrap_or(range.start + replacement.len());
        let prior = (source.anchor, source.focus);
        let applied = source.undo_group(|s| {
            s.set_selection(range.start, range.end);
            if s.range() != (range.start, range.end) {
                s.set_selection(prior.0, prior.1);
                return false;
            }
            s.insert(&replacement);
            s.set_selection(new_caret, new_caret);
            true
        });
        if applied {
            self.canonical_selection = (source.anchor, source.focus);
            self.source_revision = source.content_revision();
            self.view = change.next;
        }
        applied
    }
    fn finish_field(&mut self) {
        self.before = (self.field.anchor, self.field.focus);
        self.field_revision = self.field.content_revision();
        self.field.clear_history();
    }
    fn input(&mut self) -> Option<&mut TextEdit> {
        if self.pending.is_some() {
            return None;
        }
        if self.field.content_revision() == self.field_revision {
            self.before = (self.field.anchor, self.field.focus);
        }
        Some(&mut self.field)
    }
}

impl Document {
    pub(crate) fn supports_live(&self) -> bool {
        self.large.is_none() && self.resident() && self.editor().text.len() <= MAX_SOURCE_BYTES
    }
    #[cfg(test)]
    pub(crate) fn pending_live(&self) -> bool {
        self.live.as_ref().is_some_and(|x| x.pending.is_some())
    }
    /// Input owned by the native composition or explicitly awaiting recovery must
    /// survive bulk-close, reload, watcher, restore, and workspace Trash paths.
    pub(crate) fn live_guarded(&self) -> bool {
        self.live
            .as_ref()
            .is_some_and(|l| l.pending.is_some() || l.field.is_composing())
    }

    pub(crate) fn mapped_live_selection(&self) -> bool {
        if self.mode != Mode::Live {
            return true;
        }
        let Some(l) = &self.live else { return false };
        l.current(self.editor())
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
            let l = self.live.as_mut().expect("current view");
            if l.canonical_selection != canonical
                && l.pending.is_none()
                && !l.field.is_composing()
                && l.field.content_revision() == l.field_revision
            {
                let visible = (
                    l.view.to_display(canonical.0),
                    l.view.to_display(canonical.1),
                );
                l.field.set_selection(visible.0, visible.1);
                l.before = visible;
                l.canonical_selection = canonical;
                return true;
            }
            return false;
        }
        let mut next = Surface::new(source);
        // No stale IME composition may be synthesized into a newly loaded
        // document. Preserve the visible attempt for explicit recovery instead.
        if let Some(old) = self.live.as_mut() {
            if old.pending.is_none() && old.field.is_composing() {
                old.pending = Some(old.field.display().0);
            }
            if old.pending.is_some() && next.is_none() {
                // Keep the recovery controls mounted even if the replacement is above
                // W1's size budget. Explicit discard will then reveal Source.
                return false;
            }
            if let Some(new) = next.as_mut() {
                new.pending = old.pending.take();
            }
        }
        if next.is_none() {
            self.mode = Mode::Editor;
        }
        self.live = next;
        true
    }
}

impl State {
    pub(crate) fn live_input(&mut self, target: InputTarget) -> Option<&mut TextEdit> {
        let d = self.active_doc_mut().filter(|d| target.matches(d))?;
        if !d.live.as_ref().is_some_and(|s| s.current(d.editor())) {
            return None;
        }
        d.live.as_mut()?.input()
    }
    pub(crate) fn live_selection(&mut self, target: InputTarget) {
        let Some(d) = self.active_doc_mut().filter(|d| target.matches(d)) else {
            return;
        };
        let Some(l) = d.live.as_ref() else { return };
        if !l.current(d.editor())
            || l.field_revision != l.field.content_revision()
            || l.field.is_composing()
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
        if !cut {
            return None;
        }
        let d = self.active_doc_mut().filter(|d| target.matches(d))?;
        let mut l = d.live.take()?;
        // The normal copy path must not run after any cut decision.
        l.input_epoch += 1;
        if !l.current(d.editor()) || l.pending.is_some() || !l.field.has_any_selection() {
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
        let accepted = l
            .plan_input(d, sel, &proposed, a)
            .is_some_and(|change| l.apply_source(d.editor_mut(), change, a));
        if accepted {
            l.field.insert("");
            l.finish_field();
            d.live = Some(l);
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
    ) -> bool {
        let Some(d) = self.active_doc().filter(|d| target.matches(d)) else {
            return true;
        };
        let l = d.live.as_ref().expect("bound input");
        if !l.current(d.editor()) || l.pending.is_some() {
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
        false
    }
    pub(crate) fn live_changed(&mut self, target: InputTarget, tx: &mut Tx) {
        let Some(d) = self.active_doc_mut().filter(|d| target.matches(d)) else {
            return;
        };
        let Some(mut l) = d.live.take() else { return };
        if l.field.text == l.view.visible {
            l.field_revision = l.field.content_revision();
            l.field.clear_history();
            d.live = Some(l);
            return;
        }
        let change = l.plan_input(d, l.before, &l.field.text, l.field.focus);
        if change.is_some_and(|change| l.apply_source(d.editor_mut(), change, l.field.focus)) {
            l.finish_field();
            d.live = Some(l);
            self.note_source_change(target.doc, tx);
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
        self.status = "Live Edit kept the original Markdown. Review the unapplied edit.".into();
    }
    pub(crate) fn live_key(&mut self, target: InputTarget, ev: &KeyEvent, tx: &mut Tx) -> bool {
        let redo = match ev.edit_command() {
            Some('z') => ev.mods.shift,
            Some('y') if !cfg!(target_os = "macos") => true,
            _ => return false,
        };
        let Some(d) = self.active_doc_mut().filter(|d| target.matches(d)) else {
            return false;
        };
        if let Some(l) = d.live.as_mut()
            && l.field.is_composing()
        {
            // Match Rune Undo during composition: cancel preedit, do not undo source text.
            l.field.cancel_composition();
            return true;
        }
        if !d
            .live
            .as_ref()
            .is_some_and(|l| l.current(d.editor()) && l.pending.is_none())
        {
            return true;
        }
        let rev = d.editor().content_revision();
        if redo {
            d.editor_mut().redo()
        } else {
            d.editor_mut().undo()
        }
        if rev != d.editor().content_revision() {
            d.sync_live();
            self.note_source_change(target.doc, tx);
            tx.focus("input", false);
        }
        true
    }
}
