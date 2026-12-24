//! Source table menu. The preview stays selectable and has no mutating cell widget.
use super::control;
use crate::workspace::{State, table_edit::Command};
use nomder_core::table_edit::Alignment;
use rune::{El, Key, KeyEvent, Tx, row, text};
use rune_kit::{Dialog, Kit, Menu, MenuItem, Placement};

const ROWS: [(&str, &str, Command); 6] = [
    ("table-append-row", "Add row", Command::AppendRow),
    ("table-row-above", "Insert row above", Command::RowAbove),
    ("table-row-below", "Insert row below", Command::RowBelow),
    ("table-move-row-up", "Move row up", Command::RowUp),
    ("table-move-row-down", "Move row down", Command::RowDown),
    ("table-delete-row", "Delete row", Command::DeleteRow),
];
const COLUMNS: [(&str, &str, Command); 5] = [
    ("table-column-left", "Insert column left", Command::ColumnLeft),
    ("table-column-right", "Insert column right", Command::ColumnRight),
    ("table-move-column-left", "Move column left", Command::MoveLeft),
    ("table-move-column-right", "Move column right", Command::MoveRight),
    ("table-delete-column", "Delete column…", Command::DeleteColumn),
];
const ALIGN: [(&str, &str, Command); 4] = [
    ("table-align-default", "Alignment: default", Command::Align(Alignment::Default)),
    ("table-align-left", "Align left", Command::Align(Alignment::Left)),
    ("table-align-center", "Align center", Command::Align(Alignment::Center)),
    ("table-align-right", "Align right", Command::Align(Alignment::Right)),
];

pub(super) fn source_key(s: &mut State, id: u64, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.key != Key::Function(10) || !ev.mods.shift || ev.mods.ctrl || ev.mods.alt || ev.mods.cmd || ev.mods.logo {
        return false;
    }
    if s.active_doc().is_some_and(|d| d.editor().is_composing()) {
        return false;
    }
    // While the "Table ▾" entry is hidden (#42), Shift+F10 must not open an unanchored menu.
    if !super::SHOW_MORE_AND_TABLE_ENTRIES {
        return false;
    }
    s.toggle_table_menu(id, tx);
    if s.table_menu().is_some() {
        tx.focus("table-append-row", true);
    }
    true
}

pub(super) fn menu(s: &State, k: &Kit, id: u64, overlays: &mut Vec<El>) -> El {
    let trigger = control(k, "table-actions-trigger", "Table ▾", "Table actions", s.can_format_source(),
        move |s, tx| s.toggle_table_menu(id, tx)).preserve_focus_on_press(true);
    let opened = s.table_menu();
    let serial = opened.map(|m| m.serial);
    let mut menu = Menu::new("source-table-actions").trigger(trigger).label("Table actions")
        .placement(Placement::BottomStart).gutter(4.).min_width(192.)
        .focus_return("input").open(serial.is_some())
        .on_close(move |s: &mut State| {
            if let Some(serial) = serial { s.close_table_menu(serial); }
        });
    for group in [&ROWS[..], &COLUMNS[..], &ALIGN[..]] {
        if group[0].0 != ROWS[0].0 { menu = menu.separator(); }
        for &(key, label, command) in group {
            let enabled = opened.and_then(|m| m.action(command)).is_some();
            menu = menu.item(MenuItem::new(label).key(key).aria_disabled(!enabled)
                .danger(matches!(command, Command::DeleteRow | Command::DeleteColumn))
                .close_on_select(false)
                .on_select_tx(move |s: &mut State, tx| {
                    if let Some(serial) = serial && enabled { s.table_command(serial, command, tx); }
                }));
        }
    }
    menu.build(k, overlays)
}

pub(super) fn confirm(s: &State, k: &Kit, overlays: &mut Vec<El>) {
    let Some(pending) = s.table_confirmation() else { return };
    let serial = pending.serial();
    let note = format!(
        "Remove column {} from the header and every row? {} body cells in this column contain text. You can undo this.",
        pending.column + 1, pending.nonempty,
    );
    let cancel = control(k, "table-delete-cancel", "Cancel", "Cancel", true,
        move |s, tx| s.finish_table_delete(serial, false, tx));
    let remove = control(k, "table-delete-confirm", "Delete column", "Delete column", true,
        move |s, tx| s.finish_table_delete(serial, true, tx));
    Dialog::new("table-delete-dialog", "Delete table column?")
        .width(384.).fit().body_padded(true).body_scrollable(true).open(true)
        .focus_return("input")
        .on_close_tx(move |s: &mut State, tx| s.finish_table_delete(serial, false, tx))
        .child(text(note).font(k.ty.body).color(k.c.text_base))
        .footer(row().gap(6.).child(cancel).child(remove))
        .build(k, overlays);
}
