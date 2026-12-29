//! App-level transactional multi-caret coordinator for Source / Split editing (#225).
//!
//! Pinned Rune (`60cc4d61`) capability notes:
//! - `rune::TextEdit` natively owns primary + secondary carets (`Caret`, `SavedCaret`,
//!   `set_carets`, `clear_extra_carets`, `undo_group`, `replace_text_recorded`), and
//!   `rune_kit::CodeEditor` renders all secondary carets/selections natively and supports
//!   additive pointer clicks (`MultiCaretClick::Primary`) without mounting any second buffer.
//! - Pinned Rune's `CodeEditor` does not bind `Mod+D` / `Ctrl+Alt+Up` / `Ctrl+Alt+Down`,
//!   and `TextEdit::ime()` does not automatically guard or collapse secondary carets on
//!   composition, tab switches, mode switches, modals, or external disk conflicts.
//! - All Nomder multi-caret transactions therefore validate atomically through
//!   `nomder_core::multi_caret` and commit in a single `TextEdit::undo_group` over the
//!   one canonical source buffer.
//! - When secondary carets are active, Source / Split source-side typing, Backspace,
//!   Delete, Tab / Shift+Tab indent, Enter, and text paste are intercepted and routed
//!   through that planner (single undo group). Single-caret editing and IME composition
//!   stay on the pinned Rune native path; Live Edit and Preview are untouched.

use std::time::Instant;

use nomder_core::multi_caret::{
    self, BatchRejectReason, BatchResult, EditGuards, Selection, SelectionSet, TextEdit as CoreEdit,
};
use rune::{Caret, Key, KeyEvent, TextEdit, Tx};

use super::{Mode, State};
use crate::app_log::{Level, Value, app_log};
use crate::keymap::{self, Bind, Phase};
use crate::state_slots::{Slot, StateSlots};

/// Bounded, content-free multi-caret telemetry stored in `StateSlots` (zero new `State` fields).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct MultiCaretSlot {
    pub(crate) last_caret_count: usize,
    pub(crate) last_revision: u64,
    pub(crate) batches_applied: u64,
    pub(crate) batches_rejected: u64,
    pub(crate) collapses: u64,
    pub(crate) last_outcome: &'static str,
    pub(crate) last_reason: &'static str,
}

static MULTI_CARET: Slot<MultiCaretSlot> = Slot::new();

/// Matches pinned Rune `CodeEditor` default `IndentStyle::Spaces(4)`.
const SOURCE_INDENT_UNIT: &str = "    ";
const SOURCE_INDENT_WIDTH: usize = 4;

pub(crate) fn register_slots(slots: &mut StateSlots) {
    slots.register(&MULTI_CARET, MultiCaretSlot::default());
}

fn latency_bucket(elapsed_us: u128) -> &'static str {
    if elapsed_us < 1_000 {
        "lt_1ms"
    } else if elapsed_us < 5_000 {
        "1_5ms"
    } else if elapsed_us < 20_000 {
        "5_20ms"
    } else {
        "ge_20ms"
    }
}

fn log_event(
    outcome: &'static str,
    reason: &'static str,
    carets: usize,
    revision: u64,
    elapsed_us: u128,
) {
    app_log!(
        Level::Info,
        "multi_caret",
        "batch",
        "outcome" => Value::Code(outcome),
        "reason" => Value::Code(reason),
        "carets" => Value::Count(carets as u64),
        "revision" => Value::Count(revision),
        "latency_bucket" => Value::Code(latency_bucket(elapsed_us))
    );
}

fn selection_set_from_editor(edit: &TextEdit) -> Result<SelectionSet, BatchRejectReason> {
    let all = edit.carets();
    let Some((first, rest)) = all.split_first() else {
        return Err(BatchRejectReason::EmptySelectionSet);
    };
    SelectionSet::new(
        &edit.text,
        Selection::selection(first.anchor, first.focus),
        rest.iter().map(|c| Selection::selection(c.anchor, c.focus)),
    )
}

fn set_editor_selections(edit: &mut TextEdit, set: &SelectionSet) {
    let p = set.primary();
    let primary = Caret::selection(p.anchor, p.focus);
    let secondary = set.secondary().map(|s| Caret::selection(s.anchor, s.focus));
    edit.set_carets(primary, secondary);
}

fn commit_batch_to_editor(edit: &mut TextEdit, batch: &BatchResult) {
    let p = batch.selections.primary();
    let primary = Caret::selection(p.anchor, p.focus);
    let secondary: Vec<Caret> = batch
        .selections
        .secondary()
        .map(|s| Caret::selection(s.anchor, s.focus))
        .collect();
    edit.undo_group(|e| {
        if e.text != batch.text {
            e.replace_text_recorded(batch.text.clone());
        }
        e.set_carets(primary, secondary);
    });
}

impl State {
    pub(crate) fn multi_caret_slot(&self) -> &MultiCaretSlot {
        self.slots.get(&MULTI_CARET)
    }

    fn record_multi_caret(
        &mut self,
        outcome: &'static str,
        reason: &'static str,
        carets: usize,
        revision: u64,
        elapsed_us: u128,
    ) {
        {
            let slot = self.slots.get_mut(&MULTI_CARET);
            slot.last_caret_count = carets;
            slot.last_revision = revision;
            slot.last_outcome = outcome;
            slot.last_reason = reason;
            match outcome {
                "applied" => slot.batches_applied = slot.batches_applied.saturating_add(1),
                "rejected" => slot.batches_rejected = slot.batches_rejected.saturating_add(1),
                "collapsed" => slot.collapses = slot.collapses.saturating_add(1),
                _ => {}
            }
        }
        log_event(outcome, reason, carets, revision, elapsed_us);
    }

    fn multi_caret_guards(&self, id: u64) -> Option<(EditGuards, usize, u64)> {
        let d = self.docs.iter().find(|d| d.id == id && d.resident())?;
        let edit = d.editor();
        let read_only = d.mode == Mode::Preview || d.large.is_some();
        let composing = edit.is_composing() || edit.preedit().is_some();
        let guarded = d.mode == Mode::Live || d.disk_changed || d.live_guarded() || self.has_active_modal();
        Some((EditGuards { read_only, composing, guarded }, edit.carets().len(), edit.content_revision()))
    }

    /// Source-editor key handler for #225 shortcuts and multi-caret edit routing.
    pub(crate) fn multi_caret_source_key(&mut self, id: u64, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if keymap::matches(Bind::AddNextOccurrence, ev, Some(&*tx)) {
            let ok = self.multi_caret_add_next_occurrence(id);
            keymap::log_dispatch(
                Bind::AddNextOccurrence,
                Phase::Editor,
                if ok { "success" } else { "refused" },
            );
            return true;
        }
        if keymap::matches(Bind::AddCaretAbove, ev, Some(&*tx)) {
            let ok = self.multi_caret_add_vertical(id, true);
            keymap::log_dispatch(
                Bind::AddCaretAbove,
                Phase::Editor,
                if ok { "success" } else { "refused" },
            );
            return true;
        }
        if keymap::matches(Bind::AddCaretBelow, ev, Some(&*tx)) {
            let ok = self.multi_caret_add_vertical(id, false);
            keymap::log_dispatch(
                Bind::AddCaretBelow,
                Phase::Editor,
                if ok { "success" } else { "refused" },
            );
            return true;
        }
        if ev.key == Key::Escape && !ev.mods.ctrl && !ev.mods.cmd && !ev.mods.alt && !ev.mods.shift {
            if self.docs.iter().any(|d| d.id == id && d.resident() && d.editor().has_extra_carets()) {
                self.collapse_multi_carets(id, "escape");
                return true;
            }
        }
        self.multi_caret_source_edit_key(id, ev, tx)
    }

    /// Routes real Source / Split typing, erase, indent, and Enter through the
    /// transactional planner when secondary carets are active. Returns `false` for
    /// single-caret editing and during IME composition so pinned Rune stays in charge.
    fn multi_caret_source_edit_key(&mut self, id: u64, ev: &KeyEvent, tx: &mut Tx) -> bool {
        let m = ev.mods;
        if m.cmd || m.ctrl || m.alt || m.logo {
            return false;
        }
        {
            let Some(d) = self.docs.iter().find(|d| d.id == id && d.resident()) else {
                return false;
            };
            let edit = d.editor();
            if !edit.has_extra_carets() {
                return false;
            }
            // Never intercept IME composition unsafely — leave the native path alone.
            if edit.is_composing() || edit.preedit().is_some() {
                return false;
            }
        }

        let result = match &ev.key {
            Key::Text(text) if !text.is_empty() => self.multi_caret_insert(id, text, tx),
            Key::Backspace if !m.shift => self.multi_caret_backspace(id, tx),
            Key::Delete if !m.shift => self.multi_caret_delete_forward(id, tx),
            Key::Tab if !m.shift => self.multi_caret_indent(id, SOURCE_INDENT_UNIT, tx),
            Key::Tab if m.shift => self.multi_caret_outdent(id, SOURCE_INDENT_WIDTH, tx),
            Key::Enter if !m.shift => self.multi_caret_insert(id, "\n", tx),
            _ => return false,
        };
        match result {
            Ok(()) => true,
            // Let IME keep composing if a race flips composing after the pre-check.
            Err(BatchRejectReason::Composing) => false,
            // Consume the key on other rejects so Rune native multi-caret cannot partially apply.
            Err(_) => true,
        }
    }

    pub(crate) fn multi_caret_source_paste(
        &mut self,
        id: u64,
        content: &rune::ClipboardContent,
        tx: &mut Tx,
    ) -> bool {
        let text = content.text();
        if text.is_empty() {
            return false;
        }
        {
            let Some(d) = self.docs.iter().find(|d| d.id == id && d.resident()) else {
                return false;
            };
            let edit = d.editor();
            if !edit.has_extra_carets() {
                return false;
            }
            if edit.is_composing() || edit.preedit().is_some() {
                return false;
            }
        }
        match self.multi_caret_paste(id, text, tx) {
            Ok(()) => true,
            Err(BatchRejectReason::Composing) => false,
            Err(_) => true,
        }
    }

    /// Collapses extra carets on document `id` back to primary, recording a privacy-safe diagnostic.
    pub(crate) fn collapse_multi_carets(&mut self, id: u64, reason: &'static str) -> bool {
        let t0 = Instant::now();
        let Some(d) = self.docs.iter_mut().find(|d| d.id == id && d.resident()) else {
            return false;
        };
        let Some(edit) = d.loaded_editor_mut() else {
            return false;
        };
        if !edit.has_extra_carets() {
            return false;
        }
        let rev = edit.content_revision();
        edit.clear_extra_carets();
        self.record_multi_caret("collapsed", reason, 1, rev, t0.elapsed().as_micros());
        true
    }

    /// Collapses extra carets on the currently active document if any exist.
    pub(crate) fn collapse_active_multi_carets(&mut self, reason: &'static str) -> bool {
        let Some(id) = self.active_doc().map(|d| d.id) else {
            return false;
        };
        self.collapse_multi_carets(id, reason)
    }

    pub(crate) fn multi_caret_add_next_occurrence(&mut self, id: u64) -> bool {
        let t0 = Instant::now();
        let Some((guards, carets, rev)) = self.multi_caret_guards(id) else {
            return false;
        };
        if let Err(reason) = guards.check() {
            self.record_multi_caret("rejected", reason.code(), carets, rev, t0.elapsed().as_micros());
            return false;
        }
        let next = {
            let Some(d) = self.docs.iter().find(|d| d.id == id && d.resident()) else {
                return false;
            };
            let edit = d.editor();
            selection_set_from_editor(edit)
                .and_then(|sels| multi_caret::add_next_occurrence(&edit.text, &sels))
        };
        match next {
            Ok(Some(set)) => {
                let count = set.len();
                if let Some(d) = self.docs.iter_mut().find(|d| d.id == id)
                    && let Some(edit) = d.loaded_editor_mut()
                {
                    set_editor_selections(edit, &set);
                }
                self.record_multi_caret("applied", "add_next_occurrence", count, rev, t0.elapsed().as_micros());
                true
            }
            Ok(None) => {
                self.record_multi_caret("rejected", "no_next_occurrence", carets, rev, t0.elapsed().as_micros());
                false
            }
            Err(reason) => {
                self.record_multi_caret("rejected", reason.code(), carets, rev, t0.elapsed().as_micros());
                false
            }
        }
    }

    pub(crate) fn multi_caret_add_vertical(&mut self, id: u64, above: bool) -> bool {
        let t0 = Instant::now();
        let Some((guards, carets, rev)) = self.multi_caret_guards(id) else {
            return false;
        };
        if let Err(reason) = guards.check() {
            self.record_multi_caret("rejected", reason.code(), carets, rev, t0.elapsed().as_micros());
            return false;
        }
        let next = {
            let Some(d) = self.docs.iter().find(|d| d.id == id && d.resident()) else {
                return false;
            };
            let edit = d.editor();
            selection_set_from_editor(edit).and_then(|sels| {
                if above {
                    multi_caret::add_caret_above(&edit.text, &sels)
                } else {
                    multi_caret::add_caret_below(&edit.text, &sels)
                }
            })
        };
        let label = if above { "add_caret_above" } else { "add_caret_below" };
        match next {
            Ok(Some(set)) => {
                let count = set.len();
                if let Some(d) = self.docs.iter_mut().find(|d| d.id == id)
                    && let Some(edit) = d.loaded_editor_mut()
                {
                    set_editor_selections(edit, &set);
                }
                self.record_multi_caret("applied", label, count, rev, t0.elapsed().as_micros());
                true
            }
            Ok(None) => {
                self.record_multi_caret("rejected", "line_boundary", carets, rev, t0.elapsed().as_micros());
                false
            }
            Err(reason) => {
                self.record_multi_caret("rejected", reason.code(), carets, rev, t0.elapsed().as_micros());
                false
            }
        }
    }

    fn run_multi_caret_op<F>(
        &mut self,
        id: u64,
        op_name: &'static str,
        tx: &mut Tx,
        planner: F,
    ) -> Result<(), BatchRejectReason>
    where
        F: FnOnce(&str, &SelectionSet, EditGuards) -> Result<BatchResult, BatchRejectReason>,
    {
        let t0 = Instant::now();
        let Some((guards, carets, rev)) = self.multi_caret_guards(id) else {
            return Err(BatchRejectReason::Guarded);
        };
        let planned = {
            let Some(d) = self.docs.iter().find(|d| d.id == id && d.resident()) else {
                return Err(BatchRejectReason::Guarded);
            };
            let edit = d.editor();
            selection_set_from_editor(edit).and_then(|sels| planner(&edit.text, &sels, guards))
        };
        match planned {
            Ok(batch) => {
                let next_carets = batch.selections.len();
                let mut next_rev = rev;
                if let Some(d) = self.docs.iter_mut().find(|d| d.id == id)
                    && let Some(edit) = d.loaded_editor_mut()
                {
                    commit_batch_to_editor(edit, &batch);
                    next_rev = edit.content_revision();
                }
                if next_rev != rev {
                    self.note_source_change(id, tx);
                }
                self.record_multi_caret("applied", op_name, next_carets, next_rev, t0.elapsed().as_micros());
                Ok(())
            }
            Err(reason) => {
                self.record_multi_caret("rejected", reason.code(), carets, rev, t0.elapsed().as_micros());
                Err(reason)
            }
        }
    }

    pub(crate) fn multi_caret_apply_batch(
        &mut self,
        id: u64,
        edits: &[CoreEdit],
        tx: &mut Tx,
    ) -> Result<(), BatchRejectReason> {
        self.run_multi_caret_op(id, "raw_batch", tx, |src, sels, guards| {
            multi_caret::apply_batch(src, sels, edits, guards)
        })
    }

    pub(crate) fn multi_caret_insert(
        &mut self,
        id: u64,
        text: &str,
        tx: &mut Tx,
    ) -> Result<(), BatchRejectReason> {
        self.run_multi_caret_op(id, "insert", tx, |src, sels, guards| {
            multi_caret::plan_insert(src, sels, text, guards)
        })
    }

    pub(crate) fn multi_caret_paste(
        &mut self,
        id: u64,
        clipboard: &str,
        tx: &mut Tx,
    ) -> Result<(), BatchRejectReason> {
        self.run_multi_caret_op(id, "paste", tx, |src, sels, guards| {
            multi_caret::plan_paste(src, sels, clipboard, guards)
        })
    }

    pub(crate) fn multi_caret_backspace(
        &mut self,
        id: u64,
        tx: &mut Tx,
    ) -> Result<(), BatchRejectReason> {
        self.run_multi_caret_op(id, "backspace", tx, |src, sels, guards| {
            multi_caret::plan_backspace(src, sels, guards)
        })
    }

    pub(crate) fn multi_caret_delete_forward(
        &mut self,
        id: u64,
        tx: &mut Tx,
    ) -> Result<(), BatchRejectReason> {
        self.run_multi_caret_op(id, "delete", tx, |src, sels, guards| {
            multi_caret::plan_delete_forward(src, sels, guards)
        })
    }

    pub(crate) fn multi_caret_indent(
        &mut self,
        id: u64,
        unit: &str,
        tx: &mut Tx,
    ) -> Result<(), BatchRejectReason> {
        self.run_multi_caret_op(id, "indent", tx, |src, sels, guards| {
            multi_caret::plan_indent(src, sels, unit, guards)
        })
    }

    pub(crate) fn multi_caret_outdent(
        &mut self,
        id: u64,
        width: usize,
        tx: &mut Tx,
    ) -> Result<(), BatchRejectReason> {
        self.run_multi_caret_op(id, "outdent", tx, |src, sels, guards| {
            multi_caret::plan_outdent(src, sels, width, guards)
        })
    }
}
