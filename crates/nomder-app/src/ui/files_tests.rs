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
    assert!(rt.find("workspace-activity-rail").is_none());
    if !rt.state.workspace_visible() { rt.click("workspace-toggle"); }
    settle(&mut rt);
    assert!(rt.state.folders.shown && rt.state.workspace_visible());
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
    if !rt.state.workspace_visible() { rt.click("workspace-toggle"); }
    settle(&mut rt);
    rt.click("files-open-folder");
    rt.resolve_file_dialog(Some(fixture.0.clone())).unwrap();
    until(&mut rt, |rt| !rt.state.folders.tree.is_empty());
    let ids = open_ids(&rt);
    let root = rt.state.folders.tree.children(None).next().unwrap().to_owned();
    // Add folder lives in the Files header menu once a workspace folder is open.
    rt.click("files-more");settle(&mut rt);
    rt.click("workspace-add-folder");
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
    if !rt.state.workspace_visible() { rt.click("workspace-toggle"); }
    settle(&mut rt);
    rt.click("files-open-folder");
    rt.resolve_file_dialog(Some(root)).unwrap();
    until(&mut rt, |rt| !rt.state.folders.tree.is_empty());
    let ids = open_ids(&rt);
    let root = child(&rt, None, "Project").unwrap();
    let empty = child(&rt, Some(&root), "empty").unwrap();
    let note_row = child(&rt, Some(&root), "Architecture.md").unwrap();
    rt.click(&empty);
    until(&mut rt, |rt| rt.state.folders.notice.is_none());
    assert!(!rt.state.folders.tree.has_children(&empty));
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
    assert!(rt.find("mode-history").is_none());
    let (x,y)=rt.find(&format!("select-{}",active.unwrap())).unwrap();
    rt.secondary_down(x,y);rt.secondary_up(x,y);settle(&mut rt);
    rt.click("tab-local-history");settle(&mut rt);
    assert!(rt.state.history.workbench.open());
    rt.click("workspace-toggle");
    settle(&mut rt);
    assert!(!rt.state.history.workbench.open());
    assert!(rt.state.folders.shown);
    assert_eq!(rt.state.active_id(), active);
    assert_eq!(open_ids(&rt), all_tabs);
    assert!(rt.state.folders.tree.contains(&note_row));
}

#[test]
fn choosing_two_roots_concurrently_preserves_both_and_each_own_contents() {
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
    until(&mut rt, |rt| child(rt,None,"Second").is_some() && child(rt,None,"First").is_some());
    let root = child(&rt, None, "Second").unwrap();
    assert!(child(&rt, Some(&root), "current.md").is_some());
    let first=child(&rt,None,"First").unwrap();
    assert!(child(&rt,Some(&first),"stale.md").is_some());
    assert_eq!(rt.state.folders.root_count(),2);
}

#[test]
fn refreshing_a_loaded_branch_keeps_ids_and_tabs_and_collapsing_hides_the_whole_workspace() {
    let f=Fixture::new();let root=f.0.join("Project");fs::create_dir_all(root.join("docs")).unwrap();
    let first=f.file("Project/docs/first.md","# first");
    let mut rt=runtime(&[first.clone()]);
    settle(&mut rt);
    assert!(rt.find("files-panel").is_none());
    rt.click("workspace-toggle");settle(&mut rt);
    rt.click("files-open-folder");rt.resolve_file_dialog(Some(root.clone())).unwrap();
    until(&mut rt,|rt|!rt.state.folders.tree.is_empty());
    let root_id=child(&rt,None,"Project").unwrap();
    let docs=child(&rt,Some(&root_id),"docs").unwrap();
    rt.click(&docs);until(&mut rt,|rt|child(rt,Some(&docs),"first.md").is_some());
    let row=child(&rt,Some(&docs),"first.md").unwrap();rt.click(&row);settle(&mut rt);
    let tabs=open_ids(&rt);let active=rt.state.active_id();
    f.file("Project/docs/added.md","# added");
    rt.update(|s,tx|s.folders.refresh_polling(tx));
    until(&mut rt,|rt|child(rt,Some(&docs),"added.md").is_some());
    assert_eq!(child(&rt,Some(&docs),"first.md").as_deref(),Some(row.as_str()));
    assert!(rt.state.folders.tree.is_expanded(&docs));
    assert_eq!(rt.state.folders.tree.cursor(),Some(row.as_str()));
    rt.click("workspace-toggle");settle(&mut rt);assert!(rt.find("files-panel").is_none());
    rt.click("workspace-toggle");settle(&mut rt);assert!(rt.state.folders.tree.is_expanded(&docs));
    assert_eq!(open_ids(&rt),tabs);assert_eq!(rt.state.active_id(),active);
    assert_eq!(fs::read_to_string(first).unwrap(),"# first");
}

#[test]
fn selecting_a_preview_file_from_editor_files_keeps_the_files_workspace_mounted(){
    let f=Fixture::new();let a=f.file("A.md","# A");let b=f.file("B.md","# B");
    let mut rt=runtime(&[a]);settle(&mut rt);rt.click("mode-editor");settle(&mut rt);
    // #51: visibility is shared across modes and starts hidden, so show it explicitly.
    if !rt.state.workspace_visible(){rt.click("workspace-toggle");settle(&mut rt);}
    assert!(rt.state.workspace_visible());
    rt.click("files-open-folder");rt.resolve_file_dialog(Some(f.0.clone())).unwrap();
    until(&mut rt,|rt|!rt.state.folders.tree.is_empty());
    let root=rt.state.folders.tree.children(None).next().unwrap().to_owned();
    let row=child(&rt,Some(&root),"B.md").unwrap();rt.click(&row);settle(&mut rt);
    assert_eq!(active_path(&rt),Some(b.as_path()));
    assert!(rt.state.workspace_visible() && rt.find("files-panel").is_some());
}

#[test]
fn add_duplicate_remove_and_restore_root_structure_without_closing_documents(){
    let f=Fixture::new();let a=f.0.join("A");let b=f.0.join("B");
    fs::create_dir_all(a.join("docs")).unwrap();fs::create_dir_all(&b).unwrap();
    let note=f.file("A/docs/Note.md","# original");f.file("B/Second.md","# second");
    let state=f.0.join("workspace-state");
    let mut rt=runtime(&[note.clone()]);settle(&mut rt);
    rt.update(|s,tx|{s.folders.restore_workspace(nomder_core::folder_workspace::Store::load(state.clone()));s.folders.begin(a.clone(),tx);s.folders.begin(b.clone(),tx);});
    until(&mut rt,|rt|rt.state.folders.root_count()==2);
    let a_id=child(&rt,None,"A").unwrap();let b_id=child(&rt,None,"B").unwrap();
    let docs=child(&rt,Some(&a_id),"docs").unwrap();
    rt.update(|s,tx|{s.folders.tree.set_expanded(&docs,true);s.folders.expand(&docs,tx);});
    until(&mut rt,|rt|child(rt,Some(&docs),"Note.md").is_some());
    rt.update(|s,tx|s.folders.begin(a.clone(),tx));
    until(&mut rt,|rt|rt.state.folders.notice.as_deref().is_some_and(|v|v.contains("already")));
    assert_eq!(rt.state.folders.root_count(),2);
    assert_eq!(child(&rt,None,"A").as_deref(),Some(a_id.as_str()));
    assert!(rt.state.folders.tree.is_expanded(&docs));
    rt.update(|s,_|{s.persist_folder_workspace();});
    let mut restart=runtime(&[note.clone()]);settle(&mut restart);
    restart.update(|s,_|{s.folders.restore_workspace(nomder_core::folder_workspace::Store::load(state.clone()));});
    assert_eq!(restart.state.folders.root_count(),2);
    assert!(restart.state.folders.tree.children(Some(&child(&restart,None,"A").unwrap())).next().is_none(),"must start lazy");
    let end=Instant::now()+Duration::from_secs(4);
    loop {
        restart.update(|s,tx|{s.folders.poll(tx);s.folders.resume_restore(tx);});
        settle(&mut restart);
        if child(&restart,None,"A").and_then(|id|child(&restart,Some(&id),"docs"))
            .is_some_and(|id|child(&restart,Some(&id),"Note.md").is_some()){break;}
        assert!(Instant::now()<end,"saved expansion did not restore");std::thread::sleep(Duration::from_millis(4));
    }
    assert!(restart.state.folders.tree.is_expanded(&child(&restart,None,"B").unwrap()));
    let tabs=open_ids(&rt);
    rt.update(|s,_|{assert!(s.folders.remove_root(&b_id));s.persist_folder_workspace();});
    assert_eq!(rt.state.folders.root_count(),1);assert_eq!(open_ids(&rt),tabs);
    assert_eq!(fs::read_to_string(note).unwrap(),"# original");assert!(b.join("Second.md").exists());
    assert_eq!(nomder_core::folder_workspace::Store::load(state).value().roots.len(),1);
}

#[test]
fn file_tree_context_targets_clicked_row_and_trash_requires_confirmation(){
    let f=Fixture::new();let a=f.file("A.md","# A");let b=f.file("B.md","# B");
    let mut rt=runtime(&[a.clone()]);settle(&mut rt);
    rt.update(|s,tx|{s.set_workspace_visible(true);s.folders.begin(f.0.clone(),tx);});
    until(&mut rt,|rt|!rt.state.folders.tree.is_empty());
    let root=rt.state.folders.tree.children(None).next().unwrap().to_owned();
    let b_row=child(&rt,Some(&root),"B.md").unwrap();
    let board=rune::clipboard::memory();rt.use_clipboard(&board);
    fn context(rt:&mut Runtime<State>,id:&str){
        let (x,y)=rt.find(id).unwrap();rt.secondary_down(x,y);rt.secondary_up(x,y);settle(rt);
        assert!(rt.state.folders.context.is_some());
    }
    context(&mut rt,&b_row);
    rt.click("files-context-copy-path");settle(&mut rt);
    assert_eq!(board.content().unwrap().text(),b.to_string_lossy());
    assert_eq!(active_path(&rt),Some(a.as_path()));
    context(&mut rt,&b_row);rt.click("files-context-reveal");settle(&mut rt);
    assert_eq!(rt.take_path_requests(),vec![rune::PathRequest{path:b.clone(),action:rune::PathAction::Reveal}]);
    context(&mut rt,&b_row);rt.click("files-context-trash");settle(&mut rt);
    assert!(rt.state.folders.trash.is_some());assert!(rt.take_trash_requests().is_empty());
    rt.click("files-trash-cancel");settle(&mut rt);assert!(rt.take_trash_requests().is_empty());assert!(b.exists());
    context(&mut rt,&b_row);rt.click("files-context-trash");settle(&mut rt);
    rt.click("files-trash-apply");settle(&mut rt);
    let reqs=rt.take_trash_requests();assert_eq!(reqs.len(),1);assert_eq!(reqs[0].paths,vec![b.clone()]);
    // Simulate a declined system trash operation without any destructive fallback.
    assert!(rt.complete_trash(reqs[0].id,Err(rune::TrashError::Failed("denied".into()))));settle(&mut rt);
    assert!(b.exists());assert!(rt.state.folders.action_notice.as_deref().unwrap().contains("denied"));
    context(&mut rt,&b_row);rt.click("files-context-rename");settle(&mut rt);
    assert!(rt.state.tab_rename.is_some());
    rt.update(|s,_|s.rename_name=rune::TextEdit::new("Renamed.md"));
    rt.click("rename-apply");settle(&mut rt);
    assert!(!b.exists());assert_eq!(fs::read_to_string(f.0.join("Renamed.md")).unwrap(),"# B");
    context(&mut rt,&root);rt.click("files-context-remove-root");settle(&mut rt);
    assert!(rt.state.folders.tree.is_empty()&&a.exists()&&f.0.join("Renamed.md").exists());
}

#[test]
fn clean_open_file_can_move_to_trash_and_only_success_closes_the_tab(){
    let f=Fixture::new();let a=f.file("Keep.md","# Keep");let b=f.file("Open.md","# Open");
    let c=f.file("Unopened.md","# Unopened");
    let mut rt=runtime(&[a.clone(),b.clone()]);settle(&mut rt);
    rt.update(|s,tx|{s.set_workspace_visible(true);s.folders.begin(f.0.clone(),tx);});
    until(&mut rt,|rt|!rt.state.folders.tree.is_empty());
    let root=rt.state.folders.tree.children(None).next().unwrap().to_owned();
    let b_row=child(&rt,Some(&root),"Open.md").unwrap();
    fn context(rt:&mut Runtime<State>,id:&str){
        let (x,y)=rt.find(id).unwrap();rt.secondary_down(x,y);rt.secondary_up(x,y);settle(rt);
        assert!(rt.state.folders.context.is_some());
    }
    let initial=open_ids(&rt);
    context(&mut rt,&b_row);rt.click("files-context-trash");settle(&mut rt);
    assert!(rt.state.folders.trash.is_some());
    rt.click("files-trash-cancel");settle(&mut rt);
    assert!(rt.take_trash_requests().is_empty());assert_eq!(open_ids(&rt),initial);
    context(&mut rt,&b_row);rt.click("files-context-trash");settle(&mut rt);
    rt.click("files-trash-apply");settle(&mut rt);
    let req=rt.take_trash_requests().pop().expect("system trash request");
    assert_eq!(req.paths,vec![b.clone()]);assert!(rt.state.folders.trash_running);
    assert!(rt.find("files-trash-progress-dialog").is_some());
    key(&mut rt,Key::Escape);settle(&mut rt);
    assert!(rt.find("files-trash-progress-dialog").is_some()&&rt.state.folders.trash_running);
    assert_eq!(open_ids(&rt),initial);
    rt.update(|s,_|s.open(&[c.clone()]));assert_eq!(open_ids(&rt),initial);
    assert!(rt.complete_trash(req.id,Err(rune::TrashError::Failed("denied".into()))));settle(&mut rt);
    assert_eq!(open_ids(&rt),initial);assert!(b.exists());
    context(&mut rt,&b_row);rt.click("files-context-trash");settle(&mut rt);
    rt.click("files-trash-apply");settle(&mut rt);
    let req=rt.take_trash_requests().pop().expect("system trash request");
    // The headless Rune runtime does not touch disk: simulate the system moving
    // only this fixture, then deliver its explicit successful receipt.
    let held=f.0.join("trash-held.bin");
    fs::rename(&b,&held).unwrap();
    assert!(rt.complete_trash(req.id,Ok(())));settle(&mut rt);
    assert!(!rt.state.folders.trash_running);
    assert!(!rt.state.docs.iter().any(|d|d.path.as_ref()==Some(&b)));
    assert!(rt.state.docs.iter().any(|d|d.path.as_ref()==Some(&a)));
    assert_eq!(fs::read_to_string(held).unwrap(),"# Open");
    assert!(!b.exists());assert_eq!(fs::read_to_string(a).unwrap(),"# Keep");
    until(&mut rt,|rt|child(rt,Some(&root),"Open.md").is_none());
}

#[test]
fn dirty_or_externally_changed_open_file_cannot_be_trashed(){
    let f=Fixture::new();let a=f.file("Dirty.md","# Original");
    let mut rt=runtime(&[a.clone()]);settle(&mut rt);
    rt.update(|s,tx|{s.set_workspace_visible(true);s.folders.begin(f.0.clone(),tx);});until(&mut rt,|rt|!rt.state.folders.tree.is_empty());
    let root=rt.state.folders.tree.children(None).next().unwrap().to_owned();
    let row=child(&rt,Some(&root),"Dirty.md").unwrap();
    rt.click("mode-editor");settle(&mut rt);
    rt.update(|s,_|{s.active_doc_mut().unwrap().editor_mut().insert(" Unsaved");});
    settle(&mut rt);
    let (x,y)=rt.find(&row).unwrap();rt.secondary_down(x,y);rt.secondary_up(x,y);settle(&mut rt);
    rt.click("files-context-trash");settle(&mut rt);
    assert!(rt.state.folders.trash.is_none());assert!(rt.take_trash_requests().is_empty());
    assert!(rt.state.active_doc().unwrap().dirty());assert_eq!(fs::read_to_string(a).unwrap(),"# Original");
}

#[test]
fn trash_folder_refuses_dirty_descendants_and_nested_workspace_roots(){
    let f=Fixture::new();
    let project=f.0.join("Project");let sub=project.join("Sub");
    fs::create_dir_all(&sub).unwrap();
    let a=sub.join("A.md");let b=sub.join("B.md");
    fs::write(&a,"# A").unwrap();fs::write(&b,"# B").unwrap();
    let mut rt=runtime(&[a.clone(),b.clone()]);settle(&mut rt);
    rt.update(|s,tx|{s.set_workspace_visible(true);s.folders.begin(project.clone(),tx);});
    until(&mut rt,|rt|child(rt,None,"Project").is_some());
    let root=child(&rt,None,"Project").unwrap();
    let row=child(&rt,Some(&root),"Sub").unwrap();
    rt.click("mode-editor");settle(&mut rt);
    rt.update(|s,_|{
        let d=s.docs.iter_mut().find(|d|d.path.as_ref()==Some(&b)).unwrap();
        d.editor_mut().insert(" Unsaved");
    });settle(&mut rt);
    let context=|rt:&mut Runtime<State>|{
        let (x,y)=rt.find(&row).unwrap();rt.secondary_down(x,y);rt.secondary_up(x,y);settle(rt);
        assert!(rt.state.folders.context.is_some());
    };
    context(&mut rt);rt.click("files-context-trash");settle(&mut rt);
    assert!(rt.state.folders.trash.is_none());assert!(rt.take_trash_requests().is_empty());
    key(&mut rt,Key::Escape);settle(&mut rt);
    rt.update(|s,_|{
        let d=s.docs.iter_mut().find(|d|d.path.as_ref()==Some(&b)).unwrap();
        d.editor_mut().undo();assert!(!d.dirty());
    });settle(&mut rt);
    context(&mut rt);rt.click("files-context-trash");settle(&mut rt);
    assert!(rt.state.folders.trash.is_some());rt.click("files-trash-cancel");settle(&mut rt);
    assert!(rt.take_trash_requests().is_empty());
    rt.update(|s,tx|s.folders.begin(sub.clone(),tx));
    until(&mut rt,|rt|rt.state.folders.root_count()==2);
    context(&mut rt);rt.click("files-context-trash");settle(&mut rt);
    assert!(rt.state.folders.trash.is_none());assert!(rt.take_trash_requests().is_empty());
    assert_eq!(fs::read_to_string(a).unwrap(),"# A");
    assert_eq!(fs::read_to_string(b).unwrap(),"# B");
    assert_eq!(rt.state.folders.root_count(),2);
}

// #51: Files workspace visibility is one preference shared by Preview, Editor and Split.
fn sidebar_shown(rt:&Runtime<State>)->bool{rt.find("files-panel").is_some()}
fn switch(rt:&mut Runtime<State>,modes:&[&str],expect_shown:bool){
    for mode in modes{
        rt.click(mode);settle(rt);
        let actual=rt.state.active_doc().map(|d|d.mode);
        assert_eq!(rt.state.workspace_visible(),expect_shown,"visibility changed after {mode} (mode {actual:?})");
        assert_eq!(sidebar_shown(rt),expect_shown,"Files panel mismatch after {mode}");
    }
}

#[test]
fn hiding_files_in_split_stays_hidden_across_preview_split_and_editor(){
    let f=Fixture::new();let a=f.file("A.md","# A");
    let mut rt=runtime(&[a]);settle(&mut rt);
    // The user once showed Files while reading, so the legacy reading flag is true.
    rt.click("workspace-toggle");settle(&mut rt);assert!(sidebar_shown(&rt),"shown in preview");
    rt.click("mode-split");settle(&mut rt);
    if !rt.state.workspace_visible(){rt.click("workspace-toggle");settle(&mut rt);}
    assert!(sidebar_shown(&rt));
    rt.click("workspace-toggle");settle(&mut rt);
    assert!(!sidebar_shown(&rt),"hidden in split");
    switch(&mut rt,&["mode-preview","mode-split","mode-editor","mode-preview","mode-editor","mode-split"],false);
}

#[test]
fn showing_files_in_preview_stays_shown_across_split_and_editor(){
    let f=Fixture::new();let a=f.file("A.md","# A");
    let mut rt=runtime(&[a]);settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode,Mode::Preview);
    if !rt.state.workspace_visible(){rt.click("workspace-toggle");settle(&mut rt);}
    assert!(sidebar_shown(&rt),"shown in preview");
    switch(&mut rt,&["mode-split","mode-editor","mode-preview","mode-editor","mode-split","mode-preview"],true);
    // Hiding in Preview is honoured by the editing modes as well.
    rt.click("workspace-toggle");settle(&mut rt);assert!(!sidebar_shown(&rt));
    switch(&mut rt,&["mode-split","mode-editor","mode-preview"],false);
}

#[test]
fn switching_tabs_with_different_modes_or_closing_all_tabs_keeps_files_visibility(){
    let f=Fixture::new();let a=f.file("A.md","# A");let b=f.file("B.md","# B");
    for hidden in [true,false]{
        let mut rt=runtime(&[a.clone(),b.clone()]);settle(&mut rt);
        let ids=open_ids(&rt);
        rt.update(|s,_|{assert!(s.activate_tab(ids[0]));});settle(&mut rt);
        rt.click("mode-split");settle(&mut rt);
        rt.update(|s,_|{assert!(s.activate_tab(ids[1]));});settle(&mut rt);
        rt.click("mode-preview");settle(&mut rt);
        rt.update(|s,_|{assert!(s.activate_tab(ids[0]));});settle(&mut rt);
        rt.update(|s,_|s.set_workspace_visible(!hidden));settle(&mut rt);
        assert_eq!(sidebar_shown(&rt),!hidden);
        for id in [ids[1],ids[0],ids[1]]{
            rt.click(&format!("select-{id}"));settle(&mut rt);
            assert_eq!(rt.state.active_id(),Some(id));
            assert_eq!(rt.state.workspace_visible(),!hidden,"tab switch changed visibility");
            assert_eq!(sidebar_shown(&rt),!hidden);
        }
        rt.update(|s,_|s.docs.clear());settle(&mut rt);
        assert!(rt.state.active_doc().is_none());
        assert_eq!(rt.state.workspace_visible(),!hidden,"no-tab state changed visibility");
    }
}

#[test]
fn files_visibility_round_trips_and_legacy_two_flag_states_never_reopen_a_hidden_sidebar(){
    use nomder_core::folder_workspace::{Snapshot,Store};
    let f=Fixture::new();let a=f.file("A.md","# A");
    // Round trip of the unified preference through the persisted state.
    for visible in [true,false]{
        let state=f.0.join(format!("roundtrip-{visible}"));
        let mut rt=runtime(&[a.clone()]);settle(&mut rt);
        rt.update(|s,_|{s.folders.restore_workspace(Store::load(state.clone()));s.set_workspace_visible(visible);});
        let saved=Store::load(state.clone());
        assert!(saved.error().is_none());
        assert_eq!((saved.value().reading_visible,saved.value().editing_visible),(visible,visible),"both legacy bits carry the unified value");
        let mut restart=runtime(&[a.clone()]);settle(&mut restart);
        restart.update(|s,_|{s.show_workspace=s.folders.restore_workspace(Store::load(state.clone()));});settle(&mut restart);
        assert_eq!(restart.state.workspace_visible(),visible);
        for mode in ["mode-split","mode-preview","mode-editor"]{
            restart.click(mode);settle(&mut restart);
            assert_eq!(restart.state.workspace_visible(),visible,"{mode}");
        }
    }
    // Legacy v2 states written by older builds with independent per-mode bits.
    // Migration rule: visible only if BOTH legacy bits were visible, so a sidebar
    // hidden in either Preview or Editor/Split never pops back open.
    for (reading,editing) in [(false,false),(false,true),(true,false),(true,true)]{
        let state=f.0.join(format!("legacy-{reading}-{editing}"));
        Store::load(state.clone()).save(Snapshot{reading_visible:reading,editing_visible:editing,..Snapshot::default()}).unwrap();
        let mut rt=runtime(&[a.clone()]);settle(&mut rt);
        let store=Store::load(state.clone());assert!(store.error().is_none());
        rt.update(|s,_|{s.show_workspace=s.folders.restore_workspace(store);});settle(&mut rt);
        let expect=reading&&editing;
        assert_eq!(rt.state.workspace_visible(),expect,"legacy reading={reading} editing={editing}");
        switch(&mut rt,&["mode-split","mode-editor","mode-preview"],expect);
    }
    // Legacy v1 state (no visibility byte) decodes to the old defaults
    // (reading hidden, editing shown) and therefore migrates to hidden.
    let state=f.0.join("legacy-v1");
    let mut v1=b"Nomder folder workspace v1\0".to_vec();
    v1.extend_from_slice(&0u32.to_le_bytes());v1.push(0);
    fs::write(&state,&v1).unwrap();
    let store=Store::load(state.clone());assert!(store.error().is_none(),"v1 must load");
    assert_eq!((store.value().reading_visible,store.value().editing_visible),(false,true));
    let mut rt=runtime(&[a.clone()]);settle(&mut rt);
    rt.update(|s,_|{s.show_workspace=s.folders.restore_workspace(store);});settle(&mut rt);
    assert!(!rt.state.workspace_visible());
    switch(&mut rt,&["mode-split","mode-preview"],false);
    // Corrupt state fails closed to the default without panicking.
    let state=f.0.join("corrupt");fs::write(&state,b"corrupt").unwrap();
    let store=Store::load(state);assert!(store.error().is_some());
    let mut rt=runtime(&[a.clone()]);
    rt.update(|s,_|{s.show_workspace=s.folders.restore_workspace(store);});settle(&mut rt);
    assert!(!rt.state.workspace_visible());
}


// Add folder and Import moved from the Files footer into the Files header overflow
// menu; the footer bar itself is removed and only the empty state keeps an Add folder CTA.
fn element(rt:&Runtime<State>,key:&str)->Option<rune::ElementInfo>{
    rt.elements().into_iter().find(|e|e.key.as_deref()==Some(key)&&!e.exiting)
}
fn open_header_menu(rt:&mut Runtime<State>){
    if !rt.state.folders.menu_open{rt.click("files-more");settle(rt);}
    assert!(rt.state.folders.menu_open,"Files header menu opens");
}

#[test]
fn add_folder_and_import_live_in_the_files_header_menu_and_the_footer_is_gone(){
    let f=Fixture::new();let a=f.file("A.md","# A");
    let mut rt=runtime(&[a]);settle(&mut rt);
    rt.update(|s,_|s.set_workspace_visible(true));settle(&mut rt);
    assert!(rt.find("files-panel").is_some());
    // Empty workspace: the empty-state Add folder CTA stays available.
    assert!(rt.state.folders.tree.is_empty());
    assert!(rt.find("files-open-folder").is_some(),"empty state keeps the Add folder CTA");
    assert!(rt.find("files-empty-hint").is_some(),"empty state explains how to get started");
    assert!(element(&rt,"files-import").is_none(),"Import is not shown while the header menu is closed");
    // Without a workspace folder there is no import destination, so Import is disabled.
    open_header_menu(&mut rt);
    let add=element(&rt,"workspace-add-folder").expect("Add folder item in the Files header menu");
    assert!(!add.disabled,"Add folder stays enabled like the former footer button");
    let item=element(&rt,"files-import").expect("Import item in the Files header menu");
    assert!(item.disabled,"Import disabled without a destination folder");
    rt.click("files-import");settle(&mut rt);
    assert!(rt.state.folders.create_form.is_none(),"disabled Import does nothing");
    key(&mut rt,Key::Escape);settle(&mut rt);
    assert!(!rt.state.folders.menu_open);
    assert!(element(&rt,"files-import").is_none(),"menu closed again");
    // The menu Add folder opens the same folder picker as the former footer button.
    open_header_menu(&mut rt);
    rt.click("workspace-add-folder");settle(&mut rt);
    assert!(!rt.state.folders.menu_open,"selecting Add folder closes the header menu");
    assert_eq!(rt.file_dialog().expect("folder picker").0,FileDialogKind::Folder);
    rt.resolve_file_dialog(Some(f.0.clone())).unwrap();
    until(&mut rt,|rt|!rt.state.folders.tree.is_empty());
    // With folders, the bottom footer is gone: no Add folder and no Import buttons.
    assert!(rt.find("files-open-folder").is_none(),"footer Add folder removed once a folder is open");
    assert!(rt.find("files-import").is_none(),"footer Import removed");
    // The tree frame reaches the bottom padding of the sidebar (no footer below it).
    let panel=rt.elements().into_iter().find(|e|e.key.as_deref()==Some("files-panel")).unwrap().rect;
    let frame=rt.elements().into_iter().find(|e|e.key.as_deref()==Some("files-tree-frame")).unwrap().rect;
    let gap=(panel[1]+panel[3])-(frame[1]+frame[3]);
    assert!(gap<=9.,"tree frame should extend to the sidebar bottom, gap {gap}");
    // The menu Import opens the same Import Markdown dialog as before.
    open_header_menu(&mut rt);
    assert!(element(&rt,"workspace-add-folder").is_some());
    let item=element(&rt,"files-import").expect("Import item in the Files header menu");
    assert!(!item.disabled,"Import enabled with a destination folder");
    rt.click("files-import");settle(&mut rt);
    assert!(!rt.state.folders.menu_open,"selecting Import closes the header menu");
    assert!(rt.find("files-import-choose").is_some(),"Import Markdown dialog opens");
    assert!(rt.state.folders.create_form.as_ref().is_some_and(|form|form.import));
    rt.click("files-import-cancel");settle(&mut rt);
    assert!(rt.find("files-import-choose").is_none());
    assert!(rt.find("files-import").is_none()&&rt.find("files-open-folder").is_none(),"footer stays removed");
}
