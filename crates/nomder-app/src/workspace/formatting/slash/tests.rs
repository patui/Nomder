use super::*;
use crate::menu_tests::{Fixture, runtime, settle};

fn source(rt: &rune::Runtime<State>) -> &str {
    &rt.state.active_doc().unwrap().editor().text
}

fn caret(rt: &mut rune::Runtime<State>, point: usize) {
    rt.click("input");
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(point));
    settle(rt);
}

fn slash(rt: &mut rune::Runtime<State>) {
    rt.key(Key::Text("/".into()).into());
    settle(rt);
}

#[test]
fn slash_is_native_text_esc_preserves_it_and_command_is_one_undo() {
    let f = Fixture::new();
    let path = f.file("slash.md", "First\r\n\r\nLast");
    let mut rt = runtime(&[path.clone()]);
    rt.click("mode-split");
    settle(&mut rt);
    caret(&mut rt, 7);
    slash(&mut rt);
    assert_eq!(source(&rt), "First\r\n/\r\nLast");
    assert!(rt.state.slash_menu().is_some());
    rt.key(Key::Escape.into());
    settle(&mut rt);
    assert!(rt.state.slash_menu().is_none());
    assert_eq!(source(&rt), "First\r\n/\r\nLast");

    rt.update(|s, _| { s.active_doc_mut().unwrap().editor_mut().undo(); });
    assert_eq!(source(&rt), "First\r\n\r\nLast");
    caret(&mut rt, 7);
    slash(&mut rt);
    rt.key(Key::Down.into());
    rt.key(Key::Enter.into());
    settle(&mut rt);
    assert_eq!(source(&rt), "First\r\n\r\n---\r\n\r\nLast");
    assert!(rt.state.slash_menu().is_none());
    assert_eq!(std::fs::read(&path).unwrap(), b"First\r\n\r\nLast");
    rt.update(|s, _| { s.active_doc_mut().unwrap().editor_mut().undo(); });
    assert_eq!(source(&rt), "First\r\n/\r\nLast", "undo restores the user's literal slash");
    assert!(rt.state.slash_menu().is_none(), "undo is not a slash key");
    rt.update(|s, _| { s.active_doc_mut().unwrap().editor_mut().redo(); });
    assert_eq!(source(&rt), "First\r\n\r\n---\r\n\r\nLast");
}

#[test]
fn code_and_paths_are_not_consumed_and_literal_typing_dismisses() {
    let f = Fixture::new();
    let file = f.file("path.md", "First\n\nSecond\n\n```md\n\n```\n");
    let mut rt = runtime(&[file]);
    rt.click("mode-editor");
    settle(&mut rt);
    caret(&mut rt, 3);
    slash(&mut rt);
    assert!(rt.state.slash_menu().is_none());
    assert!(source(&rt).starts_with("Fir/st"));
    let code = source(&rt).find("```md\n").unwrap() + "```md\n".len();
    caret(&mut rt, code);
    slash(&mut rt);
    assert!(rt.state.slash_menu().is_none());
    assert!(source(&rt).contains("```md\n/\n```"));

    let blank = source(&rt).find("\n\nSecond").unwrap() + 1;
    caret(&mut rt, blank);
    slash(&mut rt);
    assert!(rt.state.slash_menu().is_some());
    rt.key(Key::Text("assets/sample.md".into()).into());
    settle(&mut rt);
    assert!(rt.state.slash_menu().is_none());
    assert!(source(&rt).contains("\n/assets/sample.md\nSecond"));
}

#[test]
fn cancelled_reference_and_stale_menu_do_not_remove_the_slash() {
    use rune::TextEdit;
    let f = Fixture::new();
    let other = f.file("other.md", "Other");
    let file = f.file("form.md", "\nLast");
    let mut rt = runtime(&[other, file]);
    rt.click("mode-editor");
    settle(&mut rt);
    caret(&mut rt, 0);
    slash(&mut rt);
    let serial = rt.state.slash_menu().unwrap().serial;
    rt.update(|s, tx| s.pick_slash(serial, "link", tx));
    settle(&mut rt);
    assert!(rt.state.insertion_dialog().is_some());
    assert_eq!(source(&rt), "/\nLast");
    rt.key(Key::Escape.into());
    settle(&mut rt);
    assert!(rt.state.insertion_dialog().is_none());
    assert_eq!(source(&rt), "/\nLast");

    rt.update(|s, _| { s.active_doc_mut().unwrap().editor_mut().undo(); });
    caret(&mut rt, 0);
    slash(&mut rt);
    let serial = rt.state.slash_menu().unwrap().serial;
    rt.update(|s, tx| s.pick_slash(serial, "link", tx));
    rt.update(|s, tx| {
        let form_serial = s.insertion_dialog().unwrap().serial;
        s.formatting.insert.label = TextEdit::new("Reference");
        s.formatting.insert.destination = TextEdit::new("https://example.test/reference");
        s.submit_insert(form_serial, tx);
    });
    assert_eq!(source(&rt), "[Reference](<https://example.test/reference>)\nLast");
    rt.update(|s, _| {
        let e = s.active_doc_mut().unwrap().editor_mut();
        e.undo();
        e.undo();
    });
    caret(&mut rt, 0);
    slash(&mut rt);
    let serial = rt.state.slash_menu().unwrap().serial;
    rt.update(|s, tx| {
        let id = s.active_id().unwrap();
        let other = s.docs.iter().find(|d| d.id != id && d.path.is_some()).unwrap().id;
        assert!(s.activate_tab(other) && s.activate_tab(id));
        s.pick_slash(serial, "rule", tx);
    });
    assert_eq!(source(&rt), "/\nLast");
    assert!(rt.state.slash_menu().is_none());
}

#[test]
fn exact_slot_accepts_only_zero_indent_and_keeps_physical_line_endings() {
    assert!(blank_at("\r\n\r\n", 2));
    assert!(!blank_at("\r\n\r\n", 1));
    assert!(!blank_at("  \r\n", 2));
    let slot = Slot { byte: 2 };
    assert_eq!(slot.source_without_slash("\r\n/\r\n").as_deref(), Some("\r\n\r\n"));
    assert!(slot.source_without_slash("\r\n/abc\r\n").is_none());
}
