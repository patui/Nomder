use crate::menu_tests::{Fixture, key, runtime, settle};
use crate::workspace::State;
use rune::{Key, KeyEvent, Mods, Runtime};

fn open_find(rt: &mut Runtime<State>) {
    rt.key(KeyEvent {
        key: Key::Command('f'),
        mods: Mods { cmd: true, ctrl: true, ..Mods::NONE },
    });
    settle(rt);
}

fn has_text(rt: &Runtime<State>, needle: &str) -> bool {
    rt.elements().into_iter().any(|e| e.path.contains("copy-frame-") && e.text.as_deref().is_some_and(|t| t.contains(needle)))
}

#[test]
fn code_disclosure_is_independent_and_preserves_source_clipboard_and_find() {
    let fixture = Fixture::new();
    let first = "    needle-例();\r\n\tsecond();\r\n\r\n";
    let source = format!("# Fold note\r\n\r\n```rust\r\n{first}```\r\n\r\n```diff\r\n+still visible\r\n```\r\n");
    let file = fixture.file("code.md", &source);
    let other = fixture.file("other.md", "```txt\nother code stays expanded\n```");
    let mut rt = runtime(&[file.clone(), other]);
    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);
    rt.click("select-1");
    settle(&mut rt);
    assert!(has_text(&rt, "needle-例"));
    assert!(has_text(&rt, "still visible"));
    let old_revision = rt.state.active_doc().unwrap().preview_revision;
    let fold = "fold-code-1-0";
    let before = rt.presented(fold).expect("native code disclosure").0;
    rt.click(fold);
    settle(&mut rt);
    assert!(!has_text(&rt, "needle-例"));
    assert!(has_text(&rt, "still visible"));
    let after = rt.presented(fold).unwrap().0;
    assert!((before[1] - after[1]).abs() <= 1., "header anchor moved");
    assert_eq!(rt.state.active_doc().unwrap().preview_revision, old_revision);
    assert!(!rt.state.active_doc().unwrap().dirty());
    rt.click("copy-code-1-0");
    settle(&mut rt);
    assert_eq!(board.content().unwrap().text(), first);
    assert_eq!(std::fs::read(&file).unwrap(), source.as_bytes());

    rt.click("select-2");
    settle(&mut rt);
    assert!(has_text(&rt, "other code stays expanded"));
    rt.click("select-1");
    settle(&mut rt);
    assert!(!has_text(&rt, "needle-例"), "switching tabs lost the fold");
    rt.click("fold-diff-1-0");
    settle(&mut rt);
    assert!(!has_text(&rt, "still visible"), "diff fold did not close");
    open_find(&mut rt);
    key(&mut rt, Key::Text("needle-例".into()));
    settle(&mut rt);
    rt.click("next");
    settle(&mut rt);
    assert!(has_text(&rt, "needle-例"), "Find must reveal the matching fold");
    assert!(!has_text(&rt, "still visible"), "Find need not unfold an unrelated block");
    assert!(
        rt.find_by_role("button", "Code block expanded to show a search result").is_ok()
    );
    rt.click("close-find");
    settle(&mut rt);
    assert!(!has_text(&rt, "needle-例"), "temporary Find reveal must not discard the fold");
    rt.update(|_, tx| tx.focus(fold, true));
    settle(&mut rt);
    key(&mut rt, Key::Enter);
    settle(&mut rt);
    assert!(has_text(&rt, "needle-例"), "keyboard Toggle must reopen the source");
}

#[test]
fn a_windowed_tail_code_block_folds_and_find_remounts_the_same_identity() {
    let fixture = Fixture::new();
    let mut source = String::from("# Repeat\n\n```text\nkeep first visible\n```\n\n");
    for i in 0..410 {
        source.push_str(&format!("## Section {i}\n\n{}\n\n", "body text ".repeat(18)));
    }
    source.push_str("```txt\n  windowed-omega-code\n\n  second line\n```\n\nEnd after tail.\n");
    let mut rt = runtime(&[fixture.file("windowed.md", &source)]);
    settle(&mut rt);
    assert!(rt.find("vblocks").is_some());
    assert!(rt.find("fold-code-1-1").is_none());
    open_find(&mut rt);
    key(&mut rt, Key::Text("windowed-omega-code".into()));
    settle(&mut rt);
    rt.click("next");
    for _ in 0..6 { settle(&mut rt); }
    assert!(has_text(&rt, "windowed-omega-code"));
    rt.click("close-find");
    settle(&mut rt);
    assert!(rt.find("fold-code-1-1").is_some());
    rt.click("fold-code-1-1");
    settle(&mut rt);
    assert!(!has_text(&rt, "windowed-omega-code"));
    assert!(rt.find("vblocks").is_some());
    open_find(&mut rt);
    key(&mut rt, Key::Text("windowed-omega-code".into()));
    settle(&mut rt);
    rt.click("next");
    for _ in 0..6 { settle(&mut rt); }
    assert!(has_text(&rt, "windowed-omega-code"));
    assert!(rt.find("fold-code-1-1").is_some());
    assert!(rt.find("fold-code-1-0").is_none());
}

#[test]
fn wide_code_remains_horizontally_scrollable_after_fold_and_theme_change() {
    use std::{cell::Cell, rc::Rc};
    let fixture = Fixture::new();
    let source = format!("# Wide\n\n```txt\n{} wide-tail\n```\n", "abcdefghij ".repeat(50));
    let mut rt = runtime(&[fixture.file("wide-code.md", &source)]);
    settle(&mut rt);
    fn position(rt: &mut Runtime<State>, path: &str) -> rune::ScrollPos {
        let seen = Rc::new(Cell::new(None));
        let into = Rc::clone(&seen);
        rt.update(|_, tx| tx.read_scroll_offset(path, move |_: &mut State, pos, _| into.set(pos)));
        rt.frame(0.);
        seen.get().expect("scroll offset for the code body")
    }
    fn current_viewport(rt: &Runtime<State>) -> String {
        rt.elements().into_iter()
            .find(|e| e.key.as_deref() == Some("scroll") && e.path.contains("copy-frame-code-1-0"))
            .expect("expanded code must preserve its horizontal viewport")
            .path
    }
    let before = current_viewport(&rt);
    assert!(position(&mut rt, &before).max[0] > 250.);
    rt.click("fold-code-1-0");
    settle(&mut rt);
    rt.update(|s, _| { let next = !s.is_dark(); s.set_dark(next); });
    settle(&mut rt);
    assert!(!has_text(&rt, "wide-tail"));
    rt.click("fold-code-1-0");
    settle(&mut rt);
    let after = current_viewport(&rt);
    assert!(position(&mut rt, &after).max[0] > 250.);
    rt.update(|_, tx| tx.scroll_to_instant(after.clone(), 180., 0.));
    settle(&mut rt);
    assert!((position(&mut rt, &after).offset[0] - 180.).abs() <= 1.);
}
