//! Native cell-context structural actions. Menus/confirmation are disposable
//! UI tickets; the existing canonical source editor is the sole transaction owner.
use super::*;
use crate::workspace::{
    Selection,
    table_edit::{Command, action_for},
};
use nomder_core::{live_edit::TableActionChange, table_edit::Action};
use rune::PointerPress;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum TableActionAnchor {
    Footer,
    Pointer(PointerPress),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ChildStamp {
    lens: CellLens,
    model: u64,
    revision: u64,
    local: (usize, usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct OwnerStamp {
    selection: Selection,
    path: Option<PathBuf>,
    disk_baseline: (Option<std::time::SystemTime>, u64, bool),
    source_before: (usize, usize),
    outer_model: u64,
    outer_rev: u64,
    outer_selection: (usize, usize),
    child: Option<ChildStamp>,
    geometry: (u64, u32, u32, [u32; 4]),
    preview_percent: u16,
    preview_family: String,
    font_epoch: u64,
    dark: bool,
}

impl OwnerStamp {
    fn capture(s: &State, hit: CellHitTarget) -> Option<Self> {
        // Never promote a raw fallback, a composing or refused input, or a
        // conflict to permission for a structural edit. Menus may outlive
        // the UI which created them, so every invocation rechecks this.
        if s.settings.is_open()
            || s.history.workbench.open()
            || s.pending_close.is_some()
            || s.viewing_image.is_some()
            || s.viewing_diagram.is_some()
        {
            return None;
        }
        let d = s
            .active_doc()
            .filter(|d| hit.matches(d) && d.editable() && !d.disk_changed)?;
        let l = d.live.as_ref()?;
        let source = d.editor();
        let before = (source.anchor, source.focus);
        if !l.current(source)
            || l.guarded()
            || l.field.has_extra_carets()
            || l.field_revision != l.field.content_revision()
            || l.field.text != l.view.visible
            || l.canonical_selection != before
            || source.is_secure()
            || source.is_rich()
            || !source.is_plain()
            || source.is_single_line()
            || source.is_composing()
            || source.has_extra_carets()
            || source.has_display_transforms()
        {
            return None;
        }
        let outer = (l.field.anchor, l.field.focus);
        let child = if let Some(c) = &l.cell {
            let local = (c.field.anchor, c.field.focus);
            if c.field_revision != c.field.content_revision()
                || c.field.has_extra_carets()
                || c.field.is_composing()
                || c.lens.is_verbatim() || c.lens.visible() != c.field.text.as_str()
                || l.view.cell_selection(&source.text, &c.lens, local).ok() != Some(before)
                || l.view
                    .table(c.lens.address.table_start)
                    .is_none_or(|t| outer != (t.anchor, t.anchor))
            {
                return None;
            }
            Some(ChildStamp {
                lens: c.lens.clone(),
                model: c.field.model_id(),
                revision: c.field.content_revision(),
                local,
            })
        } else {
            // At a protected table anchor the reverse projection can be
            // ambiguous. The prior selection is an existing canonical caret,
            // not an edit capability; require precisely its displayed mapping.
            if outer != (l.view.to_display(before.0), l.view.to_display(before.1)) {
                return None;
            }
            None
        };
        let prefs = s.appearance.current();
        Some(Self {
            selection: s.selection(),
            path: d.path.clone(),
            disk_baseline: (d.modified, d.len, d.bom),
            source_before: before,
            outer_model: l.field.model_id(),
            outer_rev: l.field.content_revision(),
            outer_selection: outer,
            child,
            geometry: l.rows.table_action_geometry(),
            preview_percent: prefs.preview_percent,
            preview_family: prefs.preview_family.clone(),
            font_epoch: rune::text::font_epoch(),
            dark: s.is_dark(),
        })
    }
}

#[derive(Clone)]
pub(crate) struct LiveTableMenu {
    pub(crate) serial: u64,
    pub(crate) anchor: TableActionAnchor,
    hit: CellHitTarget,
    owner: OwnerStamp,
    proof: TableObject,
    return_key: String,
}

impl LiveTableMenu {
    fn bind(
        s: &State,
        hit: CellHitTarget,
        serial: u64,
        anchor: TableActionAnchor,
        tx: &Tx,
    ) -> Option<Self> {
        let owner = OwnerStamp::capture(s, hit)?;
        let d = s.active_doc()?;
        let l = d.live.as_ref()?;
        let proof = l.view.table(hit.address.table_start)?.clone();
        // Actual keyboard focus on an inactive grid box may invoke the menu
        // without turning it into another input. Otherwise retain the
        // current active native child or the outer editor on dismissal.
        let box_key = cell_key(hit.address);
        let return_key = if tx.focused() == Some(box_key.as_str()) {
            box_key
        } else {
            l.focus_key()
        };
        Some(Self {
            serial,
            anchor,
            hit,
            owner,
            proof,
            return_key,
        })
    }
    fn current(&self, s: &State) -> bool {
        OwnerStamp::capture(s, self.hit).as_ref() == Some(&self.owner)
            && s.active_doc()
                .and_then(|d| d.live.as_ref())
                .and_then(|l| l.view.table(self.hit.address.table_start))
                == Some(&self.proof)
    }
    pub(crate) fn action(&self, s: &State, command: Command) -> Option<Action> {
        if !self.current(s) {
            return None;
        }
        let a = action_for(
            &self.proof.raw,
            self.hit.address.row,
            self.hit.address.column,
            command,
        )?;
        s.active_doc()?
            .live
            .as_ref()?
            .view
            .table_action_available(self.hit.address, a)
            .then_some(a)
    }
    pub(crate) fn context_label(&self) -> String {
        let row = match self.hit.address.row {
            Row::Header => "Header row".into(),
            Row::Body(i) => format!("Row {}", i + 2),
        };
        format!("{row} · Column {}", self.hit.address.column + 1)
    }
    fn restore_focus(&self, s: &State, tx: &mut Tx) {
        if self.current(s) {
            tx.focus(&self.return_key, false);
        }
    }
}

pub(crate) struct LiveTableConfirmation {
    choice: LiveTableMenu,
    command: Command,
    pub(crate) nonempty: usize,
    pub(crate) label: String,
}
impl LiveTableConfirmation {
    pub(crate) fn serial(&self) -> u64 {
        self.choice.serial
    }
    pub(crate) fn context_label(&self) -> String {
        self.choice.context_label()
    }
}

#[derive(Default)]
pub(crate) struct LiveTableActions {
    serial: u64,
    menu: Option<LiveTableMenu>,
    confirm: Option<LiveTableConfirmation>,
}
impl LiveTableActions {
    pub(crate) fn dismiss(&mut self) {
        self.menu = None;
        self.confirm = None;
    }
    pub(super) fn open(&self) -> bool {
        self.menu.is_some() || self.confirm.is_some()
    }
}

impl Surface {
    fn apply_table_action_source(&mut self, source: &mut TextEdit, ch: TableActionChange) -> bool {
        let TableActionChange {
            expected,
            candidate,
            source_before,
            source_after,
            next,
            lens,
            local_after,
        } = ch;
        // No reuse of the cell-only equivalent_outer_coordinates path:
        // row ordinals, alignment, native grid and hit identities may change.
        // Validate all final owner and input-budget conditions before any write.
        if !self.current(source)
            || self.guarded()
            || self.field.has_extra_carets()
            || self.field_revision != self.field.content_revision()
            || self.field.text != self.view.visible
            || source.text != expected
            || source.text == candidate
            || (source.anchor, source.focus) != source_before
            || self.canonical_selection != source_before
            || source.is_secure()
            || source.is_rich()
            || !source.is_plain()
            || source.is_single_line()
            || source.is_composing()
            || source.has_extra_carets()
            || source.has_display_transforms()
            || candidate.len() > MAX_SOURCE_BYTES
            || source
                .input_budget()
                .is_some_and(|b| b.measure(&candidate) > b.max())
            || next.cell_selection(&candidate, &lens, local_after).ok() != Some(source_after)
        {
            return false;
        }
        let Some(t) = next.table(lens.address.table_start) else {
            return false;
        };
        let anchor = t.anchor;
        let restore = if self.view.visible == next.visible {
            self.cell_return_main()
                .unwrap_or((self.field.anchor, self.field.focus))
        } else {
            // Mixed physical LF/CRLF can change the one retained table
            // separator. Do not reinterpret an old visible offset after it.
            outside(&next, t, false)
        };
        let Some(c) = CellSurface::new(&next, &candidate, lens, local_after, restore) else {
            return false;
        };
        source.undo_group(|s| {
            s.replace_text_recorded(candidate);
            s.set_selection(source_after.0, source_after.1);
        });
        self.source_revision = source.content_revision();
        self.canonical_selection = source_after;
        self.input_epoch = self.input_epoch.wrapping_add(1);
        if self.field.text != next.visible {
            self.field.replace_text(&next.visible);
        }
        self.field.set_selection(anchor, anchor);
        self.view = next;
        self.cell = Some(c);
        self.rows.invalidate();
        self.finish_field();
        true
    }
}

fn action_code(a:Action)->&'static str {
    match a {Action::InsertRow(_)=>"insert_row",Action::DeleteRow(_)=>"delete_row",Action::MoveRow{..}=>"move_row",
        Action::InsertColumn{..}=>"insert_column",Action::DeleteColumn{..}=>"delete_column",Action::MoveColumn{..}=>"move_column",Action::Align{..}=>"align"}
}
impl State {
    /// Once a source/selection/viewport conflict invalidates a popup it may
    /// not become current again if a later update happens to restore the same
    /// values (e.g. a short-lived read error or zoom away and back).
    pub(crate) fn poll_live_table_actions(&mut self) -> bool {
        let stale = self
            .table_edit
            .live
            .menu
            .as_ref()
            .is_some_and(|m| !m.current(self))
            || self
                .table_edit
                .live
                .confirm
                .as_ref()
                .is_some_and(|c| !c.choice.current(self));
        if stale {
            self.table_edit.live.dismiss();
        }
        stale
    }
    pub(crate) fn live_table_menu(&self) -> Option<&LiveTableMenu> {
        self.table_edit
            .live
            .menu
            .as_ref()
            .filter(|m| m.current(self))
    }
    pub(crate) fn live_table_confirmation(&self) -> Option<&LiveTableConfirmation> {
        self.table_edit
            .live
            .confirm
            .as_ref()
            .filter(|c| c.choice.current(self))
    }
    pub(crate) fn live_table_actions_available(&self, hit: CellHitTarget) -> bool {
        OwnerStamp::capture(self, hit).is_some()
    }
    pub(crate) fn observe_live_table_viewport(
        &mut self,
        target: InputTarget,
        rect: [f32; 4],
        tx: &mut Tx,
    ) {
        let changed = self
            .active_doc_mut()
            .filter(|d| target.matches(d))
            .and_then(|d| d.live.as_mut())
            .is_some_and(|l| l.rows.remember_table_action_viewport(rect));
        if changed && self.table_edit.live.open() {
            // Context pointer coordinates are screen-relative; don't leave
            // an old menu visible after the viewport changes its bounds.
            self.table_edit.live.dismiss();
        } else {
            tx.live_only();
        }
    }
    pub(crate) fn open_live_table_actions(
        &mut self,
        hit: CellHitTarget,
        anchor: TableActionAnchor,
        tx: &mut Tx,
    ) {
        if matches!(anchor, TableActionAnchor::Footer)
            && self
                .live_table_menu()
                .is_some_and(|m| m.hit.address == hit.address && m.anchor == anchor)
        {
            if let Some(m) = self.table_edit.live.menu.take() {
                m.restore_focus(self, tx);
            }
            return;
        }
        let serial = self.table_edit.live.serial.wrapping_add(1);
        let Some(menu) = LiveTableMenu::bind(self, hit, serial, anchor, tx) else {
            self.status = "Finish or resolve the current input before changing the table.".into();
            return;
        };
        self.dismiss_table_edit();
        self.table_edit.live.serial = serial;
        self.table_edit.live.menu = Some(menu);
        // RuneKit owns the menu focus trap and first-enabled-item focus.
        self.status.clear();
    }
    pub(crate) fn close_live_table_actions(&mut self, serial: u64, tx: &mut Tx) {
        if self
            .table_edit
            .live
            .menu
            .as_ref()
            .is_some_and(|m| m.serial == serial)
            && let Some(m) = self.table_edit.live.menu.take()
        {
            m.restore_focus(self, tx);
        }
    }
    pub(crate) fn live_table_command(&mut self, serial: u64, command: Command, tx: &mut Tx) {
        if !self
            .table_edit
            .live
            .menu
            .as_ref()
            .is_some_and(|m| m.serial == serial)
        {
            return;
        }
        let m = self
            .table_edit
            .live
            .menu
            .take()
            .expect("matched live table menu");
        let Some(a) = m.action(self, command) else {
            m.restore_focus(self, tx);
            self.status = "The table or selection changed. Open Table actions again.".into();
            return;
        };
        let confirm = match a {
            Action::DeleteRow(i) => {
                let n = m.proof.raw.rows[i]
                    .cells
                    .iter()
                    .filter(|c| !c.trimmed.is_empty())
                    .count();
                (n > 0).then_some((n, "row"))
            }
            Action::DeleteColumn { column, .. } => {
                let count = m
                    .proof
                    .rows()
                    .filter(|(_, r)| !r.cells[column].trimmed.is_empty())
                    .count();
                Some((count, "column"))
            }
            _ => None,
        };
        if let Some((nonempty, label)) = confirm {
            self.table_edit.live.confirm = Some(LiveTableConfirmation {
                choice: m,
                command,
                nonempty,
                label: label.into(),
            });
            tx.focus("live-table-delete-cancel", false);
            return;
        }
        self.apply_live_table_action(m, a, tx);
    }
    pub(crate) fn finish_live_table_delete(&mut self, serial: u64, confirmed: bool, tx: &mut Tx) {
        if !self
            .table_edit
            .live
            .confirm
            .as_ref()
            .is_some_and(|m| m.serial() == serial)
        {
            return;
        }
        let c = self
            .table_edit
            .live
            .confirm
            .take()
            .expect("matched live table confirmation");
        if !confirmed {
            c.choice.restore_focus(self, tx);
            return;
        }
        let Some(a) = c.choice.action(self, c.command) else {
            self.status = "The table or selection changed. Open Table actions again.".into();
            return;
        };
        self.apply_live_table_action(c.choice, a, tx);
    }
    fn apply_live_table_action(&mut self, choice: LiveTableMenu, action: Action, tx: &mut Tx) {
        let started=std::time::Instant::now();
        let hit=choice.hit;let before=choice.owner.source_before;let cmd=action_code(action);
        let event=|outcome,after|diag::structural(hit.address,hit.source_model,hit.source_rev,after,before,cmd,outcome,started);
        if !choice.current(self) {event(Outcome::Stale,hit.source_rev);return;}

        let plan = self.active_doc().and_then(|d| {
            let l = d.live.as_ref()?;
            Some(l.view.plan_table_action(
                &d.editor().text,
                choice.hit.address,
                choice.owner.source_before,
                action,
                d.bom,
            ))
        });
        let change = match plan {
            Some(Ok(Some(plan))) => plan,
            Some(Ok(None)) => {
                event(Outcome::Noop,hit.source_rev);
                choice.restore_focus(self, tx);
                return;
            }
            _ => {
                event(Outcome::Structural,hit.source_rev);
                choice.restore_focus(self, tx);
                self.status="This change would not preserve the table's source. Edit its Markdown in Source.".into();
                return;
            }
        };
        if !choice.current(self) {
            return;
        }
        let Some(d) = self.active_doc_mut() else {
            return;
        };
        let Some(mut l) = d.live.take() else { return };
        let applied = l.apply_table_action_source(d.editor_mut(), change);
        event(if applied{Outcome::Accepted}else{Outcome::Stale},d.editor().content_revision());
        let key = l.focus_key();
        let id = d.id;
        d.live = Some(l);
        if applied {
            self.status.clear();
            self.finish_live_source_commit(id, false, tx);
            // The table's new topology and subsequent line-widget geometry
            // constitute one visible commit, never interleaved hit domains.
            tx.instant();
            tx.focus(&key, false);
        } else {
            self.status = "The table or selection changed. Open Table actions again.".into();
            choice.restore_focus(self, tx);
        }
    }
}
