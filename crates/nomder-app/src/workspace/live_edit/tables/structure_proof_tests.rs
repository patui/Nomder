use super::*;
use crate::{
    menu_tests::{runtime, settle},
    workspace::table_edit::Command,
};
use nomder_core::table_edit::{Action, Alignment};
use std::path::PathBuf;

const H: &str = "| A | B |\r\n";
const D: &str = "| :--- | ---: |\r\n";
const R1: &str = "| Same | 中文 |\r\n";
const R2: &str = "| Same | Tail |\r\n";
const EMPTY: &str = "| | |\r\n";
fn p(raw: &str) -> Projection {
    Projection::parse_with_tables(raw, resolve).unwrap()
}
fn addr(view: &Projection, t: usize, row: Row, col: usize) -> CellAddress {
    CellAddress {
        table_start: view.tables[t].source.start,
        row,
        column: col,
    }
}
fn verify(raw: &str, row: Row, col: usize, action: Action, want: &str, after: (Row, usize)) {
    let view = p(raw);
    assert_eq!(view.tables.len(), 1, "fixture: {raw:?}");
    let a = addr(&view, 0, row, col);
    let lens = view.cell_lens(a).unwrap();
    let before = (lens.window.end, lens.window.start);
    assert!(view.table_action_available(a, action));
    let ch = view
        .plan_table_action(raw, a, before, action, true)
        .unwrap_or_else(|e| panic!("{action:?}: {raw:?} => {want:?}: {e:?}"))
        .unwrap();
    assert_eq!(ch.candidate, want, "{action:?}");
    assert_eq!(ch.source_before, before);
    assert_eq!((ch.lens.address.row, ch.lens.address.column), after);
    assert_eq!(
        ch.next
            .cell_selection(want, &ch.lens, ch.local_after)
            .unwrap(),
        ch.source_after
    );
    assert_eq!(
        ch.next.cell_lens_at(want, ch.source_after).unwrap(),
        ch.lens
    );
}
#[test]
fn all_regular_row_commands_exact_and_directed() {
    let raw = format!("{H}{D}{R1}{R2}");
    verify(
        &raw,
        Row::Body(0),
        1,
        Action::InsertRow(2),
        &format!("{H}{D}{R1}{R2}{EMPTY}"),
        (Row::Body(2), 0),
    );
    verify(
        &raw,
        Row::Body(1),
        0,
        Action::InsertRow(1),
        &format!("{H}{D}{R1}{EMPTY}{R2}"),
        (Row::Body(1), 0),
    );
    verify(
        &raw,
        Row::Header,
        0,
        Action::InsertRow(0),
        &format!("{H}{D}{EMPTY}{R1}{R2}"),
        (Row::Body(0), 0),
    );
    verify(
        &raw,
        Row::Body(0),
        1,
        Action::DeleteRow(0),
        &format!("{H}{D}{R2}"),
        (Row::Body(0), 0),
    );
    verify(
        &raw,
        Row::Body(0),
        1,
        Action::MoveRow {
            from: 0,
            to: 1,
            column: 1,
        },
        &format!("{H}{D}{R2}{R1}"),
        (Row::Body(1), 1),
    );
    verify(
        &raw,
        Row::Body(1),
        1,
        Action::MoveRow {
            from: 1,
            to: 0,
            column: 1,
        },
        &format!("{H}{D}{R2}{R1}"),
        (Row::Body(0), 1),
    );
}
#[test]
fn all_regular_column_commands_exact_cells_and_alignment() {
    let raw = format!("{H}{D}{R1}{R2}");
    verify(
        &raw,
        Row::Body(0),
        1,
        Action::InsertColumn {
            at: 1,
            active: Row::Body(0),
        },
        "| A | | B |\r\n| :--- | --- | ---: |\r\n| Same | | 中文 |\r\n| Same | | Tail |\r\n",
        (Row::Body(0), 1),
    );
    verify(
        &raw,
        Row::Header,
        1,
        Action::InsertColumn {
            at: 2,
            active: Row::Header,
        },
        "| A | B | |\r\n| :--- | ---: | --- |\r\n| Same | 中文 | |\r\n| Same | Tail | |\r\n",
        (Row::Header, 2),
    );
    verify(
        &raw,
        Row::Body(1),
        0,
        Action::DeleteColumn {
            column: 0,
            active: Row::Body(1),
        },
        "| B |\r\n| ---: |\r\n| 中文 |\r\n| Tail |\r\n",
        (Row::Body(1), 0),
    );
    verify(
        &raw,
        Row::Header,
        1,
        Action::DeleteColumn {
            column: 1,
            active: Row::Header,
        },
        "| A |\r\n| :--- |\r\n| Same |\r\n| Same |\r\n",
        (Row::Header, 0),
    );
    let swapped = "| B | A |\r\n| ---: | :--- |\r\n| 中文 | Same |\r\n| Tail | Same |\r\n";
    verify(
        &raw,
        Row::Body(0),
        1,
        Action::MoveColumn {
            from: 1,
            to: 0,
            active: Row::Body(0),
        },
        swapped,
        (Row::Body(0), 0),
    );
    verify(
        &raw,
        Row::Body(1),
        0,
        Action::MoveColumn {
            from: 0,
            to: 1,
            active: Row::Body(1),
        },
        swapped,
        (Row::Body(1), 1),
    );
}
#[test]
fn alignment_changes_only_existing_delimiter_colon_bytes() {
    // Exact authored dash count and spaces, new colons only.
    let raw = "| A | B |\r\n|  ----  | ---: |\r\n| 中文 | Tail |\r\n";
    for (to, spelling) in [
        (Alignment::Left, ":----"),
        (Alignment::Center, ":----:"),
        (Alignment::Right, "----:"),
    ] {
        let wanted = raw.replace("  ----  ", &format!("  {spelling}  "));
        verify(
            raw,
            Row::Body(0),
            0,
            Action::Align {
                column: 0,
                to,
                active: Row::Body(0),
            },
            &wanted,
            (Row::Body(0), 0),
        );
    }
    verify(
        raw,
        Row::Header,
        1,
        Action::Align {
            column: 1,
            to: Alignment::Default,
            active: Row::Header,
        },
        &raw.replace("---:", "---"),
        (Row::Header, 1),
    );
}
#[test]
fn parser_unproved_tab_delimiter_is_not_promoted_by_structure_actions() {
    let raw = "| A | B |\r\n| \t----\t | ---: |\r\n| 中文 | Tail |\r\n";
    let view = p(raw);
    assert!(view.tables.is_empty());
    let target = CellAddress {
        table_start: 0,
        row: Row::Header,
        column: 0,
    };
    let action = Action::InsertRow(0);
    assert!(!view.table_action_available(target, action));
    assert!(
        view.plan_table_action(raw, target, (0, 0), action, false)
            .is_err()
    );
}

#[test]
fn header_only_nonterminated_eof_round_trip_and_single_column() {
    let raw = "| A |\r\n| --- |";
    verify(
        raw,
        Row::Header,
        0,
        Action::InsertRow(0),
        "| A |\r\n| --- |\r\n| |",
        (Row::Body(0), 0),
    );
    let expanded = "| A |\r\n| --- |\r\n| |";
    verify(
        expanded,
        Row::Body(0),
        0,
        Action::DeleteRow(0),
        raw,
        (Row::Header, 0),
    );
    verify(
        raw,
        Row::Header,
        0,
        Action::InsertColumn {
            at: 1,
            active: Row::Header,
        },
        "| A | |\r\n| --- | --- |",
        (Row::Header, 1),
    );
    let view = p(raw);
    let a = addr(&view, 0, Row::Header, 0);
    let delete = Action::DeleteColumn {
        column: 0,
        active: Row::Header,
    };
    assert!(
        !view.table_action_available(a, delete)
            && view
                .plan_table_action(raw, a, (2, 2), delete, false)
                .is_err()
    );
}
#[test]
fn mixed_line_endings_move_and_delete_keep_eof_and_neighbor_boundaries() {
    let raw = "| A | B |\r\n| --- | --- |\n| One | 中文 |\n| Two | Tail |\r\n";
    verify(
        raw,
        Row::Body(0),
        1,
        Action::MoveRow {
            from: 0,
            to: 1,
            column: 1,
        },
        "| A | B |\r\n| --- | --- |\n| Two | Tail |\n| One | 中文 |\r\n",
        (Row::Body(1), 1),
    );
    verify(
        raw,
        Row::Body(1),
        1,
        Action::DeleteRow(1),
        "| A | B |\r\n| --- | --- |\n| One | 中文 |\n",
        (Row::Body(0), 0),
    );
    let neighbor = "\r\n- [ ] Repeat\r\n+ [ ] Repeat\r\n\r\n~~~rust\r\nlet x=1;\r\n~~~\r\n\r\n**Bold** tail\r\n";
    let doc = format!("Before\r\n\r\n{raw}{neighbor}{H}{D}{R1}");
    let want = doc.replace("| Two | Tail |\r\n", "");
    let before = p(&doc);
    assert_eq!(before.tables.len(), 2);
    let a = addr(&before, 0, Row::Body(1), 1);
    let ch = before
        .plan_table_action(&doc, a, (4, 0), Action::DeleteRow(1), true)
        .unwrap()
        .unwrap();
    assert_eq!(ch.candidate, want);
    assert_eq!(ch.source_before, (4, 0));
    assert_eq!(
        ch.next.tables[1].source_snapshot(),
        before.tables[1].source_snapshot()
    );
    assert_eq!(ch.next.lines.len(), before.lines.len());
    for (a, b) in before.lines.iter().zip(&ch.next.lines) {
        assert_eq!(b.row + 1, a.row);
        assert_eq!(a.display_row, b.display_row);
    }
    assert_eq!(
        ch.next.code_blocks[0].source_row + 1,
        before.code_blocks[0].source_row
    );
    assert_eq!(
        ch.next.code_blocks[0].display_rows,
        before.code_blocks[0].display_rows
    );
}
#[test]
fn without_outer_pipes_preserve_existing_authored_trivia() {
    let raw = "A | B\n--- | ---\nC | D";
    verify(
        raw,
        Row::Header,
        0,
        Action::InsertColumn {
            at: 0,
            active: Row::Header,
        },
        "| |A | B\n| --- |--- | ---\n| |C | D",
        (Row::Header, 0),
    );
}
#[test]
fn duplicate_tables_target_only_and_non_target_canonical_selection() {
    let block = format!("{H}{D}{R1}{R2}");
    let raw = format!("{block}\r\n{block}\r\nTail");
    let v = p(&raw);
    assert_eq!(v.tables.len(), 2);
    // Current caret A in first table, explicit context target B in second.
    let a = v.cell_lens(addr(&v, 0, Row::Body(0), 1)).unwrap();
    let prior = (a.window.end, a.window.start);
    let b = addr(&v, 1, Row::Body(0), 1);
    let action = Action::MoveRow {
        from: 0,
        to: 1,
        column: 1,
    };
    let ch = v
        .plan_table_action(&raw, b, prior, action, true)
        .unwrap()
        .unwrap();
    assert_eq!(ch.candidate, format!("{block}\r\n{H}{D}{R2}{R1}\r\nTail"));
    assert_eq!(ch.source_before, prior);
    assert_eq!(ch.lens.address.table_start, b.table_start);
    assert_eq!(&ch.candidate[ch.lens.window.clone()], "中文");
    assert_eq!(
        ch.next.tables[0].source_snapshot(),
        v.tables[0].source_snapshot()
    );
}
#[test]
fn stale_cert_wrong_target_and_noop_never_authorize_structure() {
    let raw = format!("{H}{D}{R1}{R1}");
    let v = p(&raw);
    let a = addr(&v, 0, Row::Body(0), 1);
    let caret = v.cell_lens(a).unwrap().window.start;
    assert!(
        v.plan_table_action(
            &raw,
            a,
            (caret, caret),
            Action::MoveRow {
                from: 0,
                to: 1,
                column: 1
            },
            false
        )
        .unwrap()
        .is_none()
    );
    for wrong in [
        Action::DeleteRow(1),
        Action::DeleteColumn {
            column: 0,
            active: Row::Body(0),
        },
        Action::InsertColumn {
            at: 0,
            active: Row::Header,
        },
        Action::MoveRow {
            from: 1,
            to: 0,
            column: 1,
        },
        Action::MoveColumn {
            from: 1,
            to: 0,
            active: Row::Header,
        },
    ] {
        assert!(!v.table_action_available(a, wrong));
        assert!(
            v.plan_table_action(&raw, a, (caret, caret), wrong, false)
                .is_err()
        );
    }
    let newer = raw.replacen("Same", "Else", 1);
    assert_eq!(
        v.plan_table_action(&newer, a, (caret, caret), Action::DeleteRow(0), false)
            .unwrap_err(),
        Refusal::Stale
    );
    assert!(
        v.plan_table_action(&raw, a, (caret + 1, caret), Action::DeleteRow(0), false)
            .is_err()
    );
}
#[test]
fn global_native_budget_does_not_hide_other_table_with_no_visible_warning() {
    let header = format!("|{}|\n", vec![" H "; 16].join("|"));
    let delimiter = format!("|{}|\n", vec![" --- "; 16].join("|"));
    let body = format!("|{}|\n", vec![" x "; 16].join("|"));
    // 31*16=496 in first table, 16 in second, both certified.
    let raw = format!(
        "{header}{delimiter}{}\n{header}{delimiter}",
        body.repeat(30)
    );
    let v = p(&raw);
    assert_eq!(v.tables.len(), 2);
    assert_eq!(
        v.tables.iter().map(TableObject::cell_count).sum::<usize>(),
        512
    );
    let a = addr(&v, 0, Row::Header, 0);
    let b = addr(&v, 1, Row::Header, 0);
    for (t, act) in [
        (a, Action::InsertRow(0)),
        (b, Action::InsertRow(0)),
        (
            b,
            Action::InsertColumn {
                at: 0,
                active: Row::Header,
            },
        ),
    ] {
        assert!(!v.table_action_available(t, act));
        assert!(v.plan_table_action(&raw, t, (0, 0), act, false).is_err());
    }
}

fn fixture(name: &str, raw: &str) -> PathBuf {
    let temp = std::env::temp_dir().join(format!(
        "nomder-live-table-structure-{}-{}",
        std::process::id(),
        name
    ));
    std::fs::create_dir_all(&temp).unwrap();
    let path = temp.join("Actual.md");
    std::fs::write(&path, raw).unwrap();
    path
}
fn key(rt: &mut rune::Runtime<State>, key: Key, mods: rune::Mods) {
    rt.key(KeyEvent { key, mods });
    settle(rt);
}
fn edit_key(rt: &mut rune::Runtime<State>, c: char, shift: bool) {
    key(
        rt,
        Key::Command(c),
        rune::Mods {
            ctrl: !cfg!(target_os = "macos"),
            cmd: true,
            shift,
            ..Default::default()
        },
    )
}
#[test]
fn native_context_target_does_not_change_active_selection_then_undo_restores_it() {
    let raw = format!("Before\r\n\r\n{H}{D}{R1}{R2}\r\nAfter");
    let path = fixture("context", &raw);
    let mut rt = runtime(std::slice::from_ref(&path));
    rt.click("mode-live");
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    let a = addr(&d.live.as_ref().unwrap().view, 0, Row::Body(0), 1);
    let b = addr(&d.live.as_ref().unwrap().view, 0, Row::Body(1), 1);
    rt.click(&cell_key(a));
    settle(&mut rt);
    key(
        &mut rt,
        Key::End,
        rune::Mods {
            cmd: true,
            ctrl: !cfg!(target_os = "macos"),
            ..Default::default()
        },
    );
    key(
        &mut rt,
        Key::Home,
        rune::Mods {
            cmd: true,
            ctrl: !cfg!(target_os = "macos"),
            shift: true,
            ..Default::default()
        },
    );
    let d = rt.state.active_doc().unwrap();
    let old_child = CellTarget::bind(d).unwrap();
    let hit = CellHitTarget::bind(d, InputTarget::bind(d).unwrap(), b).unwrap();
    let old_outer = InputTarget::bind(d).unwrap();
    let before = (d.editor().anchor, d.editor().focus);
    let l = d.live.as_ref().unwrap();
    let old_selection = (
        l.cell.as_ref().unwrap().field.anchor,
        l.cell.as_ref().unwrap().field.focus,
    );
    assert_eq!(old_selection, (6, 0));
    rt.update(|s, tx| {
        s.open_live_table_actions(
            hit,
            TableActionAnchor::Pointer(rune::PointerPress { x: 200., y: 170. }),
            tx,
        )
    });
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    assert_eq!((d.editor().anchor, d.editor().focus), before);
    let serial = rt.state.live_table_menu().expect("actual menu").serial;
    assert_eq!(
        d.live.as_ref().unwrap().cell.as_ref().unwrap().lens.address,
        a
    );
    rt.update(|s, tx| s.live_table_command(serial, Command::RowUp, tx));
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    let wanted = format!("Before\r\n\r\n{H}{D}{R2}{R1}\r\nAfter");
    assert_eq!(d.editor().text, wanted);
    assert!(!old_outer.matches(d) && !old_child.matches(d) && !hit.matches(d));
    let cell = d.live.as_ref().unwrap().cell.as_ref().unwrap();
    assert_eq!(cell.lens.address.row, Row::Body(0));
    assert_eq!(cell.field.text, "Tail");
    assert_eq!(cell.field.range(), (0, 0));
    edit_key(&mut rt, 'z', false);
    let d = rt.state.active_doc().unwrap();
    assert_eq!(d.editor().text, raw);
    assert_eq!((d.editor().anchor, d.editor().focus), before);
    let c = d.live.as_ref().unwrap().cell.as_ref().unwrap();
    assert_eq!(c.lens.address, a);
    assert_eq!((c.field.anchor, c.field.focus), old_selection);
    edit_key(&mut rt, 'z', true);
    let d = rt.state.active_doc().unwrap();
    assert_eq!(d.editor().text, wanted);
    assert_eq!(
        d.live.as_ref().unwrap().cell.as_ref().unwrap().field.text,
        "Tail"
    );
    assert_eq!(std::fs::read_to_string(path).unwrap(), raw);
}
#[test]
fn delete_confirmation_canceled_and_stale_source_revision_cannot_authorize() {
    let raw = format!("{H}{D}{R1}{R2}");
    let path = fixture("confirm", &raw);
    let mut rt = runtime(std::slice::from_ref(&path));
    rt.click("mode-live");
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    let a = addr(&d.live.as_ref().unwrap().view, 0, Row::Body(0), 1);
    rt.click(&cell_key(a));
    settle(&mut rt);
    for stale in [false, true] {
        let d = rt.state.active_doc().unwrap();
        let hit = CellHitTarget::bind(d, InputTarget::bind(d).unwrap(), a).unwrap();
        let prior = d.editor().content_revision();
        rt.update(|s, tx| s.open_live_table_actions(hit, TableActionAnchor::Footer, tx));
        settle(&mut rt);
        let serial = rt.state.live_table_menu().unwrap().serial;
        rt.update(|s, tx| s.live_table_command(serial, Command::DeleteColumn, tx));
        settle(&mut rt);
        let c = rt.state.live_table_confirmation().unwrap();
        assert_eq!(c.nonempty, 3);
        if stale {
            let newer = raw.replacen("中文", "文字", 1);
            rt.update(|s, _| {
                let d = s.active_doc_mut().unwrap();
                d.replace_editor(TextEdit::new(&newer));
                d.sync_live();
            });
            settle(&mut rt);
            assert!(rt.state.live_table_confirmation().is_none());
            rt.update(|s, tx| s.finish_live_table_delete(serial, true, tx));
            settle(&mut rt);
            assert_eq!(rt.state.active_doc().unwrap().editor().text, newer);
        } else {
            rt.update(|s, tx| s.finish_live_table_delete(serial, false, tx));
            settle(&mut rt);
            assert_eq!(rt.state.active_doc().unwrap().editor().text, raw);
            assert_eq!(
                rt.state.active_doc().unwrap().editor().content_revision(),
                prior
            );
        }
    }
    assert_eq!(std::fs::read_to_string(path).unwrap(), raw);
}
#[test]
fn composition_or_refused_cell_cannot_acquire_structural_ticket() {
    let raw = format!("{H}{D}{R1}{R2}");
    let path = fixture("guards", &raw);
    let mut rt = runtime(std::slice::from_ref(&path));
    rt.click("mode-live");
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    let a = addr(&d.live.as_ref().unwrap().view, 0, Row::Body(0), 1);
    let b = addr(&d.live.as_ref().unwrap().view, 0, Row::Body(1), 0);
    rt.click(&cell_key(a));
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    let hit = CellHitTarget::bind(d, InputTarget::bind(d).unwrap(), b).unwrap();
    rt.ime(rune::Ime::Preedit("候".into(), Some((3, 3)), Vec::new()));
    settle(&mut rt);
    assert!(rt.state.active_doc().unwrap().live_guarded());
    rt.update(|s, tx| s.open_live_table_actions(hit, TableActionAnchor::Footer, tx));
    settle(&mut rt);
    assert!(rt.state.live_table_menu().is_none());
    rt.ime(rune::Ime::Preedit(String::new(), None, Vec::new()));
    settle(&mut rt);
    rt.paste("bad\nseparator");
    settle(&mut rt);
    assert!(rt.state.active_doc().unwrap().pending_live());
    let d = rt.state.active_doc().unwrap();
    let hit = CellHitTarget::bind(d, InputTarget::bind(d).unwrap(), b).unwrap();
    rt.update(|s, tx| s.open_live_table_actions(hit, TableActionAnchor::Footer, tx));
    settle(&mut rt);
    assert!(rt.state.live_table_menu().is_none());
    assert_eq!(rt.state.active_doc().unwrap().editor().text, raw);
    assert_eq!(std::fs::read_to_string(path).unwrap(), raw);
}

#[test]
fn generated_physical_shapes_match_real_existing_planner_or_refuse_unproved_poststate() {
    // Independently authored combinations of valid physical table spellings,
    // mixed line endings, EOF termination and edge markers. The old trusted
    // source planner is the local transaction oracle; the new adapter must
    // return exactly its range replacement / destination, never normalize it.
    // The separate tests above contain handwritten exact resulting source.
    fn row(values: [&str; 2], leading: bool, trailing: bool) -> String {
        format!(
            "{}{} | {}{}",
            if leading { "| " } else { "" },
            values[0],
            values[1],
            if trailing { " |" } else { "" }
        )
    }
    let mut certified = 0;
    let mut checked = 0;
    let mut rejected = 0;
    let mut fallback = 0;
    for leading in [false, true] {
        for trailing in [false, true] {
            for bits in 0..16 {
                for end in [false, true] {
                    let eol = |i| if bits & (1 << i) == 0 { "\n" } else { "\r\n" };
                    let lines = [
                        row(["A", "B"], leading, trailing),
                        row([":---", "---:"], leading, trailing),
                        row(["Same", "中文"], leading, trailing),
                        row(["Same", "Tail"], leading, trailing),
                    ];
                    let prefix = "Before\r\n\r\n";
                    let suffix = if end {
                        "\r\n- [ ] Duplicate\r\n+ [ ] Duplicate\r\n\r\n~~~rust\r\nlet x=1;\r\n~~~\r\n"
                    } else {
                        ""
                    };
                    let raw = format!(
                        "{prefix}{}{e0}{}{e1}{}{e2}{}{}{suffix}",
                        lines[0],
                        lines[1],
                        lines[2],
                        lines[3],
                        if end { eol(3) } else { "" },
                        e0 = eol(0),
                        e1 = eol(1),
                        e2 = eol(2)
                    );
                    let view = p(&raw);
                    if view.tables.len() != 1 {
                        fallback += 1;
                        continue;
                    }
                    certified += 1;
                    let t = &view.tables[0];
                    let actions = [
                        (Row::Header, 0, Action::InsertRow(0)),
                        (Row::Body(0), 1, Action::InsertRow(1)),
                        (Row::Body(1), 1, Action::InsertRow(2)),
                        (Row::Body(0), 0, Action::DeleteRow(0)),
                        (Row::Body(1), 1, Action::DeleteRow(1)),
                        (
                            Row::Body(0),
                            1,
                            Action::MoveRow {
                                from: 0,
                                to: 1,
                                column: 1,
                            },
                        ),
                        (
                            Row::Body(1),
                            0,
                            Action::MoveRow {
                                from: 1,
                                to: 0,
                                column: 0,
                            },
                        ),
                        (
                            Row::Header,
                            0,
                            Action::InsertColumn {
                                at: 0,
                                active: Row::Header,
                            },
                        ),
                        (
                            Row::Body(0),
                            0,
                            Action::InsertColumn {
                                at: 1,
                                active: Row::Body(0),
                            },
                        ),
                        (
                            Row::Body(1),
                            1,
                            Action::InsertColumn {
                                at: 2,
                                active: Row::Body(1),
                            },
                        ),
                        (
                            Row::Header,
                            0,
                            Action::DeleteColumn {
                                column: 0,
                                active: Row::Header,
                            },
                        ),
                        (
                            Row::Header,
                            1,
                            Action::DeleteColumn {
                                column: 1,
                                active: Row::Header,
                            },
                        ),
                        (
                            Row::Body(0),
                            0,
                            Action::MoveColumn {
                                from: 0,
                                to: 1,
                                active: Row::Body(0),
                            },
                        ),
                        (
                            Row::Body(1),
                            1,
                            Action::MoveColumn {
                                from: 1,
                                to: 0,
                                active: Row::Body(1),
                            },
                        ),
                        (
                            Row::Header,
                            0,
                            Action::Align {
                                column: 0,
                                to: Alignment::Center,
                                active: Row::Header,
                            },
                        ),
                        (
                            Row::Body(0),
                            1,
                            Action::Align {
                                column: 1,
                                to: Alignment::Default,
                                active: Row::Body(0),
                            },
                        ),
                    ];
                    for (row, col, action) in actions {
                        let a = addr(&view, 0, row, col);
                        let after = view.plan_table_action(&raw, a, (4, 0), action, true);
                        let local = nomder_core::table_edit::plan(
                            &raw,
                            &t.raw,
                            action,
                            nomder_core::table_edit::Limits {
                                max_file_bytes: nomder_core::live_edit::MAX_SOURCE_BYTES + 3,
                                bom: true,
                            },
                            |s| resolve(s, 0),
                        );
                        match local {
                            Err(_) => {
                                assert!(after.is_err(), "unproved local plan accepted");
                                rejected += 1;
                            }
                            Ok(None) => {
                                assert!(after.unwrap().is_none());
                            }
                            Ok(Some(plan)) => {
                                let (range, replacement) = plan.guarded_replacement(&raw).unwrap();
                                assert!(range.start >= t.source.start && range.end <= t.source.end);
                                let mut expected = raw.clone();
                                expected.replace_range(range, replacement);
                                let fresh = p(&expected);
                                if fresh.tables.len() != 1 {
                                    assert!(after.is_err(), "unproved full projection accepted");
                                    rejected += 1;
                                    continue;
                                }
                                let ch=after.unwrap_or_else(|e|panic!("legal fixture rejected {e:?}: {action:?} / {raw:?} -> {expected:?}")).unwrap();
                                assert_eq!(ch.candidate, expected);
                                assert_eq!(ch.source_before, (4, 0));
                                assert_eq!(ch.source_after, (plan.caret, plan.caret));
                                assert_eq!(
                                    (ch.lens.address.row, ch.lens.address.column),
                                    (plan.row, plan.column)
                                );
                                assert!(
                                    ch.candidate.starts_with(prefix)
                                        && ch.candidate.ends_with(suffix)
                                );
                                checked += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    eprintln!(
        "structure corpus certified={certified}, accepted={checked}, safely refused={rejected}, original fallback={fallback}"
    );
    assert!(certified >= 120);
    assert!(checked >= 1500);
}

#[test]
fn observed_transient_conflict_retires_even_if_same_source_returns() {
    let raw = format!("{H}{D}{R1}{R2}");
    let path = fixture("transient-conflict", &raw);
    let mut rt = runtime(std::slice::from_ref(&path));
    rt.click("mode-live");
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    let a = addr(&d.live.as_ref().unwrap().view, 0, Row::Body(0), 0);
    rt.click(&cell_key(a));
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    let hit = CellHitTarget::bind(d, InputTarget::bind(d).unwrap(), a).unwrap();
    rt.update(|s, tx| s.open_live_table_actions(hit, TableActionAnchor::Footer, tx));
    settle(&mut rt);
    let serial = rt.state.live_table_menu().unwrap().serial;
    rt.update(|s, tx| s.live_table_command(serial, Command::DeleteColumn, tx));
    settle(&mut rt);
    assert!(rt.state.live_table_confirmation().is_some());
    rt.update(|s, _| {
        s.active_doc_mut().unwrap().disk_changed = true;
        assert!(s.poll_live_table_actions());
        s.active_doc_mut().unwrap().disk_changed = false;
    });
    settle(&mut rt);
    assert!(rt.state.live_table_confirmation().is_none());
    rt.update(|s, tx| s.finish_live_table_delete(serial, true, tx));
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().editor().text, raw);
    assert_eq!(std::fs::read_to_string(path).unwrap(), raw);
}
