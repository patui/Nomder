use super::resolve as resolver;
use nomder_core::{
    live_edit::{CellAddress, Projection, Refusal, StructuralEdit},
    table_edit::Row,
};
fn p(s: &str) -> Projection {
    Projection::parse_with_tables(s, resolver).unwrap()
}
fn cell(p: &Projection, t: usize, row: Row, column: usize) -> CellAddress {
    CellAddress {
        table_start: p.tables[t].source.start,
        row,
        column,
    }
}
const TABLE: &str = "| Same | Same |\r\n| :--- | ---: |\r\n| Same | Same |\r\n";
#[test]
fn duplicate_target_exact_crlf_and_checkbox_coordinates() {
    let raw = format!("Before\r\n\r\n{TABLE}\r\n- [ ] Duplicate task\r\n+ [ ] Duplicate task\r\n");
    let x = p(&raw);
    assert_eq!(x.tables.len(), 1);
    let t = &x.tables[0];
    assert_eq!(
        x.visible,
        "Before\r\n\r\n\r\n\r\nDuplicate task\r\nDuplicate task\r\n"
    );
    assert_eq!(t.display_row, 2);
    assert_eq!(
        x.lines
            .iter()
            .map(|l| (l.row, l.display_row))
            .collect::<Vec<_>>(),
        vec![(6, 4), (7, 5)]
    );
    let a = cell(&x, 0, Row::Body(0), 1);
    let lens = x.cell_lens(a).unwrap();
    let before = (lens.window.end, lens.window.start);
    let text = "中文🙂";
    let mut want = raw.clone();
    want.replace_range(lens.window.clone(), text);
    let ch = x
        .plan_cell(&raw, &lens, (4, 0), text, (text.len(), text.len()))
        .unwrap()
        .unwrap();
    assert_eq!(ch.candidate, want);
    assert_eq!(ch.source_before, before);
    assert_eq!(
        ch.source_after,
        (
            lens.window.start + text.len(),
            lens.window.start + text.len()
        )
    );
    assert_eq!(ch.next.visible, x.visible);
    assert_eq!(
        ch.next
            .lines
            .iter()
            .map(|l| (l.row, l.display_row))
            .collect::<Vec<_>>(),
        vec![(6, 4), (7, 5)]
    );
    let table = ch.next.table(a.table_start).unwrap();
    assert_eq!(
        &ch.candidate[table.cell(Row::Body(0), 0).unwrap().trimmed.clone()],
        "Same"
    );
}
#[test]
fn empty_and_typed_edge_whitespace_preserve_exact_old_trivia() {
    let raw = "| A | B |\r\n| --- | --- |\r\n|  |\t|";
    let x = p(raw);
    assert_eq!(x.tables.len(), 1);
    let id = cell(&x, 0, Row::Body(0), 0);
    let lens = x.cell_lens(id).unwrap();
    assert_eq!(&raw[lens.window.clone()], "");
    let raw_cell = x
        .table(id.table_start)
        .unwrap()
        .cell(id.row, id.column)
        .unwrap();
    assert_eq!(lens.window.start, raw_cell.raw.end);
    let ch = x
        .plan_cell(raw, &lens, (0, 0), "one ", (4, 4))
        .unwrap()
        .unwrap();
    assert_eq!(ch.candidate, "| A | B |\r\n| --- | --- |\r\n|  one |\t|");
    assert_eq!(&ch.candidate[ch.lens.window.clone()], "one ");
    let ch2 = ch
        .next
        .plan_cell(&ch.candidate, &ch.lens, (4, 4), "one two", (7, 7))
        .unwrap()
        .unwrap();
    assert_eq!(
        ch2.candidate,
        "| A | B |\r\n| --- | --- |\r\n|  one two|\t|"
    );
    let ch3 = ch2
        .next
        .plan_cell(&ch2.candidate, &ch2.lens, (0, 7), "", (0, 0))
        .unwrap()
        .unwrap();
    assert_eq!(ch3.candidate, raw);
    assert_eq!(ch3.source_after, (lens.window.start, lens.window.start));
}
#[test]
fn outer_anchor_protected_and_outside_prose_edits_translate_table_identity() {
    let raw = format!("Before\r\n\r\n{TABLE}\r\nAfter\r\n");
    let x = p(&raw);
    let anchor = x.tables[0].anchor;
    assert_eq!(x.caret(anchor), Err(Refusal::Structural));
    assert_eq!(
        x.source_selection(0, x.visible.len()),
        Err(Refusal::Structural)
    );
    assert!(
        x.structural_edit(&raw, (0, x.visible.len()), StructuralEdit::Cut)
            .is_err()
    );
    let mut attempted = x.visible.clone();
    attempted.replace_range(0..x.visible.len(), "Changed");
    assert!(x.plan(&raw, (0, x.visible.len()), &attempted, 7).is_err());
    let mut visible = x.visible.clone();
    visible.insert(1, 'X');
    let ch = x.plan(&raw, (1, 1), &visible, 2).unwrap();
    assert_eq!(ch.next.tables[0].source.start, x.tables[0].source.start + 1);
    assert_eq!(ch.next.visible, visible);
}
#[test]
fn same_length_stale_source_and_duplicate_tables_never_alias() {
    let raw = format!("{TABLE}\r\n{TABLE}");
    let x = p(&raw);
    assert_eq!(x.tables.len(), 2);
    let lens = x.cell_lens(cell(&x, 1, Row::Header, 1)).unwrap();
    let ch = x
        .plan_cell(&raw, &lens, (0, 4), "Changed", (7, 7))
        .unwrap()
        .unwrap();
    assert_eq!(
        &ch.candidate[..x.tables[0].source.end],
        &raw[..x.tables[0].source.end]
    );
    assert_eq!(&ch.candidate[ch.lens.window.clone()], "Changed");
    let mut stale = raw.clone();
    stale.replace_range(lens.window.clone(), "Else");
    assert!(
        x.plan_cell(&stale, &lens, (0, 4), "Changed", (7, 7))
            .is_err()
    );
    assert_eq!(
        x.cell_lens_at(&raw, (lens.window.end, lens.window.start))
            .unwrap()
            .address,
        lens.address
    );
}
#[test]
fn exact_table_shape_or_raw_fallback() {
    for raw in [
        "| A | B |\n| --- | --- |\n| C |",
        "| A | B |\n| --- | --- |\n| C | D | E |",
        "| A | B |\n| --- | --- |\n| &amp; | E |",
        "  | A | B |\n  | --- | --- |\n  | C | D |",
    ] {
        let x = p(raw);
        assert!(x.tables.is_empty(), "{raw:?}");
        assert!(x.visible.contains('|'));
    }
    // W3b2b now proves direct rich inline cells rather than falling back
    // wholesale. This former W3b1 negative must still preserve original
    // source markers and precise UTF-8 coordinates, not just produce a grid.
    let raw = "| A | B |\n| --- | --- |\n| **C** | D |";
    let x = p(raw);
    assert_eq!(x.tables.len(), 1);
    assert!(!x.visible.contains('|'));
    let lens = x.cell_lens(cell(&x, 0, Row::Body(0), 0)).unwrap();
    assert_eq!(lens.visible(), "C");
    assert!(lens.runs().iter().any(|r| r.style == nomder_core::live_edit::Style::Strong && r.range == (0..1)));
    let at = raw.find("**C**").unwrap();
    assert_eq!(x.cell_selection(raw, &lens, (0, 1)), Ok((at + 2, at + 3)));
    assert_eq!(x.cell_selection(raw, &lens, (1, 0)), Ok((at + 3, at + 2)));
    let ch = x.plan_cell(raw, &lens, (1, 1), "CX", (2, 2)).unwrap().unwrap();
    assert_eq!(ch.candidate, raw.replace("**C**", "**CX**"));
    assert_eq!(ch.source_after, (at + 4, at + 4));
    let back = ch.next.plan_cell(&ch.candidate, &ch.lens, (2, 1), "C", (1, 1)).unwrap().unwrap();
    assert_eq!(back.candidate, raw);
    assert_eq!(back.source_after, (at + 3, at + 3));

    // #174: an escaped pipe is a literal pipe inside a native cell.
    let raw = "| A | B |\n| --- | --- |\n| c\\|d | E |";
    let x = p(raw);
    assert_eq!(x.tables.len(), 1, "{raw:?}");
    assert!(!x.visible.contains('|'));
    assert_eq!(x.cell_lens(cell(&x, 0, Row::Body(0), 0)).unwrap().visible(), "c|d");

    for raw in [
        "A | B\n--- | :---:\r\n中文 | C\n",
        "| A | B |\n| --- | --- |",
        "| A |\n|---|\n|B|\n||\n| |",
    ] {
        let x = p(raw);
        assert_eq!(x.tables.len(), 1, "{raw:?}");
        assert!(!x.visible.contains('|'));
    }
}
#[test]
fn pipe_newline_escaped_delimiter_and_unproved_markup_refused() {
    let raw = "|A|B|\n|---|---|\n|C|D|";
    let x = p(raw);
    assert_eq!(x.tables.len(), 1);
    let lens = x.cell_lens(cell(&x, 0, Row::Body(0), 0)).unwrap();
    for proposed in ["C|", "C\n", "C\r", "C\\", "**C**", "&amp;"] {
        assert!(
            x.plan_cell(
                raw,
                &lens,
                (1, 1),
                proposed,
                (proposed.len(), proposed.len())
            )
            .is_err(),
            "{proposed:?}"
        );
    }
}
#[test]
fn task_and_code_transactions_preserve_table() {
    let raw = format!(
        "Before\r\n\r\n{TABLE}\r\n- [ ] Task\r\n\r\n{f}rust\r\nAlpha\r\n{f}\r\n",
        f = "~~~"
    );
    let x = p(&raw);
    assert_eq!(x.tables.len(), 1);
    assert_eq!(x.code_blocks.len(), 1);
    let row = x.lines[0].row;
    let c = x.toggle_task(&raw, row).unwrap();
    assert_eq!(c.next.tables, x.tables);
    let at = x.visible.find("Alpha").unwrap() + 2;
    let change = x
        .structural_edit(&raw, (at, at), StructuralEdit::Enter)
        .unwrap()
        .unwrap();
    assert_eq!(
        &change.candidate[change.next.tables[0].source.clone()],
        TABLE
    );
}
#[test]
fn cell_navigation_stops_at_real_existing_edges() {
    let x = p(TABLE);
    let t = &x.tables[0];
    let first = cell(&x, 0, Row::Header, 0);
    let last = cell(&x, 0, Row::Body(0), 1);
    assert!(t.neighbor(first, true).is_none() && t.neighbor(last, false).is_none());
    assert_eq!(
        t.neighbor(cell(&x, 0, Row::Header, 1), false),
        Some(cell(&x, 0, Row::Body(0), 0))
    );
}
#[test]
fn gfm_list_without_blank_is_not_guessed_as_independent_table() {
    let q = char::from(96);
    let head = format!("**响应数据**\n- 返回类型：{q}PAGE{q}（分页）\n");
    let table = "| 字段 | 类型 | 说明 |\n|------|------|------|\n| skuId | NUMBER | 商品ID |\n| spuId | NUMBER | 商品SPU |\n| productName | STRING | 商品名称 |\n| productCode | STRING | 商品编码 |\n| spec | STRING | 规格 |\n";
    let raw = format!("{head}{table}");
    let x = p(&raw);
    assert!(x.tables.is_empty());
    assert!(x.visible.contains("| 字段 | 类型 | 说明 |"));
    let spaced = format!("{head}\n{table}");
    let y = p(&spaced);
    assert_eq!(y.tables.len(), 1);
    assert_eq!(&spaced[y.tables[0].source.clone()], table);
}
#[test]
fn target_every_physical_header_and_body_cell_without_alias() {
    let raw = "Before\r\n\nA | B | C\n:--- | ---: | :---:\r\n中文 | B | C\nB | B | C\r\n\nAfter";
    let x = p(raw);
    assert_eq!(x.tables.len(), 1);
    for (row, proof) in x.tables[0].rows() {
        for col in 0..proof.cells.len() {
            let loc = cell(&x, 0, row, col);
            let lens = x.cell_lens(loc).unwrap();
            let mut want = raw.to_owned();
            want.replace_range(lens.window.clone(), "Z");
            let ch = x
                .plan_cell(raw, &lens, (lens.window.len(), 0), "Z", (1, 1))
                .unwrap()
                .unwrap();
            assert_eq!(ch.candidate, want);
            assert_eq!(ch.lens.address, loc);
            assert_eq!(ch.source_before, (lens.window.end, lens.window.start));
            assert_eq!(&ch.candidate[ch.lens.window.clone()], "Z");
        }
    }
}
#[test]
fn budget_and_uneditable_gfm_context_remain_explicit_raw() {
    let raw = (0..20).map(|_| format!("{TABLE}\n")).collect::<String>();
    let x = p(&raw);
    assert!(x.tables.len() <= nomder_core::live_edit::MAX_TABLE_OBJECTS);
    assert!(x.visible.contains("| Same | Same |"));
    for raw in ["|A|\n|---|\n||", "| A | B |\n| --- | --- |"] {
        let x = p(raw);
        assert_eq!(x.tables.len(), 1);
        let l = x.cell_lens(cell(&x, 0, Row::Header, 0)).unwrap();
        assert!(
            x.plan_cell(
                raw,
                &l,
                (0, 1),
                &"x".repeat(256 * 1024),
                (256 * 1024, 256 * 1024)
            )
            .is_err()
        );
    }
}

// Runtime Native element/event tests are an additional gate, not a
// substitute for the real Linux software-Vulkan executable replay.
use crate::menu_tests::{Fixture, key, runtime, settle};
use rune::{Ime, Key, KeyEvent, Mods};

fn cmd(rt: &mut rune::Runtime<crate::workspace::State>, c: char, shift: bool) {
    rt.key(KeyEvent {
        key: Key::Command(c),
        mods: Mods {
            ctrl: true,
            cmd: true,
            shift,
            ..Mods::NONE
        },
    });
    settle(rt);
}
#[test]
fn native_nested_cell_scalar_focus_ime_and_canonical_undo() {
    let f = Fixture::new();
    let raw = format!("Before\r\n\r\n{TABLE}\r\n- [ ] Duplicate task\r\n+ [ ] Duplicate task\r\n");
    let path = f.file("Table.md", &raw);
    let mut rt = runtime(std::slice::from_ref(&path));
    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);
    board.set_content(rune::ClipboardContent::new("Original clipboard"));
    rt.click("mode-live");
    settle(&mut rt);
    let addr = cell(
        &rt.state.active_doc().unwrap().live.as_ref().unwrap().view,
        0,
        Row::Body(0),
        1,
    );
    let k = super::cell_key(addr);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some(k.as_str()))
    );
    rt.click(&k);
    settle(&mut rt);
    key(&mut rt, Key::End);
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    let c = d.live.as_ref().unwrap().cell.as_ref().unwrap();
    assert_eq!(c.lens.address, addr);
    assert!(c.field.focused, "actual nested cell must own native focus");
    assert!(!d.live.as_ref().unwrap().field.focused);
    let at = c.lens.window.end;
    let mut want = raw.clone();
    want.insert_str(at, "中");
    rt.ime(Ime::Preedit("ni".into(), Some((2, 2)), Vec::new()));
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    assert_eq!(&d.editor().text, &raw);
    assert!(
        d.live
            .as_ref()
            .unwrap()
            .cell
            .as_ref()
            .unwrap()
            .field
            .is_composing()
    );
    assert!(d.live_guarded());
    // Attempt real clipboard/traversal shortcuts during a native child
    // composition. No canonical or clipboard write, no lost composing owner.
    for c in ['a', 'c', 'x', 'v', 's'] {
        cmd(&mut rt, c, false);
    }
    key(&mut rt, Key::Tab);
    key(&mut rt, Key::Function(6));
    rt.paste("unsafe|pipe");
    settle(&mut rt);
    let guarded = rt.state.active_doc().unwrap();
    let active = guarded.live.as_ref().unwrap().cell.as_ref().unwrap();
    assert_eq!(guarded.editor().text, raw);
    assert!(active.field.focused && active.field.is_composing());
    assert_eq!(board.content().unwrap().text(), "Original clipboard");
    assert!(!guarded.pending_live());
    rt.ime(Ime::Commit("中".into()));
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    assert_eq!(&d.editor().text, &want);
    assert!(d.editor().has_history());
    assert!(
        !d.live
            .as_ref()
            .unwrap()
            .cell
            .as_ref()
            .unwrap()
            .field
            .has_history()
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), raw);
    cmd(&mut rt, 'z', false);
    assert_eq!(&rt.state.active_doc().unwrap().editor().text, &raw);
    cmd(&mut rt, 'z', true);
    assert_eq!(&rt.state.active_doc().unwrap().editor().text, &want);
    assert_eq!(
        rt.state
            .active_doc()
            .unwrap()
            .live
            .as_ref()
            .unwrap()
            .cell
            .as_ref()
            .unwrap()
            .lens
            .address,
        addr
    );
}

#[test]
fn nested_cell_tab_duplicate_identity_and_refusal_preserve_source_clipboard() {
    let f = Fixture::new();
    let raw = format!("Before\n\n{}", TABLE);
    let a = f.file("Table.md", &raw);
    let mut rt = runtime(std::slice::from_ref(&a));
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    rt.click("mode-live");
    settle(&mut rt);
    let addr = cell(
        &rt.state.active_doc().unwrap().live.as_ref().unwrap().view,
        0,
        Row::Header,
        1,
    );
    rt.click(&super::cell_key(addr));
    settle(&mut rt);
    key(&mut rt, Key::Tab);
    settle(&mut rt);
    let expected = CellAddress {
        row: Row::Body(0),
        column: 0,
        ..addr
    };
    assert_eq!(
        rt.state
            .active_doc()
            .unwrap()
            .live
            .as_ref()
            .unwrap()
            .cell
            .as_ref()
            .unwrap()
            .lens
            .address,
        expected
    );
    clipboard.set_content(rune::ClipboardContent::new("original clipboard"));
    rt.paste("unsafe\npipe");
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    assert_eq!(&d.editor().text, &raw);
    assert_eq!(clipboard.content().unwrap().text(), "original clipboard");
    assert!(d.pending_live());
    rt.click("live-cell-discard");
    settle(&mut rt);
    // Actual pointer on the preceding native text, not on the table widget gap.
    let top = rt
        .text_line("input", 0)
        .expect("actual main text line")
        .rect;
    rt.pointer_down(top[0] + 2., top[1] + top[3] * 0.5);
    rt.pointer_up(top[0] + 2., top[1] + top[3] * 0.5);
    settle(&mut rt);
    assert!(
        rt.state
            .active_doc()
            .unwrap()
            .live
            .as_ref()
            .unwrap()
            .cell
            .is_none()
    );
    cmd(&mut rt, 'a', false);
    cmd(&mut rt, 'c', false);
    assert_eq!(clipboard.content().unwrap().text(), "original clipboard");
    // #148: Cut across the whole document (including the table widget) is
    // one certified source transaction; the clipboard receives the exact
    // Markdown, and one Undo restores the source byte-for-byte.
    cmd(&mut rt, 'x', false);
    assert_eq!(clipboard.content().unwrap().text(), raw);
    assert_eq!(&rt.state.active_doc().unwrap().editor().text, "");
    cmd(&mut rt, 'z', false);
    assert_eq!(&rt.state.active_doc().unwrap().editor().text, &raw);
}

#[test]
fn regular_grid_corpus_every_cell_roundtrip_preserves_physical_source() {
    let mut tables = 0;
    let mut cells = 0;
    for columns in 2..=4 {
        for bodies in 0..=3 {
            for outer in 0..4 {
                for endings in 0..3 {
                    for final_eol in [false, true] {
                        let mut raw = "Before \r\n\r\n".to_owned();
                        for r in 0..(bodies + 2) {
                            let values = (0..columns)
                                .map(|c| {
                                    if r == 1 {
                                        [":---", "---:", ":---:", "---"][c].to_owned()
                                    } else if (r + c) % 3 == 0 {
                                        "中文".to_owned()
                                    } else {
                                        "Same".to_owned()
                                    }
                                })
                                .collect::<Vec<_>>();
                            let line = values.join(" | ");
                            if outer & 1 != 0 {
                                raw.push_str("| ");
                            }
                            raw.push_str(&line);
                            if outer & 2 != 0 {
                                raw.push_str(" |  ");
                            }
                            if r + 1 != bodies + 2 || final_eol {
                                let ending = match endings {
                                    0 => "\n",
                                    1 => "\r\n",
                                    _ if r % 2 == 0 => "\r\n",
                                    _ => "\n",
                                };
                                raw.push_str(ending);
                            }
                        }
                        let view = p(&raw);
                        assert_eq!(
                            view.tables.len(),
                            1,
                            "should be a certified regular top-level table: {raw:?}"
                        );
                        tables += 1;
                        for (row, source_row) in view.tables[0].rows() {
                            assert_eq!(source_row.cells.len(), columns);
                            for c in 0..columns {
                                let addr = cell(&view, 0, row, c);
                                let lens = view.cell_lens(addr).unwrap();
                                let old = raw.get(lens.window.clone()).unwrap();
                                let payload = "改🙂x";
                                let mut expected = raw.clone();
                                expected.replace_range(lens.window.clone(), payload);
                                let ch = view
                                    .plan_cell(
                                        &raw,
                                        &lens,
                                        (old.len(), 0),
                                        payload,
                                        (3, payload.len()),
                                    )
                                    .unwrap()
                                    .unwrap();
                                assert_eq!(ch.candidate, expected, "{raw:?} {addr:?}");
                                assert_eq!(ch.lens.address, addr);
                                assert_eq!(ch.source_before, (lens.window.end, lens.window.start));
                                assert_eq!(
                                    ch.source_after,
                                    (lens.window.start + 3, lens.window.start + payload.len())
                                );
                                assert_eq!(ch.next.visible, view.visible);
                                // A selected suffix cannot authorize replacing
                                // the complete cell, including its unselected prefix.
                                assert!(matches!(
                                    ch.next.plan_cell(&ch.candidate,&ch.lens,ch.local_after,old,(old.len(),0)),
                                    Err(Refusal::Structural)
                                ), "unselected prefix must stay intact {addr:?}");
                                assert_eq!(ch.next.cell_selection(&ch.candidate,&ch.lens,ch.local_after).unwrap(),ch.source_after);
                                let restore = ch
                                    .next
                                    .plan_cell(
                                        &ch.candidate,
                                        &ch.lens,
                                        (payload.len(), 0),
                                        old,
                                        (old.len(), 0),
                                    )
                                    .unwrap()
                                    .unwrap();
                                assert_eq!(restore.source_before,(ch.lens.window.end,ch.lens.window.start));
                                assert_eq!(restore.local_after,(old.len(),0));
                                assert_eq!(restore.candidate, raw, "roundtrip {addr:?}");
                                assert_eq!(
                                    restore.source_after,
                                    (lens.window.end, lens.window.start)
                                );
                                cells += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    assert_eq!(tables, 288);
    assert_eq!(cells, 2160);
    println!("exact negative out-of-selection refusals=2160; legal full-selection exact roundtrips=2160");
}

#[test]
fn canonical_empty_cell_caret_rebind_does_not_absorb_original_trivia() {
    let raw = "| A | B |\r\n| --- | --- |\r\n| Same | Same |";
    let x = p(raw);
    let addr = cell(&x, 0, Row::Body(0), 1);
    let lens = x.cell_lens(addr).unwrap();
    let cut = x
        .plan_cell(raw, &lens, (4, 0), "", (0, 0))
        .unwrap()
        .unwrap();
    assert_eq!(cut.candidate, "| A | B |\r\n| --- | --- |\r\n| Same |  |");
    // Canonical Undo of a subsequent paste, or rebuilding Live on the exact
    // source caret, must show an empty child at the old insertion point, not
    // inadvertently pull one old formatting/trivia space into the input.
    let reparsed = p(&cut.candidate);
    let rebound = reparsed
        .cell_lens_at(&cut.candidate, cut.source_after)
        .unwrap();
    assert_eq!(rebound.address, addr);
    assert_eq!(rebound.window, lens.window.start..lens.window.start);
    let pasted = reparsed
        .plan_cell(&cut.candidate, &rebound, (0, 0), "Same", (4, 4))
        .unwrap()
        .unwrap();
    assert_eq!(pasted.candidate, raw);
    // A user-directed raw whitespace selection is not guessed/discarded.
    let physical = reparsed
        .table(addr.table_start)
        .unwrap()
        .cell(addr.row, addr.column)
        .unwrap();
    let fixed = reparsed
        .cell_lens_at(&cut.candidate, (physical.raw.end, physical.raw.start))
        .unwrap();
    assert_eq!(fixed.window, physical.raw);
    assert_eq!(
        reparsed
            .cell_selection(&cut.candidate, &fixed, (2, 0))
            .unwrap(),
        (physical.raw.end, physical.raw.start)
    );
}

#[test]
fn child_ime_pointer_handoff_uses_native_outer_hit_and_retires_source_tickets() {
    let f = Fixture::new();
    let raw = format!(
        "Before\r\n\r\n{TABLE}\r\nAfter\r\n\r\n{TABLE}\r\n- [ ] Duplicate task\r\n+ [ ] Duplicate task\r\n"
    );
    let path = f.file("Handoff.md", &raw);
    let mut rt = runtime(std::slice::from_ref(&path));
    rt.click("mode-live");
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    let l = d.live.as_ref().unwrap();
    let first = cell(&l.view, 0, Row::Body(0), 0);
    let second = cell(&l.view, 1, Row::Body(0), 0);
    let target = super::InputTarget::bind(d).unwrap();
    let stale_hit = super::CellHitTarget::bind(d, target, second).unwrap();
    let after = l.view.visible.find("After").unwrap();
    let previous = rt.text_line("input", after).unwrap().rect;
    rt.click(&super::cell_key(first));
    settle(&mut rt);
    key(&mut rt, Key::End);
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    let stale_cell = super::CellTarget::bind(d).unwrap();
    let pos = d
        .live
        .as_ref()
        .unwrap()
        .cell
        .as_ref()
        .unwrap()
        .lens
        .window
        .end;
    let payload = "候选文本".repeat(16);
    rt.ime(Ime::Preedit(
        payload.clone(),
        Some((payload.len(), payload.len())),
        Vec::new(),
    ));
    settle(&mut rt);
    let changed_line = rt.text_line("input", after).unwrap().rect;
    assert!(
        changed_line[1] > previous[1] + 5.,
        "actual native table preedit wrap did not move following row"
    );
    let (x, y) = (
        changed_line[0] + 5.,
        changed_line[1] + changed_line[3] * 0.5,
    );
    let hit = rt
        .text_offset_at("input", x, y)
        .expect("actual presented native main glyph hit");
    assert!((after..=after + 5).contains(&hit));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(&mut rt);
    let mut expected = raw.clone();
    expected.insert_str(pos, &payload);
    let d = rt.state.active_doc().unwrap();
    let live = d.live.as_ref().unwrap();
    assert_eq!(d.editor().text, expected);
    assert!(
        live.cell.is_none() && live.field.focused,
        "single actual pointer press after a valid cell composition must focus text"
    );
    assert_eq!((live.field.anchor, live.field.focus), (hit, hit));
    assert_eq!(
        (d.editor().anchor, d.editor().focus),
        live.view.source_selection(hit, hit).unwrap()
    );
    assert!(
        target.matches(d),
        "unchanged visible domain kept outer field ticket"
    );
    assert!(
        !stale_hit.matches(d) && !stale_cell.matches(d),
        "old source identities must retire"
    );
    rt.update(|s, tx| s.activate_live_cell_hit(stale_hit, tx));
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    assert!(d.live.as_ref().unwrap().cell.is_none());
    assert_eq!(d.editor().text, expected);
    cmd(&mut rt, 'z', false);
    let d = rt.state.active_doc().unwrap();
    assert_eq!(d.editor().text, raw);
    assert_eq!(
        d.live.as_ref().unwrap().cell.as_ref().unwrap().lens.address,
        first
    );
}

#[test]
fn pending_cell_stale_source_snapshot_is_read_only_and_discard_adopts_over_limit_source() {
    // Exercise the deliberately supported stale-projection recovery branch
    // with a forced model replacement. Actual watcher/user input counterpart
    // is covered by the over-budget external replacement Native replay.
    let f = Fixture::new();
    let raw = format!("Before\r\n\r\n{TABLE}\r\nAfter\r\n");
    let path = f.file("Table.md", &raw);
    let mut rt = runtime(std::slice::from_ref(&path));
    rt.click("mode-live");
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    let addr = cell(&d.live.as_ref().unwrap().view, 0, Row::Body(0), 1);
    rt.click(&super::cell_key(addr));
    settle(&mut rt);
    rt.paste("bad\nseparator");
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    assert!(d.pending_live());
    let ticket = super::CellTarget::bind(d).unwrap();
    let hit = super::CellHitTarget::bind(d, super::InputTarget::bind(d).unwrap(), addr).unwrap();
    let newer =
        "Replacement source that must never be read using an old cell range.\n".repeat(5000);
    assert!(newer.len() > nomder_core::live_edit::MAX_SOURCE_BYTES);
    let installed = newer.clone();
    rt.update(move |s, _| {
        let doc = s.active_doc_mut().unwrap();
        doc.replace_editor(rune::TextEdit::new(&installed));
        assert!(!doc.sync_live());
        assert!(doc.pending_live());
    });
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    assert_eq!(d.editor().text, newer);
    assert!(d.pending_live());
    assert!(!ticket.matches(d) && !hit.matches(d));
    assert!(
        rt.elements()
            .iter()
            .any(|el| el.key.as_deref()
                == Some(&format!("live-table-fallback-{}", addr.table_start)))
    );
    assert!(
        rt.elements()
            .iter()
            .any(|el| el.text.as_deref() == Some(TABLE))
    );
    assert!(
        !rt.elements()
            .iter()
            .any(|el| el.key.as_deref() == Some(&super::input_key(addr)))
    );
    rt.update(|s, tx| s.activate_live_cell_hit(hit, tx));
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().editor().text, newer);
    rt.click("live-cell-discard");
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    assert_eq!(d.mode, crate::workspace::Mode::Editor);
    assert!(d.live.is_none());
    assert_eq!(d.editor().text, newer);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), raw);
}


#[test]
fn native_first_inactive_cell_press_uses_presented_hit() {
    let f=Fixture::new();
    let raw="| A | B |\r\n| --- | --- |\r\n| AlphaBeta | AlphaBeta |\r\n";
    let path=f.file("Table.md",raw);
    let mut rt=runtime(std::slice::from_ref(&path));
    rt.click("mode-live");settle(&mut rt);
    let addr=cell(&rt.state.active_doc().unwrap().live.as_ref().unwrap().view,0,Row::Body(0),1);
    let key=super::cell_text_key(addr);
    let rect=rt.elements().iter().find(|x|x.key.as_deref()==Some(key.as_str())).expect("static child text").rect;
    let mut hit=None;
    for dx in 2..(rect[2].min(160.) as usize){
        let x=rect[0]+dx as f32;let y=rect[1]+rect[3]*0.5;
        if let Some(at)=rt.text_offset_at(&key,x,y).filter(|&a|0<a&&a<9){
            hit=Some((x,y,at));break;
        }
    }
    let (x,y,at)=hit.expect("actual presented interior glyph hit");
    let before=rt.state.active_doc().unwrap().live.as_ref().unwrap().view.cell_lens(addr).unwrap().window.start;
    rt.pointer_down(x,y);rt.pointer_up(x,y);settle(&mut rt);
    let active=rt.state.active_doc().unwrap().live.as_ref().unwrap().cell.as_ref().unwrap();
    assert_eq!(active.lens.address,addr);
    assert!(active.field.focused);
    assert_eq!((active.field.anchor,active.field.focus),(at,at));
    rt.paste("Q");settle(&mut rt);
    let mut want=raw.to_owned();want.insert_str(before+at,"Q");
    assert_eq!(rt.state.active_doc().unwrap().editor().text,want);
    cmd(&mut rt,'z',false);
    assert_eq!(rt.state.active_doc().unwrap().editor().text,raw);
    cmd(&mut rt,'z',true);
    assert_eq!(rt.state.active_doc().unwrap().editor().text,want);
}
#[test]
fn native_rich_format_preserves_actual_cell_owner() {
    let f=Fixture::new();
    let raw="| Head | Peer |\r\n| --- | --- |\r\n| word | word |\r\n";
    let path=f.file("Table.md",raw);
    let mut rt=runtime(std::slice::from_ref(&path));rt.click("mode-live");settle(&mut rt);
    let addr=cell(&rt.state.active_doc().unwrap().live.as_ref().unwrap().view,0,Row::Body(0),0);
    rt.click(&super::cell_key(addr));settle(&mut rt);
    cmd(&mut rt,'a',false);
    let c=rt.state.active_doc().unwrap().live.as_ref().unwrap().cell.as_ref().unwrap();
    assert_eq!(c.field.range(),(0,4));
    rt.click("format-bold");settle(&mut rt);
    let d=rt.state.active_doc().unwrap();let c=d.live.as_ref().unwrap().cell.as_ref().unwrap();
    assert_eq!(d.editor().text,raw.replace("| word | word |","| **word** | word |"));
    assert_eq!(c.field.text,"word");assert_eq!(c.lens.address,addr);assert!(c.field.focused);
    assert!(c.lens.runs().iter().any(|r|r.style==nomder_core::live_edit::Style::Strong));
    cmd(&mut rt,'z',false);
    assert_eq!(rt.state.active_doc().unwrap().editor().text,raw);
}

#[test]
fn issue_174_escaped_pipe_and_escapes_keep_native_table_projection() {
    use nomder_core::live_edit::CellLiteral;
    for (body, visible) in [
        ("o\\|ne", "o|ne"),
        ("\\|", "|"),
        ("\\\\|x", "|x"),
        ("o\\*ne", "o*ne"),
        ("o\\\\ne", "o\\ne"),
        ("**o\\|ne**", "o|ne"),
        ("[o\\|n](u)", "o|n"),
    ] {
        let raw = format!("| A | B |\n| --- | --- |\n| {body} | two |\n");
        let x = p(&raw);
        assert_eq!(x.tables.len(), 1, "{raw:?} {:?}", x.table_diagnostics);
        let lens = x.cell_lens(cell(&x, 0, Row::Body(0), 0)).unwrap();
        assert_eq!(lens.visible(), visible, "{raw:?}");
        assert!(!lens.is_verbatim());
    }
    let raw = format!("| A | B |\n| --- | --- |\n| {q}o\\|ne{q} | two |\n", q = '\u{60}');
    let x = p(&raw);
    assert_eq!(x.tables.len(), 1, "{raw:?}");
    assert_eq!(x.cell_lens(cell(&x, 0, Row::Body(0), 0)).unwrap().visible(), "o|ne");
    let raw = "| A | B |\n| --- | --- |\n| o&amp;ne | two |\n";
    assert!(p(raw).tables.is_empty());

    let raw = "| A | B |\n| --- | --- |\n| one | two |\n";
    let x = p(raw);
    let lens = x.cell_lens(cell(&x, 0, Row::Body(0), 0)).unwrap();
    let Ok(CellLiteral::Cell(ch)) = x.literal_cell_input(raw, &lens, (1, 1), "o|ne", (2, 2)) else {
        panic!("typed pipe must stay a native cell edit");
    };
    assert_eq!(ch.candidate, "| A | B |\n| --- | --- |\n| o\\|ne | two |\n");
    assert_eq!(ch.next.tables.len(), 1);
    assert_eq!(ch.lens.visible(), "o|ne");
    assert_eq!(ch.local_after, (2, 2));
    let Ok(CellLiteral::Cell(ch)) = x.literal_cell_input(raw, &lens, (0, 3), "unsafe|pipe", (11, 11)) else {
        panic!("selection replacement with a pipe must stay native");
    };
    assert_eq!(ch.candidate, "| A | B |\n| --- | --- |\n| unsafe\\|pipe | two |\n");
    assert_eq!(ch.next.tables.len(), 1);

    let raw2 = "| A | B |\n| --- | --- |\n| o\\|ne | two |\n";
    let y = p(raw2);
    let l2 = y.cell_lens(cell(&y, 0, Row::Body(0), 0)).unwrap();
    let typed = y.plan_cell(raw2, &l2, (2, 2), "o|Zne", (3, 3)).unwrap().unwrap();
    assert_eq!(typed.candidate, "| A | B |\n| --- | --- |\n| o\\|Zne | two |\n");
    assert_eq!(typed.next.tables.len(), 1);
    let deleted = y.plan_cell_delete(raw2, &l2, (2, 1)).unwrap().unwrap();
    assert_eq!(deleted.candidate, "| A | B |\n| --- | --- |\n| one | two |\n", "deleting the pipe removes its escape");
    let deleted = y.plan_cell_delete(raw2, &l2, (4, 3)).unwrap().unwrap();
    assert_eq!(deleted.candidate, "| A | B |\n| --- | --- |\n| o\\|n | two |\n");
    assert_eq!(deleted.next.tables.len(), 1);
    let deleted = y.plan_cell_delete(raw2, &l2, (0, 2)).unwrap().unwrap();
    assert_eq!(deleted.candidate, "| A | B |\n| --- | --- |\n| ne | two |\n");
    let raw3 = "| A | B |\n| --- | --- |\n| \\\\|x | two |\n";
    let z = p(raw3);
    let l3 = z.cell_lens(cell(&z, 0, Row::Body(0), 0)).unwrap();
    assert_eq!(l3.visible(), "|x");
    let deleted = z.plan_cell_delete(raw3, &l3, (1, 0)).unwrap().unwrap();
    assert_eq!(deleted.candidate, "| A | B |\n| --- | --- |\n| x | two |\n");
}

#[test]
fn issue_174_runtime_pasted_pipe_keeps_native_cell_and_undo_redo() {
    let f = Fixture::new();
    let raw = "| A | B |\n| --- | --- |\n| one | two |\n".to_string();
    let path = f.file("Pipe.md", &raw);
    let mut rt = runtime(std::slice::from_ref(&path));
    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);
    rt.click("mode-live");
    settle(&mut rt);
    let addr = cell(&rt.state.active_doc().unwrap().live.as_ref().unwrap().view, 0, Row::Body(0), 0);
    rt.click(&super::cell_key(addr));
    settle(&mut rt);
    key(&mut rt, Key::Home);
    settle(&mut rt);
    key(&mut rt, Key::Right);
    settle(&mut rt);
    rt.paste("|");
    settle(&mut rt);
    let want = "| A | B |\n| --- | --- |\n| o\\|ne | two |\n";
    let d = rt.state.active_doc().unwrap();
    assert_eq!(d.editor().text, want);
    let live = d.live.as_ref().unwrap();
    assert_eq!(live.view.tables.len(), 1, "escaped pipe keeps the native table");
    let c = live.cell.as_ref().expect("cell editor stays active");
    assert_eq!(c.lens.visible(), "o|ne");
    assert!(!d.pending_live());
    rt.paste("Z");
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    assert_eq!(d.editor().text, "| A | B |\n| --- | --- |\n| o\\|Zne | two |\n");
    assert_eq!(d.live.as_ref().unwrap().view.tables.len(), 1);
    cmd(&mut rt, 'z', false);
    assert_eq!(rt.state.active_doc().unwrap().editor().text, want);
    assert_eq!(rt.state.active_doc().unwrap().live.as_ref().unwrap().view.tables.len(), 1);
    cmd(&mut rt, 'z', false);
    assert_eq!(rt.state.active_doc().unwrap().editor().text, raw);
    assert_eq!(rt.state.active_doc().unwrap().live.as_ref().unwrap().view.tables.len(), 1);
    cmd(&mut rt, 'z', true);
    assert_eq!(rt.state.active_doc().unwrap().editor().text, want);
    let d = rt.state.active_doc().unwrap();
    assert_eq!(d.live.as_ref().unwrap().view.tables.len(), 1, "redo keeps the native table");
}
