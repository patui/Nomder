//! Explicit Source/Split table transactions using the live plain TextEdit, never a render buffer.
use super::{Mode, Selection, State};
use nomder_core::table_edit::{self, Action, Alignment, Limits, RawCell, RawRow, RawTable, Row};
use rune::Tx;
use rune_kit::{
    Markdown,
    markdown::{RawTableAlignment, RawTableLimits, RawTableRow, RawTableSource, StreamSourceKey},
};
use std::path::PathBuf;

const MAX_INTERACTIVE_SOURCE: usize = 512 * 1024;
const UNAVAILABLE: &str = "Place one caret inside a regular Markdown table cell.";
const STALE: &str = "The source or selection changed. Open Table actions again.";

#[derive(Default)]
pub(crate) struct TableEdit {
    menu: Option<Menu>,
    confirmation: Option<Confirmation>,
    next: u64,
    pub(crate) live: super::live_edit::LiveTableActions,
}

struct Stamp {
    selection: Selection,
    id: u64,
    path: Option<PathBuf>,
    mode: Mode,
    source_id: u64,
    preview_revision: u64,
    model_id: u64,
    revision: u64,
    caret: [usize; 2],
}

impl Stamp {
    fn capture(state: &State) -> Option<Self> {
        let d = eligible(state)?;
        let edit = d.editor();
        Some(Self {
            selection: state.selection(), id: d.id, path: d.path.clone(), mode: d.mode,
            source_id: d.preview_identity(), preview_revision: d.preview_revision,
            model_id: edit.model_id(), revision: edit.content_revision(), caret: [edit.anchor, edit.focus],
        })
    }

    fn current(&self, state: &State) -> bool {
        let Some(d) = eligible(state) else { return false };
        let edit = d.editor();
        state.selection() == self.selection && d.id == self.id && d.path == self.path
            && d.mode == self.mode && d.preview_identity() == self.source_id
            && d.preview_revision == self.preview_revision
            && edit.model_id() == self.model_id && edit.content_revision() == self.revision
            && [edit.anchor, edit.focus] == self.caret
    }
}

fn eligible(s: &State) -> Option<&super::Document> {
    let d = s.active_doc()?;
    let edit = d.editor();
    (s.can_format_source() && !d.disk_changed && !d.stale_preview()
        && !edit.is_secure() && !edit.is_rich() && !edit.is_composing() && !edit.has_extra_carets()
        && edit.text.len() <= MAX_INTERACTIVE_SOURCE).then_some(d)
}

pub(super) fn raw(source: &str, at: usize, key: Option<StreamSourceKey>) -> Option<RawTable> {
    let RawTableSource { header, delimiter, rows, alignment } = Markdown::source_table_at(
        source, at, crate::ui::preview::dialect(), RawTableLimits {
            bytes: table_edit::MAX_TABLE_BYTES,
            rows: table_edit::MAX_ROWS,
            columns: table_edit::MAX_COLUMNS,
            cells: table_edit::MAX_CELLS,
        }, key,
    )?;
    let convert = |r: RawTableRow| RawRow {
        content: r.content, line: r.line, leading_pipe: r.leading_pipe, trailing_pipe: r.trailing_pipe,
        cells: r.cells.into_iter().map(|x| RawCell { raw: x.raw, trimmed: x.trimmed }).collect(),
    };
    Some(RawTable {
        header: convert(header),
        delimiter: convert(delimiter),
        rows: rows.into_iter().map(convert).collect(),
        alignment: alignment.into_iter().map(|value| match value {
            RawTableAlignment::None => Alignment::Default,
            RawTableAlignment::Left => Alignment::Left,
            RawTableAlignment::Center => Alignment::Center,
            RawTableAlignment::Right => Alignment::Right,
        }).collect(),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PhysicalRow { Header, Delimiter, Body(usize) }

fn cell_at(raw: &RawTable, at: usize) -> Option<(PhysicalRow, usize)> {
    let physical = [(&raw.header, PhysicalRow::Header), (&raw.delimiter, PhysicalRow::Delimiter)]
        .into_iter()
        .chain(raw.rows.iter().enumerate().map(|(i, row)| (row, PhysicalRow::Body(i))));
    physical.filter(|(r, _)| (r.content.start..=r.content.end).contains(&at)).find_map(|(r, kind)| {
        r.cells.iter().position(|cell| (cell.raw.start..=cell.raw.end).contains(&at)).map(|col| (kind, col))
    })
}

fn source_cell(raw: &RawTable, caret: [usize; 2]) -> Option<(Row, usize)> {
    let bound = cell_at(raw, caret[0])?;
    // Never treat header and delimiter as one cell when the selection crosses the row boundary.
    (cell_at(raw, caret[1])? == bound).then_some((
        match bound.0 { PhysicalRow::Body(i) => Row::Body(i), _ => Row::Header },
        bound.1,
    ))
}

pub(crate) struct Menu {
    stamp: Stamp,
    pub(crate) serial: u64,
    proof: RawTable,
    row: Row,
    column: usize,
}

pub(crate) struct Confirmation {
    choice: Menu,
    pub(crate) column: usize,
    pub(crate) nonempty: usize,
}

impl Confirmation {
    pub(crate) fn serial(&self) -> u64 { self.choice.serial }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    AppendRow, RowAbove, RowBelow, DeleteRow, RowUp, RowDown,
    ColumnLeft, ColumnRight, DeleteColumn, MoveLeft, MoveRight, Align(Alignment),
}

pub(crate) fn action_for(proof:&RawTable,active:Row,column:usize,command:Command)->Option<Action>{
        if column>=proof.alignment.len() || matches!(active,Row::Body(i) if i>=proof.rows.len()){return None}
        let row = match active { Row::Header => None, Row::Body(i) => Some(i) };
        let rows = proof.rows.len();
        let cols = proof.alignment.len();
        Some(match command {
            Command::AppendRow if rows < table_edit::MAX_ROWS => Action::InsertRow(rows),
            Command::RowAbove if rows < table_edit::MAX_ROWS => Action::InsertRow(row?),
            Command::RowBelow if rows < table_edit::MAX_ROWS => Action::InsertRow(row.map_or(0, |i| i + 1)),
            Command::DeleteRow => Action::DeleteRow(row?),
            Command::RowUp => Action::MoveRow { from: row?, to: row?.checked_sub(1)?, column },
            Command::RowDown if row.is_some_and(|i| i + 1 < rows) => Action::MoveRow { from: row?, to: row? + 1, column },
            Command::ColumnLeft if cols < table_edit::MAX_COLUMNS => Action::InsertColumn { at: column, active },
            Command::ColumnRight if cols < table_edit::MAX_COLUMNS => Action::InsertColumn { at: column + 1, active },
            Command::DeleteColumn if cols > 1 => Action::DeleteColumn { column, active },
            Command::MoveLeft => Action::MoveColumn { from: column, to: column.checked_sub(1)?, active },
            Command::MoveRight if column + 1 < cols => Action::MoveColumn { from: column, to: column + 1, active },
            Command::Align(to) if proof.alignment[column] != to => Action::Align { column, to, active },
            _ => return None,
        })
}

impl Menu {
    pub(crate) fn action(&self,command:Command)->Option<Action>{action_for(&self.proof,self.row,self.column,command)}
}

impl State {
    pub(crate) fn dismiss_table_edit(&mut self) {
        self.table_edit.menu = None;
        self.table_edit.confirmation = None;
        self.table_edit.live.dismiss();
    }

    pub(crate) fn table_menu(&self) -> Option<&Menu> {
        self.table_edit.menu.as_ref().filter(|m| m.stamp.current(self))
    }

    pub(crate) fn table_confirmation(&self) -> Option<&Confirmation> {
        self.table_edit.confirmation.as_ref().filter(|c| c.choice.stamp.current(self))
    }

    fn table_notice(&mut self, s: &'static str, tx: &mut Tx) {
        if let Some(id) = self.active_id() {
            self.formatting.notice = Some((id, s));
        }
        if self.can_format_source() {
            tx.focus("input", false);
        }
    }

    pub(crate) fn close_table_menu(&mut self, serial: u64) {
        if self.table_edit.menu.as_ref().is_some_and(|m| m.serial == serial) {
            self.table_edit.menu = None;
        }
    }

    pub(crate) fn toggle_table_menu(&mut self, id: u64, tx: &mut Tx) {
        if self.active_id() != Some(id) || !self.can_format_source() {
            return;
        }
        self.menu.close("table");
        self.formatting.menu = None;
        if let Some(m) = self.table_menu() {
            let serial = m.serial;
            self.close_table_menu(serial);
            tx.focus("input", false);
            return;
        }
        self.dismiss_table_edit();
        let Some(stamp) = Stamp::capture(self) else {
            let d = self.active_doc().expect("active source editor");
            let message = if d.disk_changed {
                "Resolve the change on disk before editing this table."
            } else if d.editor().text.len() > MAX_INTERACTIVE_SOURCE {
                "Table actions are unavailable in this document. Edit its Markdown source directly."
            } else if d.stale_preview() {
                "The preview is updating. Open Table actions again."
            } else {
                "Finish composition and use one caret to edit a table."
            };
            self.table_notice(message, tx);
            return;
        };
        let d = self.active_doc().expect("verified source");
        let edit = d.editor();
        let key = if d.mode.preview()
            && d.preview_source() == edit.text.as_str()
            && nomder_core::frontmatter::split(d.preview_source()).rest_offset == 0
        {
            d.preview_key()
        } else {
            None
        };
        let Some(proof) = raw(&edit.text, stamp.caret[1], key) else {
            self.table_notice(UNAVAILABLE, tx);
            return;
        };
        if table_edit::check_table(&edit.text, &proof).is_err() {
            self.table_notice("This table cannot be edited safely here. Edit its Markdown source directly.", tx);
            return;
        }
        let Some((row, column)) = source_cell(&proof, stamp.caret) else {
            self.table_notice(UNAVAILABLE, tx);
            return;
        };
        self.table_edit.next = self.table_edit.next.wrapping_add(1);
        self.table_edit.menu = Some(Menu { stamp, serial: self.table_edit.next, proof, row, column });
        self.formatting.notice = None;
    }

    pub(crate) fn table_command(&mut self, serial: u64, command: Command, tx: &mut Tx) {
        let Some(m) = self.table_edit.menu.as_ref().filter(|m| m.serial == serial) else { return };
        if !m.stamp.current(self) {
            let same_doc = self.active_id() == Some(m.stamp.id);
            self.close_table_menu(serial);
            if same_doc { self.table_notice(STALE, tx); }
            return;
        }
        let choice = self.table_edit.menu.take().expect("checked menu");
        let Some(action) = choice.action(command) else {
            self.table_notice("That table action is unavailable.", tx);
            return;
        };
        if let Action::DeleteColumn { column, .. } = action {
            let nonempty = choice.proof.rows.iter().filter(|r| !r.cells[column].trimmed.is_empty()).count();
            self.table_edit.confirmation = Some(Confirmation { choice, column, nonempty });
            tx.focus("table-delete-cancel", false);
            return;
        }
        self.apply_table_edit(choice, action, tx);
    }

    pub(crate) fn finish_table_delete(&mut self, serial: u64, confirmed: bool, tx: &mut Tx) {
        if !self.table_edit.confirmation.as_ref().is_some_and(|pending| pending.serial() == serial) {
            return;
        }
        let pending = self.table_edit.confirmation.take().expect("matched confirmation");
        if !confirmed {
            if pending.choice.stamp.current(self) { tx.focus("input", false); }
            return;
        }
        if !pending.choice.stamp.current(self) {
            self.table_notice(STALE, tx);
            return;
        }
        if let Some(action) = pending.choice.action(Command::DeleteColumn) {
            self.apply_table_edit(pending.choice, action, tx);
        }
    }

    fn apply_table_edit(&mut self, choice: Menu, action: Action, tx: &mut Tx) {
        if !choice.stamp.current(self) { self.table_notice(STALE, tx); return; }
        let d = self.active_doc().expect("verified source");
        let limit = Limits { max_file_bytes: nomder_core::files::MAX_BYTES as usize, bom: d.bom };
        let plan = match table_edit::plan(&d.editor().text, &choice.proof, action, limit, |s| raw(s, 0, None)) {
            Ok(Some(plan)) => plan,
            Ok(None) => { tx.focus("input", false); return; }
            Err(_) => { self.table_notice("This change would not preserve the table's source.", tx); return; }
        };
        if !choice.stamp.current(self) { self.table_notice(STALE, tx); return; }
        let Some((range, replacement)) = plan.guarded_replacement(&self.active_doc().expect("verified source").editor().text) else {
            self.table_notice(STALE, tx);
            return;
        };
        let editor = self.active_doc_mut().expect("verified source").editor_mut();
        if let Some(budget) = editor.input_budget()
            && !replacement.is_empty()
            && budget.measure(&editor.text[..range.start])
                + budget.measure(&editor.text[range.end..])
                + budget.measure(replacement) > budget.max()
        {
            self.table_notice("This change would exceed the editor's input limit.", tx);
            return;
        }
        let revision = editor.content_revision();
        editor.undo_group(|edit| {
            edit.set_selection(range.start, range.end);
            if edit.range() != (range.start, range.end) {
                edit.set_selection(choice.stamp.caret[0], choice.stamp.caret[1]);
                return;
            }
            edit.insert(replacement);
            edit.set_caret(plan.caret);
        });
        if editor.content_revision() != revision {
            self.formatting.notice = None;
            self.note_source_change(choice.stamp.id, tx);
        }
        tx.focus("input", false);
    }
}

#[cfg(test)]
mod tests;
