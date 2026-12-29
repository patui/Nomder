//! Regression tests for #253: Live Edit table cells keep one text cursor.
use crate::menu_tests::{Fixture, runtime, settle};
use crate::workspace::Mode;
use rune::{Cursor, Key, KeyEvent, Runtime};
use std::{collections::HashSet, fs, path::Path};

const TABLE: &str = "Intro paragraph\n\n| Alpha | Beta |\n| --- | --- |\n| one | two |\n| three | four |\n\nOutro paragraph\n";

fn live(name: &str) -> (Fixture, std::path::PathBuf, Runtime<crate::workspace::State>) {
    let f = Fixture::new();
    let p = f.file(name, TABLE);
    let mut rt = runtime(std::slice::from_ref(&p));
    rt.click("mode-live");
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Live);
    (f, p, rt)
}

fn table_start(rt: &Runtime<crate::workspace::State>) -> usize {
    rt.state.active_doc().unwrap().live.as_ref().unwrap().view.tables[0].source.start
}

fn cell(start: usize, row: usize, column: usize) -> String {
    format!("live-table-cell-{start}-{row}-{column}")
}

fn hover_cursor(rt: &mut Runtime<crate::workspace::State>, key: &str) -> Cursor {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key} must be visible"));
    rt.pointer_move(x, y);
    rt.frame(1.0 / 60.0);
    rt.cursor()
}

fn watch_reload(rt: &mut Runtime<crate::workspace::State>, path: &Path) {
    let canon = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    rt.update(|s, _| { s.refresh_watched(&HashSet::from([canon])); });
    for _ in 0..6 {
        settle(rt);
        rt.update(|s, tx| { s.poll_reload_restore(tx); });
    }
    settle(rt);
}

#[test]
fn live_table_cells_keep_text_cursor_across_inactive_and_active_cells() {
    let (_f, _p, mut rt) = live("cursor253.md");
    let start = table_start(&rt);
    // Activate the header cell (0,0) so the grid mixes one active editor and inactive cells.
    rt.click(&cell(start, 0, 0));
    settle(&mut rt);
    assert!(rt.state.active_doc().unwrap().live.as_ref().unwrap().cell.is_some(), "cell editor active");
    let active = format!("{}-input", cell(start, 0, 0));
    let mut seen = Vec::new();
    for key in [active.clone(), cell(start, 0, 1), cell(start, 1, 0), cell(start, 1, 1), cell(start, 2, 0), cell(start, 2, 1)] {
        let c = hover_cursor(&mut rt, &key);
        seen.push((key, c));
    }
    for (key, c) in &seen {
        assert_eq!(*c, Cursor::Text, "hovering {key} must show the text cursor, saw {c:?}");
    }
}

#[test]
fn live_table_inactive_cells_use_text_cursor_before_any_cell_is_active() {
    let (_f, _p, mut rt) = live("cursor253b.md");
    let start = table_start(&rt);
    for row in 0..3 {
        for column in 0..2 {
            let key = cell(start, row, column);
            let c = hover_cursor(&mut rt, &key);
            assert_eq!(c, Cursor::Text, "inactive {key} must show the text cursor, saw {c:?}");
        }
    }
}

#[test]
fn live_table_cells_do_not_imply_editing_while_disk_conflict_blocks_edits() {
    let (_f, p, mut rt) = live("cursor253c.md");
    let start = table_start(&rt);
    rt.click(&cell(start, 1, 0));
    settle(&mut rt);
    rt.key(KeyEvent::from(Key::End));
    rt.key(KeyEvent::from(Key::Text("X".into())));
    settle(&mut rt);
    assert!(rt.state.active_doc().unwrap().dirty(), "local cell edit must dirty the buffer");
    fs::write(&p, format!("External\n\n{TABLE}")).unwrap();
    watch_reload(&mut rt, &p);
    assert!(rt.state.active_doc().unwrap().disk_changed, "dirty buffer must record the disk conflict");
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Live);
    let start = table_start(&rt);
    for row in 0..3 {
        for column in 0..2 {
            for key in [cell(start, row, column), format!("{}-input", cell(start, row, column))] {
                if rt.find(&key).is_none() {
                    continue;
                }
                let c = hover_cursor(&mut rt, &key);
                assert_eq!(c, Cursor::Default, "blocked {key} must show the plain arrow, saw {c:?}");
            }
        }
    }
}

#[test]
fn live_table_cells_do_not_imply_editing_while_cell_ime_composition_guards_live_edit() {
    let (_f, _p, mut rt) = live("cursor253d.md");
    let start = table_start(&rt);
    rt.click(&cell(start, 1, 0));
    settle(&mut rt);
    assert!(rt.state.active_doc().unwrap().live.as_ref().unwrap().cell.is_some(), "cell editor active");
    rt.ime(rune::Ime::Preedit("候选".into(), None, Vec::new()));
    settle(&mut rt);
    let l = rt.state.active_doc().unwrap().live.as_ref().unwrap();
    assert!(l.guarded_for_ui(), "cell IME composition must guard Live Edit");
    for row in 0..3 {
        for column in 0..2 {
            for key in [cell(start, row, column), format!("{}-input", cell(start, row, column))] {
                if rt.find(&key).is_none() {
                    continue;
                }
                let c = hover_cursor(&mut rt, &key);
                assert_eq!(c, Cursor::Default, "guarded {key} must show the plain arrow, saw {c:?}");
            }
        }
    }
    rt.ime(rune::Ime::Commit("候".into()));
    settle(&mut rt);
    assert!(!rt.state.active_doc().unwrap().live.as_ref().unwrap().guarded_for_ui());
    let c = hover_cursor(&mut rt, &cell(start, 2, 1));
    assert_eq!(c, Cursor::Text, "after composition ends, inactive cells show the text cursor again, saw {c:?}");
}
