//! Toolbar table grid picker (#127): hover a grid to choose columns x rows,
//! click to insert a GFM table at the captured caret as one undo step.
use super::{State, Target};
use crate::app_log::{self, Level, Value as V};
use crate::workspace::Mode;
use nomder_core::formatting::insert;
use rune::Tx;
use std::time::Instant;

/// Initial grid shown when the picker opens, on both axes.
pub(crate) const TABLE_GRID_BASE: usize = 10;
/// Upper bound on either axis, keeping the popover inside ordinary windows.
pub(crate) const TABLE_GRID_LIMIT: usize = insert::TABLE_GRID_MAX;

/// Grid extent for a hovered 1-based index: at least the base, one spare track
/// past the hovered cell so the edge keeps expanding, never past the limit.
pub(crate) fn grid_extent(hovered: usize, limit: usize) -> usize {
    if limit == 0 {
        return 0;
    }
    hovered.saturating_add(1).clamp(TABLE_GRID_BASE.min(limit), limit)
}

/// Visible (columns, rows) for the current hover; the base grid without hover.
pub(crate) fn grid_size(hover: Option<(usize, usize)>, limit: (usize, usize)) -> (usize, usize) {
    match hover {
        Some((cols, rows)) => (grid_extent(cols, limit.0), grid_extent(rows, limit.1)),
        None => (TABLE_GRID_BASE.min(limit.0), TABLE_GRID_BASE.min(limit.1)),
    }
}

/// Map a point in the grid's own layout points to a 1-based (column, row).
pub(crate) fn cell_at(x: f32, y: f32, pitch: f32, size: (usize, usize)) -> Option<(usize, usize)> {
    if !x.is_finite() || !y.is_finite() || pitch <= 0. || x < 0. || y < 0. {
        return None;
    }
    let col = (x / pitch).floor() as usize + 1;
    let row = (y / pitch).floor() as usize + 1;
    (col <= size.0 && row <= size.1).then_some((col, row))
}

pub(crate) fn dimension_label(cols: usize, rows: usize) -> String {
    format!("{cols} x {rows}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DismissReason {
    Escape,
    OutsideClick,
    Toggle,
    Confirm,
    ModeChange,
}
impl DismissReason {
    fn code(self) -> &'static str {
        match self {
            Self::Escape => "escape",
            Self::OutsideClick => "outside_click",
            Self::Toggle => "toggle",
            Self::Confirm => "confirm",
            Self::ModeChange => "mode_change",
        }
    }
}

pub(crate) struct TableGridPicker {
    pub(crate) serial: u64,
    target: Target,
    mode: Mode,
    /// Hovered (column, row), 1-based.
    pub(crate) hover: Option<(usize, usize)>,
    opened: Instant,
}

#[derive(Default)]
pub(crate) struct TableGridState {
    picker: Option<TableGridPicker>,
    next: u64,
}

fn mode_code(mode: Mode) -> &'static str {
    crate::op_log::mode_name(mode)
}

fn elapsed_ms(start: Instant) -> u64 {
    start.elapsed().as_millis().min(u128::from(u64::MAX)) as u64
}

impl State {
    pub(crate) fn table_grid_picker(&self) -> Option<&TableGridPicker> {
        self.formatting.table_grid.picker.as_ref()
    }

    /// Toolbar Table button: open the picker at the current caret, or close it.
    pub(crate) fn toggle_table_grid(&mut self, expected: u64, tx: &mut Tx) {
        if self.formatting.table_grid.picker.is_some() {
            self.dismiss_table_grid(DismissReason::Toggle);
            tx.focus("input", false);
            return;
        }
        let mode = self.active_doc().map(|d| d.mode);
        let Some(target) = self.format_target().filter(|t| t.id == expected) else {
            app_log::log(Level::Info, "table_grid", "open", &[
                ("outcome", V::Code("refused")), ("reason", V::Code("unavailable")),
            ]);
            return;
        };
        self.formatting.menu = None;
        let grid = &mut self.formatting.table_grid;
        grid.next = grid.next.wrapping_add(1);
        let serial = grid.next;
        grid.picker = Some(TableGridPicker {
            serial, target, mode: mode.unwrap_or(Mode::Editor), hover: None, opened: Instant::now(),
        });
        app_log::log(Level::Info, "table_grid", "open", &[
            ("outcome", V::Code("opened")),
            ("mode", V::Code(mode_code(mode.unwrap_or(Mode::Editor)))),
            ("grid_cols", V::Count(TABLE_GRID_BASE as u64)),
            ("grid_rows", V::Count(TABLE_GRID_BASE as u64)),
            ("picker", V::Count(serial)),
        ]);
    }

    /// Largest (columns, rows) the picker offers in the active mode (#166).
    /// Source and Split keep the full picker range. Live Edit only offers
    /// sizes that the native table projection can render: at most
    /// MAX_TABLE_NATIVE_COLUMNS columns, rows bounded by the per-table and
    /// document cell budgets, and nothing once the document already shows
    /// MAX_TABLE_OBJECTS native tables.
    pub(crate) fn table_grid_limits(&self) -> (usize, usize) {
        let full = (TABLE_GRID_LIMIT, TABLE_GRID_LIMIT);
        let Some(doc) = self.active_doc().filter(|d| d.mode == Mode::Live) else { return full };
        use nomder_core::live_edit::{MAX_TABLE_NATIVE_CELLS, MAX_TABLE_NATIVE_COLUMNS, MAX_TABLE_OBJECTS};
        let (count, used) = doc.live.as_ref().map_or((0, 0), |l| {
            (l.view.tables.len(), l.view.tables.iter().map(|t| t.cell_count()).sum::<usize>())
        });
        if count >= MAX_TABLE_OBJECTS {
            return (0, 0);
        }
        let cols = TABLE_GRID_LIMIT.min(MAX_TABLE_NATIVE_COLUMNS);
        let remaining = MAX_TABLE_NATIVE_CELLS.saturating_sub(used);
        // Every offered column count must keep all offered rows native, so the
        // row bound uses the widest offered table.
        let rows = TABLE_GRID_LIMIT.min(remaining / cols.max(1)).min(MAX_TABLE_NATIVE_CELLS / cols.max(1));
        if rows == 0 { (0, 0) } else { (cols, rows) }
    }

    /// Pointer moved over a cell. Only state changes repaint.
    pub(crate) fn hover_table_grid(&mut self, serial: u64, cell: Option<(usize, usize)>) {
        let limit = self.table_grid_limits();
        let Some(picker) = self.formatting.table_grid.picker.as_mut().filter(|p| p.serial == serial) else { return };
        let cell = cell.filter(|&(c, r)| (1..=limit.0).contains(&c) && (1..=limit.1).contains(&r));
        picker.hover = cell;
    }

    /// Popover close callback: Escape or an outside press.
    pub(crate) fn close_table_grid_from_popover(&mut self, serial: u64, fallback: DismissReason) {
        if !self.formatting.table_grid.picker.as_ref().is_some_and(|p| p.serial == serial) {
            return;
        }
        self.dismiss_table_grid(fallback);
    }

    pub(crate) fn dismiss_table_grid(&mut self, reason: DismissReason) {
        let Some(picker) = self.formatting.table_grid.picker.take() else { return };
        if reason == DismissReason::Confirm {
            return;
        }
        app_log::log(Level::Info, "table_grid", "dismiss", &[
            ("reason", V::Code(reason.code())),
            ("mode", V::Code(mode_code(picker.mode))),
            ("picker", V::Count(picker.serial)),
            ("elapsed_ms", V::Count(elapsed_ms(picker.opened))),
        ]);
    }

    /// Live Edit edits table cells through a cell surface. After insertion the
    /// caret sits in the first header cell, and the projection binds that empty
    /// cell, but the shared patch path returns keyboard focus to the main Live
    /// input, so typing would become an unapplied edit. Move focus to the bound
    /// cell input; if no cell is bound, enter the first header cell explicitly.
    fn enter_inserted_live_table_cell(&mut self, tx: &mut Tx) {
        let Some(doc) = self.active_doc().filter(|d| d.mode == Mode::Live) else { return };
        let Some(live) = doc.live.as_ref().filter(|l| l.pending.is_none() && l.pending_cell.is_none()) else { return };
        if let Some(cell) = live.cell.as_ref() {
            tx.focus(&crate::workspace::live_edit::input_key(cell.lens.address), false);
            return;
        }
        let caret = doc.editor().focus;
        let Some(table) = live.view.tables.iter().find(|t| t.source.start <= caret && caret <= t.source.end) else { return };
        let Some(target) = crate::workspace::live_edit::InputTarget::bind(doc) else { return };
        let address = nomder_core::live_edit::CellAddress {
            table_start: table.source.start,
            row: nomder_core::table_edit::Row::Header,
            column: 0,
        };
        self.activate_live_cell(target, address, tx);
    }

    /// Click on a cell: close the picker and insert the chosen table.
    pub(crate) fn confirm_table_grid(&mut self, serial: u64, cols: usize, rows: usize, tx: &mut Tx) {
        let Some(picker) = self.formatting.table_grid.picker.as_ref().filter(|p| p.serial == serial) else { return };
        let target = picker.target;
        let opened = picker.opened;
        self.dismiss_table_grid(DismissReason::Confirm);
        let mode = self.active_doc().map_or("none", |d| mode_code(d.mode));
        let log = |outcome: &'static str, reason: Option<&'static str>| {
            let mut fields = vec![
                ("cols", V::Count(cols as u64)),
                ("rows", V::Count(rows as u64)),
                ("mode", V::Code(mode)),
                ("outcome", V::Code(outcome)),
                ("picker", V::Count(serial)),
                ("elapsed_ms", V::Count(elapsed_ms(opened))),
            ];
            if let Some(reason) = reason {
                fields.push(("reason", V::Code(reason)));
            }
            app_log::log(if outcome == "applied" { Level::Info } else { Level::Warn }, "table_grid", "insert", &fields);
        };
        if self.format_target() != Some(target) {
            if let Some(id) = self.active_id() {
                self.formatting.notice = Some((id, "The document or selection changed. Try the command again."));
            }
            log("rejected", Some("stale_target"));
            tx.focus("input", false);
            return;
        }
        let limit = self.table_grid_limits();
        if cols == 0 || rows == 0 || cols > limit.0 || rows > limit.1 {
            self.formatting.notice = Some((target.id, "This table size is larger than Live Edit can show as a native table."));
            log("rejected", Some("native_limit"));
            tx.focus("input", false);
            return;
        }
        let doc = self.active_doc().expect("verified target");
        if doc.disk_changed {
            self.formatting.notice = Some((target.id, "Resolve this document's disk change before inserting."));
            log("rejected", Some("disk_conflict"));
            tx.focus("input", false);
            return;
        }
        let before = doc.editor().content_revision();
        match insert::table_grid(&doc.editor().text, target.caret, cols, rows) {
            Ok(patch) => {
                self.apply_format_patch(target, patch, tx);
                let after = self.active_doc().map(|d| d.editor().content_revision());
                if after != Some(before) {
                    log("applied", None);
                } else {
                    let reason = self.formatting.notice.filter(|(owner, _)| *owner == target.id)
                        .map(|(_, n)| crate::op_log::notice_code(n)).unwrap_or("editor_refused");
                    log("rejected", Some(reason));
                }
            }
            Err(error) => {
                self.insert_notice(target.id, error, tx);
                log("rejected", Some(match error {
                    insert::Error::Context => "context",
                    insert::Error::TooLarge => "too_large",
                    _ => "unsupported",
                }));
            }
        }
        if self.active_doc().is_some_and(|d| d.mode == Mode::Live) {
            self.enter_inserted_live_table_cell(tx);
            let pending = self.active_doc().is_some_and(|d| d.live.as_ref().is_some_and(|l| l.pending.is_some() || l.pending_cell.is_some()));
            app_log::log(if pending { Level::Warn } else { Level::Info }, "table_grid", "live_state", &[
                ("pending", V::Flag(pending)),
            ]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_starts_at_ten_and_expands_past_the_hovered_edge_up_to_limit() {
        let full = (TABLE_GRID_LIMIT, TABLE_GRID_LIMIT);
        assert_eq!(grid_size(None, full), (10, 10));
        assert_eq!(grid_size(Some((1, 1)), full), (10, 10));
        assert_eq!(grid_size(Some((9, 4)), full), (10, 10));
        assert_eq!(grid_size(Some((10, 10)), full), (11, 11));
        assert_eq!(grid_size(Some((11, 12)), full), (12, 13));
        assert_eq!(grid_size(Some((13, 6)), full), (14, 10));
        assert_eq!(grid_size(Some((19, 20)), full), (20, 20));
        assert_eq!(grid_size(Some((20, 20)), full), (20, 20));
        // Moving inward shrinks back toward the base.
        assert_eq!(grid_size(Some((12, 12)), full), (13, 13));
        assert_eq!(grid_size(Some((5, 12)), full), (10, 13));
        assert_eq!(grid_size(Some((3, 2)), full), (10, 10));
    }

    #[test]
    fn live_edit_grid_stops_at_the_native_column_limit() {
        let live = (16, 20);
        assert_eq!(grid_size(None, live), (10, 10));
        assert_eq!(grid_size(Some((15, 2)), live), (16, 10));
        assert_eq!(grid_size(Some((16, 2)), live), (16, 10));
        assert_eq!(grid_size(Some((16, 20)), live), (16, 20));
        assert_eq!(grid_size(Some((3, 19)), live), (10, 20));
        assert_eq!(grid_extent(20, 16), 16);
        assert_eq!(grid_size(None, (0, 0)), (0, 0));
    }

    #[test]
    fn pointer_points_map_to_cells_inside_the_visible_grid() {
        let pitch = 22.;
        assert_eq!(cell_at(0., 0., pitch, (10, 10)), Some((1, 1)));
        assert_eq!(cell_at(21.9, 43.9, pitch, (10, 10)), Some((1, 2)));
        assert_eq!(cell_at(22. * 5. + 3., 22. * 3. + 1., pitch, (10, 10)), Some((6, 4)));
        assert_eq!(cell_at(22. * 10., 5., pitch, (10, 10)), None);
        assert_eq!(cell_at(22. * 10. + 1., 5., pitch, (11, 10)), Some((11, 1)));
        assert_eq!(cell_at(-1., 5., pitch, (10, 10)), None);
        assert_eq!(cell_at(f32::NAN, 5., pitch, (10, 10)), None);
        assert_eq!(dimension_label(6, 4), "6 x 4");
    }
}
