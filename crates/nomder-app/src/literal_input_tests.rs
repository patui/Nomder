//! App-level regressions for #113 / #114 / #115 / #119 / #124.
use crate::menu_tests::{Fixture, key, runtime, settle};
use crate::workspace::Mode;
use rune::{Key, KeyEvent, Mods};

fn undo(rt: &mut rune::Runtime<crate::workspace::State>) {
    rt.key(KeyEvent {
        key: Key::Command('z'),
        mods: Mods { ctrl: true, cmd: true, ..Mods::NONE },
    });
    settle(rt);
}

fn redo(rt: &mut rune::Runtime<crate::workspace::State>) {
    rt.key(KeyEvent {
        key: Key::Command('y'),
        mods: Mods { ctrl: true, cmd: true, ..Mods::NONE },
    });
    settle(rt);
}

fn live(raw: &str, name: &str) -> (Fixture, rune::Runtime<crate::workspace::State>) {
    let f = Fixture::new();
    let p = f.file(name, raw);
    let mut rt = runtime(&[p]);
    rt.click("mode-live");
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Live);
    (f, rt)
}

fn caret(rt: &mut rune::Runtime<crate::workspace::State>, source: usize) {
    rt.update(|s, _| {
        let d = s.active_doc_mut().unwrap();
        d.editor_mut().set_selection(source, source);
        d.sync_live();
    });
    settle(rt);
}

fn text(rt: &rune::Runtime<crate::workspace::State>) -> String {
    rt.state.active_doc().unwrap().editor().text.clone()
}

fn pending(rt: &rune::Runtime<crate::workspace::State>) -> bool {
    rt.state.active_doc().unwrap().pending_live()
}

fn typed(rt: &mut rune::Runtime<crate::workspace::State>, s: &str) {
    for ch in s.chars() {
        key(rt, Key::Text(ch.to_string()));
        settle(rt);
    }
}

#[test]
fn issue_113_typing_into_empty_heading_commits_and_undoes_once() {
    let raw = "# \n\nAlpha\n";
    let (_f, mut rt) = live(raw, "h113.md");
    caret(&mut rt, 2);
    typed(&mut rt, "T");
    assert!(!pending(&rt), "typing into an empty heading must not lock");
    assert_eq!(text(&rt), "# T\n\nAlpha\n");
    typed(&mut rt, "itle");
    assert!(!pending(&rt));
    assert_eq!(text(&rt), "# Title\n\nAlpha\n");
    undo(&mut rt);
    assert_eq!(text(&rt), "# Titl\n\nAlpha\n");
}

#[test]
fn issue_113_ime_commit_into_empty_heading() {
    let raw = "# \n\nAlpha\n";
    let (_f, mut rt) = live(raw, "h113ime.md");
    caret(&mut rt, 2);
    rt.ime(rune::Ime::Preedit("zhong".into(), Some((5, 5)), Vec::new()));
    settle(&mut rt);
    rt.ime(rune::Ime::Commit("中".into()));
    settle(&mut rt);
    assert!(!pending(&rt));
    assert_eq!(text(&rt), "# 中\n\nAlpha\n");
    undo(&mut rt);
    assert_eq!(text(&rt), raw);
}

#[test]
fn issue_114_blank_line_markers_commit_and_undo() {
    for marker in ["-", "*", "+", ">"] {
        let raw = "\n\nAlpha\n";
        let (_f, mut rt) = live(raw, "m114.md");
        caret(&mut rt, 0);
        typed(&mut rt, marker);
        assert!(!pending(&rt), "{marker} on a blank line must not lock");
        assert_eq!(text(&rt), format!("{marker}\n\nAlpha\n"));
        undo(&mut rt);
        assert_eq!(text(&rt), raw, "one undo restores {marker}");
        redo(&mut rt);
        assert_eq!(text(&rt), format!("{marker}\n\nAlpha\n"));
    }
    let raw = "\n\nAlpha\n";
    let (_f, mut rt) = live(raw, "o114.md");
    caret(&mut rt, 0);
    typed(&mut rt, "1.");
    assert!(!pending(&rt));
    assert_eq!(text(&rt), "1.\n\nAlpha\n");
    typed(&mut rt, " item");
    assert!(!pending(&rt));
    assert_eq!(text(&rt), "1. item\n\nAlpha\n");
}

#[test]
fn issue_114_paste_marker_on_blank_line() {
    let raw = "\n\nAlpha\n";
    let (_f, mut rt) = live(raw, "p114.md");
    caret(&mut rt, 0);
    rt.paste("-");
    settle(&mut rt);
    assert!(!pending(&rt));
    assert_eq!(text(&rt), "-\n\nAlpha\n");
    undo(&mut rt);
    assert_eq!(text(&rt), raw);
}

#[test]
fn issue_115_complete_and_paste_inline_syntax() {
    let raw = "Alpha beta\n";
    let (_f, mut rt) = live(raw, "i115.md");
    caret(&mut rt, 10);
    typed(&mut rt, "**b**");
    assert!(!pending(&rt), "closing bold delimiter must not lock");
    assert_eq!(text(&rt), "Alpha beta**b**\n");
    undo(&mut rt);
    assert_eq!(text(&rt), "Alpha beta**b*\n");

    for (typed_text, want) in [("*s*", "Alpha beta*s*\n"), ("`s`", "Alpha beta`s`\n"), ("~~s~~", "Alpha beta~~s~~\n"), ("[a](b)", "Alpha beta[a](b)\n")] {
        let (_f, mut rt) = live(raw, "i115b.md");
        caret(&mut rt, 10);
        typed(&mut rt, typed_text);
        assert!(!pending(&rt), "{typed_text}");
        assert_eq!(text(&rt), want);
    }

    for pasted in ["**bold**", " `x`", "[a](b)"] {
        let (_f, mut rt) = live(raw, "p115.md");
        caret(&mut rt, 10);
        rt.paste(pasted);
        settle(&mut rt);
        assert!(!pending(&rt), "paste {pasted}");
        assert_eq!(text(&rt), format!("Alpha beta{pasted}\n"));
        undo(&mut rt);
        assert_eq!(text(&rt), raw);
    }
    let (_f, mut rt) = live("Alpha\n", "p115h.md");
    caret(&mut rt, 0);
    rt.paste("# ");
    settle(&mut rt);
    assert!(!pending(&rt));
    assert_eq!(text(&rt), "# Alpha\n");
}

#[test]
fn issue_119_pipe_in_table_cell_is_escaped_without_lock() {
    let raw = "| A | B |\n| --- | --- |\n| one | two |\n";
    let (_f, mut rt) = live(raw, "t119.md");
    let addr = {
        let view = &rt.state.active_doc().unwrap().live.as_ref().unwrap().view;
        nomder_core::live_edit::CellAddress {
            table_start: view.tables[0].source.start,
            row: nomder_core::table_edit::Row::Body(0),
            column: 0,
        }
    };
    let k = format!("live-table-cell-{}-{}-{}", addr.table_start, 1, addr.column);
    rt.click(&k);
    settle(&mut rt);
    key(&mut rt, Key::End);
    settle(&mut rt);
    assert!(rt.state.active_doc().unwrap().live.as_ref().unwrap().cell.is_some(), "cell editor active");
    typed(&mut rt, "|");
    assert!(!pending(&rt), "pipe must not lock the cell");
    assert_eq!(text(&rt), "| A | B |\n| --- | --- |\n| one\\| | two |\n");
    undo(&mut rt);
    assert_eq!(text(&rt), raw);
}

#[test]
fn issue_124_link_inserts_at_empty_list_item_with_fragment() {
    let raw = "## Index\n- [First](#first) - first\n- [Second](#second) - second\n- \n\n## First\n";
    let f = Fixture::new();
    let p = f.file("l124.md", raw);
    let mut rt = runtime(&[p]);
    rt.click("mode-editor");
    settle(&mut rt);
    let at = raw.find("\n- \n").unwrap() + 3;
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(at));
    settle(&mut rt);
    rt.click("format-link");
    settle(&mut rt);
    assert!(rt.find("format-insert-dialog").is_some(), "dialog should open on an empty list item");
    rt.update(|s, _| {
        s.formatting.insert.label = rune::TextEdit::new("Label");
        s.formatting.insert.destination = rune::TextEdit::new("#first");
    });
    rt.click("format-insert-submit");
    settle(&mut rt);
    let want = "## Index\n- [First](#first) - first\n- [Second](#second) - second\n- [Label](<#first>)\n\n## First\n";
    assert_eq!(text(&rt), want);
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().undo());
    assert_eq!(text(&rt), raw);
}

#[test]
fn issue_124_link_inserts_at_empty_list_item_in_live_edit_and_split() {
    let raw = "## Index\n- [First](#first) - first\n- [Second](#second) - second\n- \n\n## First\n";
    for mode in ["mode-live", "mode-split"] {
        let f = Fixture::new();
        let p = f.file("l124m.md", raw);
        let mut rt = runtime(&[p]);
        rt.click(mode);
        settle(&mut rt);
        let at = raw.find("\n- \n").unwrap() + 3;
        rt.update(|s, _| {
            let d = s.active_doc_mut().unwrap();
            d.editor_mut().set_caret(at);
            d.sync_live();
        });
        settle(&mut rt);
        rt.click("format-link");
        settle(&mut rt);
        assert!(rt.find("format-insert-dialog").is_some(), "{mode}: dialog should open");
        rt.update(|s, _| {
            s.formatting.insert.label = rune::TextEdit::new("Label");
            s.formatting.insert.destination = rune::TextEdit::new("#second");
        });
        rt.click("format-insert-submit");
        settle(&mut rt);
        assert_eq!(text(&rt), "## Index\n- [First](#first) - first\n- [Second](#second) - second\n- [Label](<#second>)\n\n## First\n", "{mode}");
        rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().undo());
        assert_eq!(text(&rt), raw, "{mode} undo");
    }
}

#[test]
fn issue_124_nested_empty_list_item_inserts_link_in_source_split_and_live_edit() {
    let raw = "- parent\n  - \n\nAfter\n";
    let at = raw.find("  - ").unwrap() + 4;
    assert_eq!(at, 13);
    for mode in ["mode-editor", "mode-split", "mode-live"] {
        for dest in ["#target", "https://example.test/doc"] {
            let f = Fixture::new();
            let p = f.file("l124_nested.md", raw);
            let mut rt = runtime(&[p]);
            rt.click(mode);
            settle(&mut rt);
            rt.update(|s, _| {
                let d = s.active_doc_mut().unwrap();
                d.editor_mut().set_caret(at);
                d.sync_live();
            });
            settle(&mut rt);
            rt.click("format-link");
            settle(&mut rt);
            assert!(
                rt.find("format-insert-dialog").is_some(),
                "{mode} ({dest}): dialog should open on nested empty list slot"
            );
            rt.update(|s, _| {
                s.formatting.insert.label = rune::TextEdit::new("Label");
                s.formatting.insert.destination = rune::TextEdit::new(dest);
            });
            rt.click("format-insert-submit");
            settle(&mut rt);
            let want = format!("- parent\n  - [Label](<{dest}>)\n\nAfter\n");
            assert_eq!(text(&rt), want, "{mode} ({dest})");
            rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().undo());
            assert_eq!(text(&rt), raw, "{mode} ({dest}) undo");
            rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().redo());
            assert_eq!(text(&rt), want, "{mode} ({dest}) redo");
        }
    }
}

#[test]
fn issue_124_protected_contexts_still_refuse_links() {
    use nomder_core::formatting::insert;
    // Caret inside a non-empty item's marker, code fence and indented code stay refused.
    assert!(insert::plain_selection("- item\n", [1, 1]).is_err());
    assert!(insert::plain_selection("```\n- \n```\n", [6, 6]).is_err());
    assert!(insert::plain_selection("    - \n", [6, 6]).is_err());
    assert!(insert::plain_selection("- \n", [0, 0]).is_err());
}

#[test]
fn issue_119_backslash_then_pipe_and_cell_inline_completion() {
    let raw = "| A | B |\n| --- | --- |\n| one | two |\n";
    let (_f, mut rt) = live(raw, "t119b.md");
    let start = rt.state.active_doc().unwrap().live.as_ref().unwrap().view.tables[0].source.start;
    let k = format!("live-table-cell-{start}-1-0");
    rt.click(&k);
    settle(&mut rt);
    key(&mut rt, Key::End);
    settle(&mut rt);
    typed(&mut rt, "\\|");
    assert!(!pending(&rt));
    assert_eq!(text(&rt), "| A | B |\n| --- | --- |\n| one\\| | two |\n");
    undo(&mut rt);
    assert_eq!(text(&rt), "| A | B |\n| --- | --- |\n| one\\ | two |\n");
    undo(&mut rt);
    assert_eq!(text(&rt), raw);
}
