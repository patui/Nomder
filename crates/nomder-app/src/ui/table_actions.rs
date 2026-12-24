//! Shared immutable Source and Live table command presentation descriptors.
use crate::workspace::table_edit::Command;
use nomder_core::table_edit::Alignment;
pub(crate) const ROWS: [(&str, &str, Command); 6] = [
    ("table-append-row", "Add row", Command::AppendRow),
    ("table-row-above", "Insert row above", Command::RowAbove),
    ("table-row-below", "Insert row below", Command::RowBelow),
    ("table-move-row-up", "Move row up", Command::RowUp),
    ("table-move-row-down", "Move row down", Command::RowDown),
    ("table-delete-row", "Delete row", Command::DeleteRow),
];
pub(crate) const COLUMNS: [(&str, &str, Command); 5] = [
    (
        "table-column-left",
        "Insert column left",
        Command::ColumnLeft,
    ),
    (
        "table-column-right",
        "Insert column right",
        Command::ColumnRight,
    ),
    (
        "table-move-column-left",
        "Move column left",
        Command::MoveLeft,
    ),
    (
        "table-move-column-right",
        "Move column right",
        Command::MoveRight,
    ),
    (
        "table-delete-column",
        "Delete column…",
        Command::DeleteColumn,
    ),
];
pub(crate) const ALIGN: [(&str, &str, Command); 4] = [
    (
        "table-align-default",
        "Alignment: default",
        Command::Align(Alignment::Default),
    ),
    (
        "table-align-left",
        "Align left",
        Command::Align(Alignment::Left),
    ),
    (
        "table-align-center",
        "Align center",
        Command::Align(Alignment::Center),
    ),
    (
        "table-align-right",
        "Align right",
        Command::Align(Alignment::Right),
    ),
];
