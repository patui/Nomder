//! Interactive table grid picker popover anchored below the toolbar Table button (#127).
use super::control_with_icon;
use crate::workspace::{State, formatting::{editor_commands::Spec, table_grid::{self, DismissReason}}};
use rune::{Cursor, El, Tx, col, el, row, text};
use rune_kit::{Kit, Placement, Popover};

/// Cell square and gap, in layout points.
const CELL: f32 = 18.;
const GAP: f32 = 4.;
const PITCH: f32 = CELL + GAP;

pub(super) fn trigger(k: &Kit, spec: Spec, enabled: bool, id: u64, s: &State, overlays: &mut Vec<El>) -> El {
    let opened = s.table_grid_picker().map(|p| p.serial);
    let button = control_with_icon(k, format!("format-{}", spec.key), spec.caption, spec.label, enabled,
        Some(&super::icons::TABLE), move |s, tx| s.toggle_table_grid(id, tx)).preserve_focus_on_press(true);
    let mut popover = Popover::new("table-grid-picker").trigger(button).label("Insert table")
        .placement(Placement::BottomStart).gutter(4.).padding(10.)
        .min_width(0.).max_width(720.)
        .focus_return(false).close_on_escape(false).non_blocking_dismiss(true).open(opened.is_some())
        // Escape is handled by the focused editor (the popover never takes focus),
        // so every popover-initiated close is an outside press.
        .on_close(move |s: &mut State| {
            if let Some(serial) = opened { s.close_table_grid_from_popover(serial, DismissReason::OutsideClick); }
        });
    if let (Some(serial), Some(picker)) = (opened, s.table_grid_picker()) {
        popover = popover.child(grid(k, serial, picker.hover, s.table_grid_limits()));
    }
    popover.build(k, overlays)
}

fn grid(k: &Kit, serial: u64, hover: Option<(usize, usize)>, limit: (usize, usize)) -> El {
    let (cols, rows) = table_grid::grid_size(hover, limit);
    let accent = k.c.bg_accent;
    let idle_border = k.c.border_base;
    let idle_fill = k.c.layer_02;
    let mut body = col().key("table-grid").gap(GAP)
        .on_pointer_move_local(move |s: &mut State, p, _tx: &mut Tx| {
            // Gaps between cells belong to the nearest preceding cell.
            let cell = table_grid::cell_at(p.x, p.y, PITCH, (cols, rows));
            s.hover_table_grid(serial, cell);
        })
        .on_hover_change(move |s: &mut State, inside, _tx| {
            if !inside { s.hover_table_grid(serial, None); }
        });
    for r in 1..=rows {
        let mut line = row().key(format!("table-grid-row-{r}")).gap(GAP);
        for c in 1..=cols {
            let highlighted = hover.is_some_and(|(hc, hr)| c <= hc && r <= hr);
            let chosen = hover == Some((c, r));
            let fill = if highlighted { accent } else { idle_fill };
            let border = if highlighted { accent } else { idle_border };
            let mut cell = el().key(format!("table-grid-cell-{c}-{r}"))
                .size(CELL, CELL).radius(3.).fill(fill).border(1., border)
                .cursor(Cursor::Pointer)
                .role("button").label(table_grid::dimension_label(c, r))
                .on_hover(move |s: &mut State| s.hover_table_grid(serial, Some((c, r))))
                .on_press(move |s: &mut State, tx: &mut Tx| s.confirm_table_grid(serial, c, r, tx));
            if chosen {
                cell = cell.border(2., k.c.text_strong);
            }
            line = line.child(cell);
        }
        body = body.child(line);
    }
    let label = hover.map(|(c, r)| table_grid::dimension_label(c, r)).unwrap_or_else(|| "Insert table".into());
    col().key("table-grid-picker-body").gap(8.).items_center()
        .child(body)
        .child(text(label).key("table-grid-label").role("status").label("Table size")
            .font(k.ty.small).color(k.c.text_base))
}
