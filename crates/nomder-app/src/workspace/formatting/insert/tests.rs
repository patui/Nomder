use super::*;
use crate::menu_tests::{Fixture, runtime, settle};
use rune::{FileDialogKind, Key};

/// Opens an insertion command from its direct toolbar button. The "More ▾" menu
/// that previously hosted these entries is hidden for now (#42).
fn menu(rt: &mut rune::Runtime<State>, key: &str) {
    let direct = match key {
        "format-menu-insert-link" => "format-link",
        "format-menu-insert-image" => "format-image",
        "format-menu-insert-rule" => "format-rule",
        other => panic!("no direct toolbar button for {other}"),
    };
    assert!(rt.find("format-menu-trigger").is_none(), "hidden More entry is rendered");
    assert!(rt.find(direct).is_some(), "missing {direct}");
    rt.click(direct);
    settle(rt);
}

#[test]
fn native_reference_dialog_cancel_one_undo_and_stale_tab_protection() {
    let fixture = Fixture::new();
    let original = fixture.file("insert-link.md", "First\r\n\r\nUnchanged");
    let another = fixture.file("other.md", "Other");
    let mut rt = runtime(&[another, original.clone()]);
    rt.click("mode-split");
    settle(&mut rt);
    let id = rt.state.active_id().unwrap();
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_selection(5, 0));
    menu(&mut rt, "format-menu-insert-link");
    assert!(rt.find("format-insert-dialog").is_some());
    assert_eq!(rt.state.formatting.insert.label.text, "First");
    rt.update(|s, _| s.active_doc_mut().unwrap().refresh_markdown());
    assert!(rt.state.insertion_dialog().is_some(), "render-only publication should not discard a form");
    rt.key(Key::Escape.into());
    settle(&mut rt);
    assert!(rt.find("format-insert-dialog").is_none());
    assert_eq!(rt.state.active_doc().unwrap().editor().text, "First\r\n\r\nUnchanged");
    assert!(!rt.state.active_doc().unwrap().dirty());
    assert_eq!(std::fs::read(&original).unwrap(), b"First\r\n\r\nUnchanged");

    menu(&mut rt, "format-menu-insert-link");
    rt.update(|s, _| s.formatting.insert.destination = TextEdit::new("javascript:open()"));
    rt.click("format-insert-submit");
    settle(&mut rt);
    assert!(rt.find("format-insert-error").is_some());
    assert!(!rt.state.active_doc().unwrap().dirty());
    rt.update(|s, _| s.formatting.insert.destination = TextEdit::new("https://example.test/a?x=1&y=2"));
    rt.click("format-insert-submit");
    settle(&mut rt);
    let expected = "[First](<https://example.test/a?x=1\\&y=2>)\r\n\r\nUnchanged";
    assert_eq!(rt.state.active_doc().unwrap().editor().text, expected);
    assert_eq!(std::fs::read(&original).unwrap(), b"First\r\n\r\nUnchanged");
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().undo());
    assert_eq!(rt.state.active_doc().unwrap().editor().text, "First\r\n\r\nUnchanged");
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().redo());
    assert_eq!(rt.state.active_doc().unwrap().editor().text, expected);

    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(expected.len()));
    menu(&mut rt, "format-menu-insert-image");
    let serial = rt.state.insertion_dialog().unwrap().serial;
    rt.update(|s, tx| {
        let other = s.docs.iter().find(|d| d.id != id && d.path.is_some()).unwrap().id;
        assert!(s.activate_tab(other));
        assert!(s.activate_tab(id));
        s.submit_insert(serial, tx);
    });
    assert_eq!(rt.state.active_doc().unwrap().editor().text, expected);
    assert!(rt.state.insertion_dialog().is_none());
}

#[test]
fn native_picker_fills_only_and_rule_preserves_source() {
    let fixture = Fixture::new();
    let original = fixture.file("insert-local.md", "First\r\n\r\nUnchanged");
    let svg = fixture.file("Local (one).svg", r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"/>"#);
    let mut rt = runtime(&[original.clone()]);
    rt.click("mode-editor");
    settle(&mut rt);
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(7));
    menu(&mut rt, "format-menu-insert-image");
    rt.click("format-insert-browse");
    assert_eq!(rt.file_dialog().unwrap().0, FileDialogKind::Open);
    rt.resolve_file_dialog(Some(svg)).unwrap();
    settle(&mut rt);
    assert_eq!(rt.state.formatting.insert.destination.text, "Local (one).svg");
    assert!(!rt.state.active_doc().unwrap().dirty(), "picker inserted before explicit consent");
    rt.click("format-insert-cancel");
    settle(&mut rt);
    menu(&mut rt, "format-menu-insert-rule");
    assert_eq!(rt.state.active_doc().unwrap().editor().text, "First\r\n\r\n---\r\n\r\nUnchanged");
    assert_eq!(std::fs::read(&original).unwrap(), b"First\r\n\r\nUnchanged");
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().undo());
    assert_eq!(rt.state.active_doc().unwrap().editor().text, "First\r\n\r\nUnchanged");
}

#[cfg(unix)]
#[test]
fn local_path_or_picker_does_not_accept_a_symlink_outside_the_document_folder() {
    let owner = Fixture::new();
    let outside = Fixture::new();
    let note = owner.file("note.md", "");
    let external = outside.file("external.svg", "<svg/>");
    let picked = owner.0.join("redirect.svg");
    std::os::unix::fs::symlink(external, &picked).unwrap();
    assert!(picker_path(&owner.0, &picked).is_err());
    assert!(local_file(Some(&note), "redirect.svg", Kind::Image).is_err());
    assert!(local_file(Some(&note), "redirect.svg", Kind::Link).is_err());
}

#[test]
fn wide_toolbar_direct_controls_use_same_verified_source_transactions() {
    let fixture=Fixture::new();
    let path=fixture.file("toolbar-direct.md","Alpha\n\nBeta");
    let mut rt=runtime(&[path.clone()]);
    rt.click("mode-editor");settle(&mut rt);
    for key in ["format-heading-trigger","format-link","format-image","format-rule"]{
        assert!(rt.find(key).is_some(),"missing {key}");
    }
    // #42: the More and Table entries are hidden for now; their features stay implemented.
    for key in ["format-menu-trigger","table-actions-trigger"]{
        assert!(rt.find(key).is_none(),"hidden toolbar entry {key} is rendered");
    }
    rt.key(rune::KeyEvent{key:rune::Key::Function(6),mods:rune::Mods::NONE});settle(&mut rt);
    assert!(rt.elements().iter().any(|e|e.key.as_deref()==Some("format-visibility")&&e.focused),"F6 did not move focus to the visible toolbar toggle");
    rt.update(|s,_|s.active_doc_mut().unwrap().editor_mut().set_caret(0));
    rt.click("format-heading-trigger");settle(&mut rt);
    assert!(rt.find("format-heading-h2").is_some());
    rt.click("format-heading-h2");settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().editor().text,"## Alpha\n\nBeta");
    rt.update(|s,_|s.active_doc_mut().unwrap().editor_mut().undo());
    assert_eq!(rt.state.active_doc().unwrap().editor().text,"Alpha\n\nBeta");
    rt.update(|s,_|s.active_doc_mut().unwrap().editor_mut().set_selection(5,0));
    rt.click("format-link");settle(&mut rt);
    assert_eq!(rt.state.formatting.insert.label.text,"Alpha");
    rt.click("format-insert-cancel");settle(&mut rt);
    rt.click("format-image");settle(&mut rt);
    assert!(rt.state.insertion_dialog().is_some());
    rt.click("format-insert-cancel");settle(&mut rt);
    rt.update(|s,_|s.active_doc_mut().unwrap().editor_mut().set_caret(6));
    rt.click("format-rule");settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().editor().text,"Alpha\n\n---\n\nBeta");
    rt.update(|s,_|s.active_doc_mut().unwrap().editor_mut().undo());
    assert_eq!(rt.state.active_doc().unwrap().editor().text,"Alpha\n\nBeta");
    assert_eq!(std::fs::read(path).unwrap(),b"Alpha\n\nBeta");
}

#[test]
fn template_buttons_insert_native_undoable_source_without_saving() {
    let fixture=Fixture::new();
    let path=fixture.file("block-template.md","First\n\nLast\n");
    let mut rt=crate::app::build().with_state(State::default())
        .headless_runtime((1440.,900.),rune::Env::new(false,1.0));
    rt.update(|s,_|s.open(&[path.clone()]));rt.frame(0.);
    rt.click("mode-split");settle(&mut rt);
    for (key,marker,needle) in [
        ("format-code-block","code","```text"),
        ("format-math","x^2","$$"),
        ("format-mermaid","Start","flowchart TD"),
    ] {
        rt.update(|s,_|s.active_doc_mut().unwrap().editor_mut().set_caret(6));
        assert!(rt.find(key).is_some(),"missing {key}");
        rt.click(key);settle(&mut rt);
        let editor=rt.state.active_doc().unwrap().editor();
        assert!(editor.text.contains(needle),"{}: {:?}",key,editor.text);
        assert_eq!(editor.selected(),marker);
        assert_eq!(std::fs::read(&path).unwrap(),b"First\n\nLast\n");
        rt.update(|s,_|s.active_doc_mut().unwrap().editor_mut().undo());
        assert_eq!(rt.state.active_doc().unwrap().editor().text,"First\n\nLast\n");
    }
}

#[test]
fn table_button_opens_grid_picker_and_inserts_one_undoable_table() {
    let fixture=Fixture::new();
    let path=fixture.file("table-grid.md","First\n\nLast\n");
    let mut rt=crate::app::build().with_state(State::default())
        .headless_runtime((1440.,900.),rune::Env::new(false,1.0));
    rt.update(|s,_|s.open(&[path.clone()]));rt.frame(0.);
    rt.click("mode-split");settle(&mut rt);
    rt.update(|s,_|s.active_doc_mut().unwrap().editor_mut().set_caret(6));
    assert!(rt.find("format-table").is_some(),"missing format-table");
    rt.click("format-table");settle(&mut rt);
    assert!(rt.state.table_grid_picker().is_some(),"Table button opens the grid picker");
    assert!(rt.find("table-grid-cell-10-10").is_some(),"default 10 x 10 grid");
    assert!(rt.find("table-grid-cell-11-1").is_none());
    assert_eq!(rt.state.active_doc().unwrap().editor().text,"First\n\nLast\n","opening does not edit");
    // Toggle closes without editing.
    rt.click("format-table");settle(&mut rt);
    assert!(rt.state.table_grid_picker().is_none());
    rt.click("format-table");settle(&mut rt);
    let serial=rt.state.table_grid_picker().unwrap().serial;
    rt.update(|s,tx|s.hover_table_grid(serial,Some((6,4))));settle(&mut rt);
    rt.click("table-grid-cell-6-4");settle(&mut rt);
    assert!(rt.state.table_grid_picker().is_none(),"confirm closes the picker");
    let editor=rt.state.active_doc().unwrap().editor();
    assert_eq!(editor.text,"First\n\n|  |  |  |  |  |  |\n|---|---|---|---|---|---|\n|  |  |  |  |  |  |\n|  |  |  |  |  |  |\n|  |  |  |  |  |  |\n\nLast\n");
    assert_eq!(&editor.text[editor.focus-2..editor.focus],"| ","caret inside the first header cell");
    assert_eq!(std::fs::read(&path).unwrap(),b"First\n\nLast\n");
    rt.update(|s,_|s.active_doc_mut().unwrap().editor_mut().undo());
    assert_eq!(rt.state.active_doc().unwrap().editor().text,"First\n\nLast\n");
    rt.update(|s,_|s.active_doc_mut().unwrap().editor_mut().redo());
    assert!(rt.state.active_doc().unwrap().editor().text.contains("|---|---|---|---|---|---|"));
}

#[test]
fn issue_166_live_edit_table_grid_picker_respects_native_limits() {
    use crate::workspace::formatting::table_grid::grid_size;
    let fixture = Fixture::new();
    // Live Edit: the picker stops at the native 16-column limit, and every
    // offered size inserts a table that renders natively.
    let path = fixture.file("live-grid.md", "Before\n\n");
    let mut rt = crate::app::build().with_state(State::default())
        .headless_runtime((1440., 900.), rune::Env::new(false, 1.0));
    rt.update(|s, _| s.open(&[path.clone()])); rt.frame(0.);
    rt.click("mode-live"); settle(&mut rt);
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(8));
    rt.click("format-table"); settle(&mut rt);
    assert!(rt.state.table_grid_picker().is_some());
    assert_eq!(rt.state.table_grid_limits(), (16, 20));
    let serial = rt.state.table_grid_picker().unwrap().serial;
    rt.update(|s, tx| s.hover_table_grid(serial, Some((20, 2)))); settle(&mut rt);
    assert_eq!(rt.state.table_grid_picker().unwrap().hover, None, "columns past the native limit are not offered");
    rt.update(|s, tx| s.hover_table_grid(serial, Some((16, 2)))); settle(&mut rt);
    assert_eq!(rt.state.table_grid_picker().unwrap().hover, Some((16, 2)));
    assert_eq!(grid_size(Some((16, 2)), rt.state.table_grid_limits()), (16, 10));
    assert!(rt.find("table-grid-cell-16-2").is_some());
    assert!(rt.find("table-grid-cell-17-2").is_none(), "no 17th column in Live Edit");
    // A direct confirmation beyond the native limit is refused without editing.
    rt.update(|s, tx| s.confirm_table_grid(serial, 17, 2, tx)); settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().editor().text, "Before\n\n");
    rt.click("format-table"); settle(&mut rt);
    let serial = rt.state.table_grid_picker().unwrap().serial;
    for (cols, rows) in [(16, 2), (16, 20), (1, 20), (3, 3)] {
        let path = fixture.file(&format!("live-grid-{cols}-{rows}.md"), "Before\n\n");
        rt.update(|s, _| s.open(&[path.clone()])); settle(&mut rt);
        rt.click("mode-live"); settle(&mut rt);
        rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(8));
        rt.click("format-table"); settle(&mut rt);
        let serial = rt.state.table_grid_picker().unwrap().serial;
        rt.update(|s, tx| s.confirm_table_grid(serial, cols, rows, tx)); settle(&mut rt);
        let d = rt.state.active_doc().unwrap();
        let pipes = d.editor().text.lines().next_back().unwrap_or("").matches('|').count();
        assert!(d.editor().text.contains('|'), "{cols}x{rows} inserted: {:?}", d.editor().text);
        let live = d.live.as_ref().unwrap();
        assert_eq!(live.view.tables.len(), 1, "{cols}x{rows} must render natively: {:?} pipes={pipes}", live.view.table_diagnostics);
        assert_eq!(live.view.tables[0].raw.alignment.len(), cols);
    }
    let _ = serial;

    // Source and Split keep the larger 20-column picker range.
    for mode in ["mode-editor", "mode-split"] {
        let path = fixture.file(&format!("wide-{mode}.md"), "Before\n\n");
        rt.update(|s, _| s.open(&[path.clone()])); settle(&mut rt);
        if rt.find(mode).is_some() { rt.click(mode); settle(&mut rt); }
        rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(8));
        rt.click("format-table"); settle(&mut rt);
        assert_eq!(rt.state.table_grid_limits(), (20, 20), "{mode}");
        let serial = rt.state.table_grid_picker().unwrap().serial;
        rt.update(|s, tx| s.confirm_table_grid(serial, 20, 2, tx)); settle(&mut rt);
        let text = rt.state.active_doc().unwrap().editor().text.clone();
        assert_eq!(text.lines().filter(|l| l.starts_with('|')).next().unwrap().matches('|').count(), 21, "{mode}: {text:?}");
        rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().undo());
        assert_eq!(rt.state.active_doc().unwrap().editor().text, "Before\n\n");
    }
}

#[test]
fn picker_receipt_keeps_a_destination_typed_while_the_picker_was_open_and_is_one_shot() {
    let fixture = Fixture::new();
    let original = fixture.file("insert-receipt.md", "First\r\n\r\nUnchanged");
    let svg = fixture.file("Chosen.svg", r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"/>"#);
    let mut rt = runtime(&[original.clone()]);
    rt.click("mode-editor");
    settle(&mut rt);
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(7));
    menu(&mut rt, "format-menu-insert-image");

    // Same-form edit race: the destination typed while the OS picker was open wins.
    rt.click("format-insert-browse");
    assert_eq!(rt.file_dialog().unwrap().0, FileDialogKind::Open);
    rt.update(|s, _| {
        s.formatting.insert.destination = rune::TextEdit::new("typed-while-open.svg");
    });
    rt.resolve_file_dialog(Some(svg.clone())).unwrap();
    settle(&mut rt);
    assert_eq!(rt.state.formatting.insert.destination.text, "typed-while-open.svg");
    assert!(!rt.state.file_picker_is_open(), "a refused reply still releases the picker gate");

    // A fresh deliberate choice fills the destination once.
    rt.update(|s, _| {
        s.formatting.insert.destination = rune::TextEdit::new("");
    });
    rt.click("format-insert-browse");
    rt.resolve_file_dialog(Some(svg)).unwrap();
    settle(&mut rt);
    assert_eq!(rt.state.formatting.insert.destination.text, "Chosen.svg");

    // Boundary: replaying the consumed generation cannot overwrite a later manual edit.
    let serial = rt.state.insertion_dialog().unwrap().serial;
    let generation = rt.state.insert_picker_generation();
    rt.update(|s, _| {
        s.formatting.insert.destination = rune::TextEdit::new("manual-after.svg");
        s.apply_insert_file_picker_result(serial, generation, Kind::Image, Ok(Some("Late.svg".into())));
    });
    assert_eq!(rt.state.formatting.insert.destination.text, "manual-after.svg");

    // Cancel while a picker reply is outstanding releases the gate; the late reply is ignored.
    rt.click("format-insert-browse");
    assert!(rt.state.file_picker_is_open());
    rt.click("format-insert-cancel");
    settle(&mut rt);
    assert!(rt.state.insertion_dialog().is_none());
    assert!(!rt.state.file_picker_is_open(), "closing the dialog releases its picker receipt");
    rt.resolve_file_dialog(Some(original.clone())).unwrap();
    settle(&mut rt);
    assert!(rt.state.insertion_dialog().is_none());
    assert_eq!(rt.state.active_doc().unwrap().editor().text, "First\r\n\r\nUnchanged");
    assert_eq!(std::fs::read(&original).unwrap(), b"First\r\n\r\nUnchanged");
}
