//! Preview surfaces are strictly read-only (#252).
//! Covers standalone Preview and Split's preview pane: task checkboxes, undo,
//! formatting shortcuts, replace/drop guards, plus preserved read-only interactions.
use crate::menu_tests::{Fixture, runtime, settle};
use crate::workspace::formatting::editor_commands::{ACTIONS, LINK};
use crate::workspace::{Mode, State};
use rune::{Key, KeyEvent, Mods, Runtime};

fn chord(rt: &mut Runtime<State>, k: char, shift: bool) {
    rt.key(KeyEvent {
        key: Key::Command(k),
        mods: Mods {
            cmd: true,
            ctrl: true,
            shift,
            ..Mods::NONE
        },
    });
    settle(rt);
}

fn click_all_checkboxes(rt: &mut Runtime<State>) -> usize {
    let boxes: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|e| e.role == "checkbox" && !e.exiting)
        .map(|e| e.rect)
        .collect();
    let n = boxes.len();
    for rect in boxes {
        rt.pointer_down(rect[0] + 4., rect[1] + 4.);
        rt.pointer_up(rect[0] + 4., rect[1] + 4.);
        settle(rt);
    }
    n
}

fn source_of(rt: &Runtime<State>) -> String {
    rt.state.active_doc().unwrap().editor().text.clone()
}

fn assert_unchanged(rt: &Runtime<State>, before: &str, rev: u64, label: &str) {
    let d = rt.state.active_doc().unwrap();
    assert_eq!(d.editor().text, before, "{label}: source bytes changed");
    assert_eq!(
        d.editor().content_revision(),
        rev,
        "{label}: content revision / undo history changed"
    );
    assert!(!d.dirty(), "{label}: document became dirty");
}

#[test]
fn preview_and_split_refuse_task_checkbox_mutations_including_nested() {
    let f = Fixture::new();
    let source = "# Tasks\n\n- [ ] Open parent\n  - [x] Nested checked\n  - [ ] Nested open\n- [x] Checked sibling\n";
    let path = f.file("tasks.md", source);
    for mode in ["mode-preview", "mode-split"] {
        let mut rt = runtime(std::slice::from_ref(&path));
        settle(&mut rt);
        rt.click(mode);
        settle(&mut rt);
        let expected = if mode == "mode-preview" {
            Mode::Preview
        } else {
            Mode::Split
        };
        assert_eq!(rt.state.active_doc().unwrap().mode, expected, "{mode}");
        let before = source_of(&rt);
        let rev = rt.state.active_doc().unwrap().editor().content_revision();
        let n = click_all_checkboxes(&mut rt);
        assert!(n >= 4, "{mode}: expected nested task checkboxes, got {n}");
        assert_unchanged(&rt, &before, rev, mode);
    }
}

#[test]
fn preview_undo_redo_shortcuts_do_not_mutate_source() {
    let f = Fixture::new();
    let source = "- [ ] One\n- [x] Two\n";
    let path = f.file("undo.md", source);
    let mut rt = runtime(&[path]);
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Preview);
    let before = source_of(&rt);

    // Build undo history via Document::toggle_task (byte API), then refuse Preview redo/undo.
    rt.update(|s, tx| {
        let d = s.active_doc_mut().unwrap();
        let offset = d.editor().text.find('[').unwrap();
        assert!(d.toggle_task(offset, true));
        d.refresh_markdown();
        let id = d.id;
        s.note_edit(id, tx);
    });
    settle(&mut rt);
    assert_ne!(source_of(&rt), before, "precondition: programmatic toggle works");
    rt.click("mode-editor");
    settle(&mut rt);
    chord(&mut rt, 'z', false);
    settle(&mut rt);
    assert_eq!(source_of(&rt), before);
    rt.click("mode-preview");
    settle(&mut rt);
    let rev_preview = rt.state.active_doc().unwrap().editor().content_revision();
    chord(&mut rt, 'z', true);
    settle(&mut rt);
    assert_unchanged(&rt, &before, rev_preview, "preview redo");
    chord(&mut rt, 'z', false);
    settle(&mut rt);
    assert_unchanged(&rt, &before, rev_preview, "preview undo");
}

#[test]
fn preview_formatting_commands_and_replace_do_not_mutate() {
    let f = Fixture::new();
    let source = "Hello world\n";
    let path = f.file("fmt.md", source);
    let mut rt = runtime(&[path]);
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Preview);
    let before = source_of(&rt);
    let rev = rt.state.active_doc().unwrap().editor().content_revision();
    let id = rt.state.active_id().unwrap();

    rt.update(|s, tx| {
        s.run_editor_command(id, ACTIONS[0], tx);
        s.run_editor_command(id, LINK, tx);
    });
    settle(&mut rt);
    assert_unchanged(&rt, &before, rev, "preview format command");

    chord(&mut rt, 'b', false);
    settle(&mut rt);
    assert_unchanged(&rt, &before, rev, "preview bold shortcut");

    rt.update(|s, tx| {
        s.query.text = "Hello".into();
        s.replace_text.text = "Hi".into();
        s.find_open = true;
        s.replace_open = true;
        s.replace_current(tx);
        s.replace_all(tx);
    });
    settle(&mut rt);
    assert_eq!(source_of(&rt), before, "preview replace must not mutate");
    assert!(!rt.state.active_doc().unwrap().dirty());
}

#[test]
fn preview_preserves_find_outline_code_copy_and_links() {
    let f = Fixture::new();
    let source = concat!(
        "# Jump Here\n\n",
        "FindablePreviewToken once.\n\n",
        "```rust\n",
        "fn demo() {}\n",
        "```\n\n",
        "See [Example](https://example.com/preview-readonly).\n",
    );
    let path = f.file("readonly.md", source);
    let mut rt = runtime(&[path]);
    settle(&mut rt);
    rt.click("mode-preview");
    settle(&mut rt);
    let before = source_of(&rt);
    let rev = rt.state.active_doc().unwrap().editor().content_revision();

    rt.update(|s, _| {
        s.find_open = true;
        s.find_match_case = true;
        s.find_whole_word = true;
        s.query.text = "FindablePreviewToken".into();
    });
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    let hits = rt
        .state
        .preview_search
        .hits(d, "FindablePreviewToken", Default::default());
    assert_eq!(hits.len(), 1, "Preview Find must still match");

    assert!(!d.outline.is_empty());
    let heading_key = format!("heading-{}-0", d.id);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some(heading_key.as_str())),
        "Preview heading landmark mounted"
    );

    assert!(
        rt.elements().iter().any(|e| {
            e.key
                .as_deref()
                .is_some_and(|k| k.contains("code-copy") || k.contains("copy"))
                || e.label.as_deref().is_some_and(|l| l.to_ascii_lowercase().contains("copy"))
        }),
        "Preview code copy control should remain available"
    );

    let link = rt
        .elements()
        .into_iter()
        .find(|e| e.text.as_deref() == Some("Example"))
        .expect("link text");
    rt.pointer_down(link.rect[0] + link.rect[2] / 2., link.rect[1] + link.rect[3] / 2.);
    rt.pointer_up(link.rect[0] + link.rect[2] / 2., link.rect[1] + link.rect[3] / 2.);
    settle(&mut rt);
    let urls = rt.take_url_requests();
    assert!(
        urls.iter().any(|u| u.contains("example.com/preview-readonly")),
        "Preview links must still open: {urls:?}"
    );

    assert_unchanged(&rt, &before, rev, "preview read-only interactions");
}

#[test]
fn live_edit_task_checkboxes_still_toggle() {
    let f = Fixture::new();
    let source = "- [ ] Live task\n";
    let path = f.file("live.md", source);
    let mut rt = runtime(&[path]);
    settle(&mut rt);
    rt.click("mode-live");
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Live);
    let n = click_all_checkboxes(&mut rt);
    assert!(n >= 1, "Live Edit must mount task checkboxes");
    assert_eq!(
        source_of(&rt),
        "- [x] Live task\n",
        "Live Edit checkboxes must keep working"
    );
    assert!(rt.state.active_doc().unwrap().dirty());
}
