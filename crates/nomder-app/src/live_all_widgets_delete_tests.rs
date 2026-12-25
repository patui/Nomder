//! #148: real Live Edit surface (native field + canonical source + Undo
//! history + clipboard) deleting every block widget kind.
use crate::menu_tests::{Fixture, runtime, settle};
use crate::workspace::live_edit::InputTarget;
use rune::{Key, KeyEvent, Mods};

const CMD: Mods = Mods { ctrl: true, cmd: true, ..Mods::NONE };
const DOC: &str = "# Title\n\nIntro **bold** text.\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n![alt](img.png)\n\n---\n\n$$\nx^2\n$$\n\n```mermaid\ngraph TD; A-->B\n```\n\n```rust\nlet a = 1;\n```\n\n> quote\n\n- [ ] task\n\nTail\n";

/// Native selection change (as Rune reports it), then the selection sync.
fn select(rt: &mut rune::Runtime<crate::workspace::State>, a: usize, b: usize) {
    rt.update(|s, _| {
        let target = InputTarget::bind(s.active_doc().unwrap()).unwrap();
        s.active_doc_mut().unwrap().live.as_mut().unwrap().field.set_selection(a, b);
        s.live_selection(target);
    });
    settle(rt);
}
fn text(rt: &rune::Runtime<crate::workspace::State>) -> String {
    rt.state.active_doc().unwrap().editor().text.clone()
}
fn undo_redo(rt: &mut rune::Runtime<crate::workspace::State>, before: &str, after: &str) {
    rt.key(KeyEvent { key: Key::Command('z'), mods: CMD });
    settle(rt);
    assert_eq!(text(rt), before, "one Undo restores the exact source");
    rt.key(KeyEvent { key: Key::Command('z'), mods: Mods { shift: true, ..CMD } });
    settle(rt);
    assert_eq!(text(rt), after, "one Redo reapplies the exact source");
    rt.key(KeyEvent { key: Key::Command('z'), mods: CMD });
    settle(rt);
    assert_eq!(text(rt), before);
}
fn anchors(rt: &rune::Runtime<crate::workspace::State>) -> Vec<usize> {
    let v = &rt.state.active_doc().unwrap().live.as_ref().unwrap().view;
    let mut a: Vec<usize> = v.tables.iter().map(|t| t.anchor)
        .chain(v.images.iter().map(|i| i.anchor))
        .chain(v.lines.iter().filter(|l| l.kind == nomder_core::live_edit::LineKind::Rule).map(|l| l.body_start))
        .chain(v.math_objects.iter().map(|m| m.anchor))
        .chain(v.diagram_objects.iter().map(|d| d.anchor))
        .collect();
    a.sort();
    a
}

#[test]
fn live_surface_deletes_each_widget_by_selection_backspace_delete_and_cut_with_one_undo() {
    let f = Fixture::new();
    let path = f.file("Widgets.md", DOC);
    let mut rt = runtime(std::slice::from_ref(&path));
    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);
    rt.click("mode-live");
    settle(&mut rt);
    let widgets = ["| a | b |\n|---|---|\n| 1 | 2 |", "![alt](img.png)", "---", "$$\nx^2\n$$", "```mermaid\ngraph TD; A-->B\n```"];
    assert_eq!(anchors(&rt).len(), widgets.len());
    for (i, w) in widgets.iter().enumerate() {
        let without = DOC.replacen(&format!("\n\n{w}\n"), "\n\n", 1);
        // 1. Select the widget row (Shift+Down over it) and press Delete.
        let at = anchors(&rt)[i];
        select(&mut rt, at, at + 1);
        rt.key(KeyEvent::from(Key::Delete));
        settle(&mut rt);
        assert_eq!(text(&rt), without, "select+Delete {w:?}");
        assert!(rt.state.status.is_empty(), "{:?}", rt.state.status);
        undo_redo(&mut rt, DOC, &without);
        // 2. Backspace on the row right after the widget.
        let at = anchors(&rt)[i];
        select(&mut rt, at + 1, at + 1);
        rt.key(KeyEvent::from(Key::Backspace));
        settle(&mut rt);
        assert_eq!(text(&rt), without, "Backspace after {w:?}");
        undo_redo(&mut rt, DOC, &without);
        // 3. Delete at the end of the row right before the widget.
        let at = anchors(&rt)[i];
        select(&mut rt, at - 1, at - 1);
        rt.key(KeyEvent::from(Key::Delete));
        settle(&mut rt);
        assert_eq!(text(&rt), without, "Delete before {w:?}");
        undo_redo(&mut rt, DOC, &without);
        // 4. Caret on the widget row, Backspace.
        let at = anchors(&rt)[i];
        select(&mut rt, at, at);
        rt.key(KeyEvent::from(Key::Backspace));
        settle(&mut rt);
        assert_eq!(text(&rt), without, "Backspace on {w:?}");
        undo_redo(&mut rt, DOC, &without);
        // 5. Blank row above through the row below; Cut carries the Markdown.
        board.set_content(rune::ClipboardContent::new("KEEP"));
        let at = anchors(&rt)[i];
        select(&mut rt, at - 1, at + 1);
        rt.key(KeyEvent { key: Key::Command('x'), mods: CMD });
        settle(&mut rt);
        let cut = DOC.replacen(&format!("\n\n{w}\n\n"), "\n\n", 1);
        assert_eq!(text(&rt), cut, "Cut {w:?}");
        assert!(board.content().unwrap().text().contains(w), "{w:?} {:?}", board.content().unwrap().text());
        undo_redo(&mut rt, DOC, &cut);
    }
    // Select-all across every widget kind empties the document in one step.
    rt.key(KeyEvent { key: Key::Command('a'), mods: CMD });
    settle(&mut rt);
    rt.key(KeyEvent::from(Key::Delete));
    settle(&mut rt);
    assert_eq!(text(&rt), "");
    undo_redo(&mut rt, DOC, "");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), DOC, "nothing saved implicitly");
}

#[test]
fn live_surface_partial_code_cut_stays_refused_and_unchanged() {
    let f = Fixture::new();
    let path = f.file("Code.md", DOC);
    let mut rt = runtime(std::slice::from_ref(&path));
    rt.click("mode-live");
    settle(&mut rt);
    let (start, mid) = {
        let v = &rt.state.active_doc().unwrap().live.as_ref().unwrap().view;
        (v.visible.find("quote").unwrap() + 2, v.code_blocks.iter().find(|c| c.language == "rust").unwrap().visible.start + 3)
    };
    select(&mut rt, mid, start);
    rt.key(KeyEvent::from(Key::Delete));
    settle(&mut rt);
    assert_eq!(text(&rt), DOC);
    assert!(!rt.state.status.is_empty());
}
