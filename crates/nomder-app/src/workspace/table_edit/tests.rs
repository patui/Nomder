use super::*;
use crate::menu_tests::{Fixture, runtime, settle};
use rune::{Key, KeyEvent, Mods, Runtime};

const TABLE: &str = "| A | B |\r\n| :--- | ---: |\r\n| first | 中文 |\r\n| second | `x\\|y` |";
const MOVED: &str = "| A | B |\r\n| :--- | ---: |\r\n| second | `x\\|y` |\r\n| first | 中文 |";
const WITHOUT_SECOND: &str = "| A |\r\n| :--- |\r\n| first |\r\n| second |";

fn locate(rt: &mut Runtime<State>, anchor: usize, focus: usize) {
    rt.update(|s, tx| {
        s.active_doc_mut().unwrap().editor_mut().set_selection(anchor, focus);
        tx.focus("input", false);
    });
    settle(rt);
}

fn keys(rt: &mut Runtime<State>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    settle(rt);
}

/// The "Table ▾" entry and its Shift+F10 shortcut are hidden for now (#42).
/// Tests of the underlying table actions open the same menu through its state owner.
fn open_table_menu(rt: &mut Runtime<State>) {
    assert!(rt.find("table-actions-trigger").is_none(), "hidden Table entry is rendered");
    rt.update(|s, tx| {
        let id = s.active_id().unwrap();
        s.toggle_table_menu(id, tx);
    });
    settle(rt);
}

fn table_menu_command(rt: &mut Runtime<State>, command: Command) {
    rt.update(|s, tx| {
        let serial = s.table_menu().expect("table menu open").serial;
        s.table_command(serial, command, tx);
    });
    settle(rt);
}

fn menu_command(key: &str) -> Command {
    match key {
        "table-append-row" => Command::AppendRow,
        "table-row-above" => Command::RowAbove,
        "table-row-below" => Command::RowBelow,
        "table-move-row-up" => Command::RowUp,
        "table-move-row-down" => Command::RowDown,
        "table-delete-row" => Command::DeleteRow,
        "table-column-left" => Command::ColumnLeft,
        "table-column-right" => Command::ColumnRight,
        "table-move-column-left" => Command::MoveLeft,
        "table-move-column-right" => Command::MoveRight,
        "table-align-default" => Command::Align(nomder_core::table_edit::Alignment::Default),
        "table-align-left" => Command::Align(nomder_core::table_edit::Alignment::Left),
        "table-align-center" => Command::Align(nomder_core::table_edit::Alignment::Center),
        "table-align-right" => Command::Align(nomder_core::table_edit::Alignment::Right),
        other => panic!("unknown table menu key {other}"),
    }
}

#[test]
fn native_source_menu_moves_a_real_row_and_undo_restores_reversed_selection() {
    let f = Fixture::new();
    let path = f.file("native-source-table.md", &format!("\u{feff}{TABLE}"));
    let mut rt = runtime(&[path.clone()]);
    rt.click("mode-split");
    settle(&mut rt);
    let start = TABLE.find("second").unwrap();
    locate(&mut rt, start + 3, start);
    keys(&mut rt, Key::Function(10), Mods::SHIFT);
    assert!(rt.state.table_menu().is_none(), "Shift+F10 opened the hidden Table menu");
    open_table_menu(&mut rt);
    assert!(rt.state.table_menu().is_some(), "source menu state did not open");
    table_menu_command(&mut rt, Command::RowUp);
    assert_eq!(rt.state.active_doc().unwrap().editor().text, MOVED);
    assert_eq!(std::fs::read(&path).unwrap(), format!("\u{feff}{TABLE}").as_bytes());
    keys(&mut rt, Key::Text("z".into()), Mods::CMD.union(Mods::CTRL));
    let original = rt.state.active_doc().unwrap().editor();
    assert_eq!(original.text, TABLE);
    assert_eq!((original.anchor, original.focus), (start + 3, start));
    keys(&mut rt, Key::Text("z".into()), Mods::CMD.union(Mods::CTRL).union(Mods::SHIFT));
    let redo = rt.state.active_doc().unwrap().editor();
    assert_eq!(redo.text, MOVED);
    assert_eq!((redo.anchor, redo.focus), (MOVED.find("second").unwrap(), MOVED.find("second").unwrap()));
    assert!(rt.state.active_doc().unwrap().bom);
}

#[test]
fn removing_a_column_requires_a_current_explicit_confirmation() {
    let f = Fixture::new();
    let path = f.file("table-confirm.md", TABLE);
    let mut rt = runtime(&[path.clone()]);
    rt.click("mode-editor");
    settle(&mut rt);
    let at = TABLE.find('B').unwrap();
    locate(&mut rt, at, at);
    open_table_menu(&mut rt);
    table_menu_command(&mut rt, Command::DeleteColumn);
    assert!(rt.find("table-delete-confirm").is_some());
    assert_eq!(rt.state.active_doc().unwrap().editor().text, TABLE);
    rt.click("table-delete-cancel");
    settle(&mut rt);
    assert!(!rt.state.active_doc().unwrap().editor().has_history());
    assert_eq!(rt.state.active_doc().unwrap().editor().text, TABLE);
    open_table_menu(&mut rt);
    table_menu_command(&mut rt, Command::DeleteColumn);
    rt.click("table-delete-confirm");
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().editor().text, WITHOUT_SECOND);
    assert_eq!(std::fs::read_to_string(path).unwrap(), TABLE);
}

#[test]
fn old_menu_or_confirmation_cannot_edit_reselected_and_externally_changed_source() {
    let f = Fixture::new();
    let other = f.file("table-other.md", "Other file remains unchanged.");
    let path = f.file("table-stale.md", TABLE);
    let mut rt = runtime(&[other, path.clone()]);
    rt.click("mode-editor");
    settle(&mut rt);
    let initial = TABLE.find('B').unwrap();
    locate(&mut rt, initial, initial);
    rt.update(|s, tx| {
        let owner = s.active_id().unwrap();
        let neighbor = s.docs.iter().find(|d| d.id != owner && d.path.is_some()).unwrap().id;
        s.toggle_table_menu(owner, tx);
        let serial = s.table_menu().unwrap().serial;
        assert!(s.activate_tab(neighbor));
        assert!(s.activate_tab(owner));
        s.table_command(serial, Command::AppendRow, tx);
        assert_eq!(s.active_doc().unwrap().editor().text, TABLE);
        s.toggle_table_menu(owner, tx);
        let serial = s.table_menu().unwrap().serial;
        s.table_command(serial, Command::DeleteColumn, tx);
        assert!(s.table_confirmation().is_some());
        std::fs::write(&path, TABLE.replace("first", "other")).unwrap();
        s.active_doc_mut().unwrap().disk_changed = true;
        s.finish_table_delete(serial, true, tx);
        assert_eq!(s.active_doc().unwrap().editor().text, TABLE);
    });
    assert_eq!(std::fs::read_to_string(path).unwrap(), TABLE.replace("first", "other"));
    assert!(!rt.state.active_doc().unwrap().editor().has_history());
}

#[test]
fn hidden_cells_cross_cell_selection_and_preview_are_not_write_targets() {
    let f = Fixture::new();
    let hidden = TABLE.replace("| first | 中文 |", "| first | 中文 | hidden witness |");
    let path = f.file("hidden-cells.md", &hidden);
    let mut rt = runtime(&[path]);
    assert!(rt.find("table-actions-trigger").is_none());
    rt.click("mode-split");
    settle(&mut rt);
    let at = hidden.find('B').unwrap();
    locate(&mut rt, at, at);
    assert!(rt.find("table-actions-trigger").is_none());
    rt.update(|s, tx| {
        let id = s.active_id().unwrap();
        s.toggle_table_menu(id, tx);
    });
    settle(&mut rt);
    assert!(rt.state.table_menu().is_none());
    assert_eq!(rt.state.active_doc().unwrap().editor().text, hidden);

    let proof = raw(TABLE, at, None).expect("actual Kit raw proof");
    assert_eq!(source_cell(&proof, [at, TABLE.find("---:").unwrap()]), None);
    assert_eq!(source_cell(&proof, [at, TABLE.find('A').unwrap()]), None);
    assert_eq!(source_cell(&proof, [at, at]), Some((Row::Header, 1)));
}

#[test]
fn every_enabled_table_menu_route_is_one_reversible_source_edit() {
    const SWAPPED_COLS: &str = "| B | A |\r\n| ---: | :--- |\r\n| 中文 | first |\r\n| `x\\|y` | second |";
    const INSERT_COL_NEAR_B: &str = "| A | | B |\r\n| :--- | --- | ---: |\r\n| first | | 中文 |\r\n| second | | `x\\|y` |";
    const APPEND_COL: &str = "| A | B | |\r\n| :--- | ---: | --- |\r\n| first | 中文 | |\r\n| second | `x\\|y` | |";
    let cases = [
        ("table-append-row", "A", format!("{TABLE}\r\n| | |")),
        ("table-row-above", "first", TABLE.replace("| first |", "| | |\r\n| first |")),
        ("table-row-below", "first", TABLE.replace("| second |", "| | |\r\n| second |")),
        ("table-move-row-up", "second", MOVED.to_owned()),
        ("table-move-row-down", "first", MOVED.to_owned()),
        ("table-delete-row", "first", TABLE.replace("| first | 中文 |\r\n", "")),
        ("table-column-left", "B", INSERT_COL_NEAR_B.to_owned()),
        ("table-column-right", "B", APPEND_COL.to_owned()),
        ("table-move-column-left", "B", SWAPPED_COLS.to_owned()),
        ("table-move-column-right", "A", SWAPPED_COLS.to_owned()),
        ("table-align-default", "A", TABLE.replace(":---", "---")),
        ("table-align-left", "B", TABLE.replace("---:", ":---")),
        ("table-align-center", "A", TABLE.replace(":---", ":---:")),
        ("table-align-right", "A", TABLE.replace(":---", "---:")),
    ];
    for (key, witness, expected) in cases {
        let f = Fixture::new();
        let path = f.file("menu-action.md", TABLE);
        let mut rt = runtime(&[path.clone()]);
        rt.click("mode-editor");
        settle(&mut rt);
        let at = TABLE.find(witness).expect("unique cell");
        locate(&mut rt, at, at);
        open_table_menu(&mut rt);
        assert!(rt.state.table_menu().is_some(), "table menu did not open for {key}");
        table_menu_command(&mut rt, menu_command(key));
        assert_eq!(rt.state.active_doc().unwrap().editor().text, expected, "{key}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), TABLE, "{key} wrote disk");
        keys(&mut rt, Key::Text("z".into()), Mods::CMD.union(Mods::CTRL));
        let original = rt.state.active_doc().unwrap().editor();
        assert_eq!(original.text, TABLE, "{key} was not one undo");
        assert_eq!((original.anchor, original.focus), (at, at), "{key} caret");
        keys(&mut rt, Key::Text("z".into()), Mods::CMD.union(Mods::CTRL).union(Mods::SHIFT));
        assert_eq!(rt.state.active_doc().unwrap().editor().text, expected, "{key} redo");
    }
}

#[test]
fn table_actions_refuse_extra_carets_and_live_ime_without_rewriting_source() {
    let f = Fixture::new();
    let path = f.file("table-ime.md", TABLE);
    let mut rt = runtime(&[path.clone()]);
    rt.click("mode-editor");
    settle(&mut rt);
    let original = TABLE.find("first").unwrap();
    locate(&mut rt, original, original);
    rt.update(|s, tx| {
        let id = s.active_id().unwrap();
        let edit = s.active_doc_mut().unwrap().editor_mut();
        assert!(edit.add_caret(TABLE.find("second").unwrap()));
        assert!(edit.has_extra_carets());
        s.toggle_table_menu(id, tx);
        assert!(s.table_menu().is_none());
        let edit = s.active_doc_mut().unwrap().editor_mut();
        assert_eq!(edit.text, TABLE);
        assert!(edit.has_extra_carets());
        edit.clear_extra_carets();
        edit.set_caret(original);
        edit.ime(&rune::Ime::Preedit("かな".into(), None, Vec::new()));
        assert!(edit.is_composing());
        s.toggle_table_menu(id, tx);
        assert!(s.table_menu().is_none());
        let edit = s.active_doc().unwrap().editor();
        assert_eq!(edit.text, TABLE);
        assert!(edit.is_composing());
        assert!(!edit.has_history());
    });
    assert_eq!(std::fs::read_to_string(path).unwrap(), TABLE);
}
