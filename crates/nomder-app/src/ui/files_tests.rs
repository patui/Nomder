use super::files;
use crate::menu_tests::{Fixture, active_path, edit, key, open_ids, runtime, settle};
use crate::workspace::{Mode, State};
use rune::{FileDialogKind, Key, Runtime};
use std::{fs, time::{Duration, Instant}};

fn until(rt: &mut Runtime<State>, predicate: impl Fn(&Runtime<State>) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        rt.update(|s, tx| { s.folders.poll(tx); });
        settle(rt);
        if predicate(rt) { return; }
        assert!(Instant::now() < deadline, "folder reader did not publish");
        std::thread::sleep(Duration::from_millis(4));
    }
}

fn child(rt: &Runtime<State>, parent: Option<&str>, name: &str) -> Option<String> {
    let model = &rt.state.folders.tree;
    model.children(parent).find(|id| model.get(id).is_some_and(|n| n.title == name)).map(str::to_owned)
}

#[test]
fn open_folder_is_lazy_and_opening_the_active_file_preserves_the_existing_tab() {
    let fixture = Fixture::new();
    let root = fixture.0.join("Project");
    fs::create_dir_all(root.join("docs/deep")).unwrap();
    let a = fixture.file("Project/intro.md", "# Intro\n\nFirst paragraph.");
    let b = fixture.file("Project/docs/Architecture.md", "# Architecture\n\nLocal contents.");
    fixture.file("Project/docs/deep/later.md", "# Must not mount early");
    let mut rt = runtime(&[a.clone()]);
    settle(&mut rt);
    let initial = open_ids(&rt);
    rt.click("rail-files");
    settle(&mut rt);
    assert!(rt.state.folders.shown);
    rt.click("files-open-folder");
    assert_eq!(rt.file_dialog().unwrap().0, FileDialogKind::Folder);
    rt.resolve_file_dialog(Some(root.clone())).unwrap();
    until(&mut rt, |rt| !rt.state.folders.tree.is_empty());
    assert_eq!(open_ids(&rt), initial);
    assert_eq!(active_path(&rt), Some(a.as_path()));
    let project = child(&rt, None, "Project").unwrap();
    let docs = child(&rt, Some(&project), "docs").unwrap();
    let intro = child(&rt, Some(&project), "intro.md").unwrap();
    assert!(!rt.state.folders.tree.has_children(&docs), "opening root read a nested folder");
    rt.click(&docs);
    until(&mut rt, |rt| child(rt, Some(&docs), "Architecture.md").is_some());
    let architecture = child(&rt, Some(&docs), "Architecture.md").unwrap();
    let deep = child(&rt, Some(&docs), "deep").unwrap();
    assert!(!rt.state.folders.tree.has_children(&deep), "opening docs read a nested folder");
    assert_eq!(open_ids(&rt), initial);
    rt.click(&architecture);
    settle(&mut rt);
    let new_tab = rt.state.active_id().unwrap();
    assert_eq!(active_path(&rt), Some(b.as_path()));
    assert_eq!(open_ids(&rt).len(), initial.len() + 1);
    edit(&mut rt, "Unsaved ");
    let buffer = rt.state.active_doc().unwrap().editor().text.clone();
    let caret = rt.state.active_doc().unwrap().editor().focus;
    rt.click(&architecture);
    settle(&mut rt);
    let doc = rt.state.active_doc().unwrap();
    assert_eq!(doc.id, new_tab);
    assert_eq!(doc.mode, Mode::Editor);
    assert_eq!(doc.editor().text, buffer);
    assert_eq!(doc.editor().focus, caret);
    assert_eq!(open_ids(&rt).len(), initial.len() + 1);
    assert_eq!(fs::read_to_string(&b).unwrap(), "# Architecture\n\nLocal contents.");
    rt.click(&intro);
    settle(&mut rt);
    assert_eq!(active_path(&rt), Some(a.as_path()));
    assert_eq!(open_ids(&rt).len(), initial.len() + 1);
}

#[test]
fn cancelling_the_picker_keeps_the_existing_root_and_leaves_tabs_alone() {
    let fixture = Fixture::new();
    let note = fixture.file("root.md", "# root");
    let mut rt = runtime(&[note]);
    rt.click("rail-files");
    settle(&mut rt);
    rt.click("files-open-folder");
    rt.resolve_file_dialog(Some(fixture.0.clone())).unwrap();
    until(&mut rt, |rt| !rt.state.folders.tree.is_empty());
    let ids = open_ids(&rt);
    let root = rt.state.folders.tree.children(None).next().unwrap().to_owned();
    rt.click("files-open-folder");
    assert_eq!(rt.file_dialog().unwrap().0, FileDialogKind::Folder);
    rt.resolve_file_dialog(None).unwrap();
    settle(&mut rt);
    assert_eq!(rt.state.folders.tree.children(None).next(), Some(root.as_str()));
    assert_eq!(open_ids(&rt), ids);
    assert!(files::width(1720.) >= 230. && files::width(550.) < 160.);
}

#[test]
fn keyboard_activation_uses_the_tab_opener_and_history_returns_to_the_same_files_view() {
    let fixture = Fixture::new();
    let root = fixture.0.join("Project");
    fs::create_dir_all(root.join("empty")).unwrap();
    let note = fixture.file("Project/Architecture.md", "# Architecture");
    let mut rt = runtime(&[]);
    rt.update(|s, _| { s.history.configure(fixture.0.join("profile")); });
    rt.click("rail-files");
    settle(&mut rt);
    rt.click("files-open-folder");
    rt.resolve_file_dialog(Some(root)).unwrap();
    until(&mut rt, |rt| !rt.state.folders.tree.is_empty());
    let ids = open_ids(&rt);
    let root = child(&rt, None, "Project").unwrap();
    let empty = child(&rt, Some(&root), "empty").unwrap();
    let note_row = child(&rt, Some(&root), "Architecture.md").unwrap();
    rt.click(&empty);
    until(&mut rt, |rt| rt.state.folders.notice.as_deref().is_some_and(|n| n.contains("no visible")));
    assert!(rt.state.folders.tree.is_branch(&empty));
    assert_eq!(open_ids(&rt), ids);
    rt.update(|_, tx| tx.focus("workspace-files-tree", true));
    settle(&mut rt);
    key(&mut rt, Key::End);
    assert_eq!(rt.state.folders.tree.cursor(), Some(note_row.as_str()));
    assert_eq!(open_ids(&rt), ids, "keyboard navigation should not load a file until activation");
    key(&mut rt, Key::Enter);
    settle(&mut rt);
    assert_eq!(active_path(&rt), Some(note.as_path()));
    let active = rt.state.active_id();
    let all_tabs = open_ids(&rt);
    rt.click("rail-history");
    settle(&mut rt);
    assert!(rt.state.history.workbench.open());
    rt.click("rail-files");
    settle(&mut rt);
    assert!(!rt.state.history.workbench.open());
    assert!(rt.state.folders.shown);
    assert_eq!(rt.state.active_id(), active);
    assert_eq!(open_ids(&rt), all_tabs);
    assert!(rt.state.folders.tree.contains(&note_row));
}

#[test]
fn choosing_a_second_root_prevents_an_old_scan_from_replacing_it() {
    let fixture = Fixture::new();
    fs::create_dir(fixture.0.join("First")).unwrap();
    fs::create_dir(fixture.0.join("Second")).unwrap();
    fixture.file("First/stale.md", "# Not shown");
    fixture.file("Second/current.md", "# Current");
    let mut rt = runtime(&[]);
    rt.update(|s, tx| {
        s.folders.begin(fixture.0.join("First"), tx);
        s.folders.begin(fixture.0.join("Second"), tx);
    });
    until(&mut rt, |rt| child(rt, None, "Second").is_some());
    let root = child(&rt, None, "Second").unwrap();
    assert!(child(&rt, Some(&root), "current.md").is_some());
    assert!(child(&rt, None, "First").is_none());
}
