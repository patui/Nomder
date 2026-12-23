use super::*;
use crate::menu_tests::{Fixture, runtime, settle};

#[test]
fn source_button_round_trips_reversed_selection_and_preserves_saved_bytes() {
    let fixture = Fixture::new();
    let source = fixture.file("format.md", "Alpha\r\n\r\nUnchanged");
    let mut rt = runtime(&[source.clone()]);
    rt.click("mode-split");
    settle(&mut rt);
    let id = rt.state.active_id().unwrap();
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_selection(5, 0));
    settle(&mut rt);
    rt.click("format-bold");
    settle(&mut rt);
    let editor = rt.state.active_doc().unwrap().editor();
    assert_eq!(editor.text, "**Alpha**\r\n\r\nUnchanged");
    assert_eq!((editor.anchor, editor.focus), (7, 2));
    assert_eq!(rt.state.active_id(), Some(id));
    assert_eq!(std::fs::read(&source).unwrap(), b"Alpha\r\n\r\nUnchanged");
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().undo());
    assert_eq!(rt.state.active_doc().unwrap().editor().text, "Alpha\r\n\r\nUnchanged");
    assert_eq!(rt.state.active_doc().unwrap().editor().range(), (0, 5));
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().redo());
    assert_eq!(rt.state.active_doc().unwrap().editor().text, "**Alpha**\r\n\r\nUnchanged");
}

#[test]
fn an_old_menu_cannot_modify_a_tab_after_switching_away_and_back() {
    let fixture = Fixture::new();
    let a = fixture.file("alpha.md", "Alpha");
    let b = fixture.file("bravo.md", "Bravo");
    let mut rt = runtime(&[a, b]);
    rt.click("mode-editor");
    settle(&mut rt);
    let active = rt.state.active_id().unwrap();
    let other = rt.state.docs.iter().find(|doc| doc.path.is_some() && doc.id != active).unwrap().id;
    rt.update(|s, tx| {
        s.active_doc_mut().unwrap().editor_mut().set_selection(0, 5);
        let target = s.format_target().unwrap();
        s.activate_tab(other);
        s.activate_tab(active);
        s.format_from_menu(target, Action::Bold, tx);
    });
    assert_eq!(rt.state.active_doc().unwrap().editor().text, "Bravo");
    assert!(!rt.state.active_doc().unwrap().dirty());
    assert!(rt.state.formatting.notice.is_some());
}

#[test]
fn no_selection_inserts_a_starter_or_expands_a_native_word_and_preserves_secondary_carets() {
    let fixture = Fixture::new();
    let source = fixture.file("words.md", "Alpha Bravo");
    let mut rt = runtime(&[source]);
    rt.click("mode-editor");
    settle(&mut rt);
    let id = rt.state.active_id().unwrap();
    rt.update(|s, tx| {
        s.active_doc_mut().unwrap().editor_mut().set_caret(5);
        s.format_source(id, Action::Bold, tx);
        let editor=s.active_doc_mut().unwrap().editor_mut();
        assert_eq!(editor.text, "Alpha**text** Bravo");
        assert_eq!(&editor.text[editor.range().0..editor.range().1], "text");
        editor.undo();
        assert_eq!(editor.text,"Alpha Bravo");
        s.active_doc_mut().unwrap().editor_mut().set_caret(2);
        s.format_source(id, Action::Bold, tx);
        let editor = s.active_doc_mut().unwrap().editor_mut();
        assert_eq!(editor.text, "**Alpha** Bravo");
        editor.set_caret(3);
        assert!(editor.add_caret(12));
        s.format_source(id, Action::Italic, tx);
        let editor = s.active_doc().unwrap().editor();
        assert_eq!(editor.text, "**Alpha** Bravo");
        assert!(editor.has_extra_carets());
    });
}


#[test]
fn pure_preview_never_mounts_format_wrapper_or_hidden_toolbar() {
    let fixture = Fixture::new();
    let source = fixture.file("preview.md", "# Preview\n\nText.");
    let mut rt = runtime(&[source]);
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Preview);
    assert!(rt.find("format-document").is_none());
    assert!(rt.find("markdown-format-toolbar").is_none());
    rt.click("mode-split");
    settle(&mut rt);
    assert!(rt.find("format-document").is_some());
    assert!(rt.find("format-bold").is_some());
    rt.click("mode-preview");
    settle(&mut rt);
    assert!(rt.find("format-document").is_none());
    assert!(rt.find("markdown-format-toolbar").is_none());
}

#[test]
fn task_on_blank_line_after_list_inserts_marker_and_undoes() {
    let fixture = Fixture::new();
    let original = "- [x] 天气不错\n\n\n\n## 1. 目标与范围\n";
    let source = fixture.file("list-tail.md", original);
    let mut rt = runtime(&[source.clone()]);
    rt.click("mode-editor");
    settle(&mut rt);
    let id = rt.state.active_id().unwrap();
    rt.update(|s, tx| {
        let text = s.active_doc().unwrap().editor().text.clone();
        let at = text.find("\n\n\n##").unwrap() + 1;
        s.active_doc_mut().unwrap().editor_mut().set_caret(at);
        s.format_source(id, Action::Task, tx);
        let editor = s.active_doc().unwrap().editor();
        assert_eq!(editor.text, "- [x] 天气不错\n\n- [ ] \n\n## 1. 目标与范围\n");
        assert!(s.formatting.notice.is_none());
        s.active_doc_mut().unwrap().editor_mut().undo();
        assert_eq!(s.active_doc().unwrap().editor().text, original);
        s.active_doc_mut().unwrap().editor_mut().set_caret(at);
        s.format_source(id, Action::TaskChecked, tx);
        assert_eq!(s.active_doc().unwrap().editor().text, "- [x] 天气不错\n\n- [x] \n\n## 1. 目标与范围\n");
    });
    rt.click("format-task");
    settle(&mut rt);
    assert_eq!(std::fs::read(&source).unwrap(), original.as_bytes());
}

#[test]
fn task_on_blank_line_before_rule_inserts_marker_and_undoes() {
    let fixture = Fixture::new();
    let original = "**关联事项**\n\n\n---\n";
    let source = fixture.file("blank-before-rule.md", original);
    let mut rt = runtime(&[source.clone()]);
    rt.click("mode-editor");
    settle(&mut rt);
    let id = rt.state.active_id().unwrap();
    rt.update(|s, tx| {
        let text = s.active_doc().unwrap().editor().text.clone();
        let at = text.find("\n\n---").unwrap() + 1;
        s.active_doc_mut().unwrap().editor_mut().set_caret(at);
        s.format_source(id, Action::Task, tx);
        assert_eq!(s.active_doc().unwrap().editor().text, "**关联事项**\n\n- [ ] \n---\n");
        assert!(s.formatting.notice.is_none());
        s.active_doc_mut().unwrap().editor_mut().undo();
        assert_eq!(s.active_doc().unwrap().editor().text, original);
    });
    assert_eq!(std::fs::read(&source).unwrap(), original.as_bytes());

    let blocked = fixture.file("text-before-paragraph.md", "Alpha\nOutside\n");
    let mut rt = runtime(&[blocked.clone()]);
    rt.click("mode-editor");
    settle(&mut rt);
    let id = rt.state.active_id().unwrap();
    rt.update(|s, tx| {
        s.active_doc_mut().unwrap().editor_mut().set_caret(0);
        s.format_source(id, Action::Quote, tx);
        assert_eq!(s.active_doc().unwrap().editor().text, "Alpha\nOutside\n");
        assert!(s.formatting.notice.is_some());
    });
    assert_eq!(std::fs::read(&blocked).unwrap(), b"Alpha\nOutside\n");
}

#[test]
fn list_enter_is_one_undo_and_falls_back_for_ineligible_editor_contexts() {
    let fixture=Fixture::new();
    let source=fixture.file("list.md","- First\r\n- [x] Done");
    let mut rt=runtime(&[source.clone()]);
    rt.click("mode-editor");settle(&mut rt);
    let id=rt.state.active_id().unwrap();
    rt.update(|s,tx|{
        let len=s.active_doc().unwrap().editor().text.len();
        s.active_doc_mut().unwrap().editor_mut().set_caret(len);
        assert!(s.run_list_enter(id,tx));
        let editor=s.active_doc_mut().unwrap().editor_mut();
        assert_eq!(editor.text,"- First\r\n- [x] Done\r\n- [ ] ");
        editor.undo();assert_eq!(editor.text,"- First\r\n- [x] Done");
        editor.set_selection(2,7);
        assert!(!s.run_list_enter(id,tx));
        let doc=s.active_doc_mut().unwrap();doc.editor_mut().set_caret(len);doc.disk_changed=true;
        assert!(!s.run_list_enter(id,tx));
        assert_eq!(s.active_doc().unwrap().editor().text,"- First\r\n- [x] Done");
    });
    assert_eq!(std::fs::read(source).unwrap(),b"- First\r\n- [x] Done");
}
