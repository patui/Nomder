use crate::{
    menu_tests::{Fixture, more, runtime, settle},
    workspace::{Mode, State},
};
use nomder_core::session::{Reading, Session, Target, View};
use std::fs;

#[test]
fn session_through_old_limit_keeps_last_active_and_all_tab_metadata() {
    let f = Fixture::new();
    for count in [63, 64, 65] {
        let files = (0..count)
            .map(|i| f.file(&format!("document-{count}-{i}.md"), "# 文档\n\nSample."))
            .collect::<Vec<_>>();
        let session_path = f.0.join(format!("session-{count}"));
        let mut first = State {
            session: Session::load(session_path.clone()),
            ..Default::default()
        };
        first.close(0);
        first.open(&files);
        first.docs[0].pinned = true;
        first.docs[count - 1].mode = Mode::Split;
        first.docs[count - 1].editor_mut().set_caret(8);
        let reading = Reading {
            offset_q: 1600,
            width_q: 3000,
            fraction: 600_000,
            layout: 2,
            file_len: 20,
            source_stamp: 1,
            page_start: None,
            anchor: Some((8, 0)),
        };
        first.docs[count - 1].reading_position.session = Some(reading);
        first.persist_session();

        let mut restored = State {
            session: Session::load(session_path),
            ..Default::default()
        };
        crate::workspace::DISK_HYDRATIONS.with(|count| count.set(0));
        restored.restore_session();
        let hydrated = crate::workspace::DISK_HYDRATIONS.with(|count| count.get());
        eprintln!("session restore: {count} labels / {hydrated} payload hydrations");
        assert_eq!(hydrated, 1, "only the active document should read its body on restore");
        let actual = restored
            .docs
            .iter()
            .map(|d| d.path.clone().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(
            actual, files,
            "{count} ordinary tabs changed order or went missing"
        );
        assert_eq!(restored.active_index().unwrap(), count - 1);
        assert!(restored.docs[0].pinned);
        assert_eq!(restored.docs.iter().filter(|d| d.pinned).count(), 1);
        assert_eq!(restored.docs[count - 1].mode, Mode::Split);
        assert_eq!(
            restored.docs[count - 1].editor().focus,
            first.docs[count - 1].editor().focus
        );
        assert_eq!(
            restored.docs[count - 1].reading_position.session,
            Some(reading)
        );
        assert_eq!(restored.docs.iter().filter(|d| d.resident()).count(), 1);
        let first = restored.docs[0].id;
        let last = restored.docs[count - 1].id;
        let removable = restored.docs[1].id;
        assert!(restored.set_tab_pinned(removable, true));
        let removable_index = restored.docs.iter().position(|d| d.id == removable).unwrap();
        restored.close(removable_index);
        assert!(!restored.refresh(false));
        assert_eq!(crate::workspace::DISK_HYDRATIONS.with(|n| n.get()), 1);
        assert!(restored.activate_tab(first));
        assert_eq!(restored.active_doc().unwrap().path.as_ref(), Some(&files[0]));
        assert_eq!(crate::workspace::DISK_HYDRATIONS.with(|n| n.get()), 2);
        assert!(restored.activate_tab(last));
        assert!(restored.activate_tab(first));
        assert_eq!(crate::workspace::DISK_HYDRATIONS.with(|n| n.get()), 2);
    }
}

#[test]
fn unavailable_document_survives_repeated_starts_without_reopening_closed_neighbor() {
    let f = Fixture::new();
    let first = f.file("first.md", "first");
    let gone = f.file("temporarily-missing.md", "do not write me");
    let last = f.file("closed.md", "closed");
    let session_path = f.0.join("session");
    let mut original = State {
        session: Session::load(session_path.clone()),
        ..Default::default()
    };
    original.close(0);
    original.open(&[first.clone(), gone.clone(), last.clone()]);
    original.docs[1].mode = Mode::Editor;
    original.docs[1].editor_mut().set_caret(4);
    original.persist_session();
    original.close(2); // a deliberate close must survive even before the next poll
    assert_eq!(
        Session::load(session_path.clone()).snapshot().tabs().len(),
        2
    );

    let offline = f.0.join("drive-unavailable");
    fs::rename(&gone, &offline).unwrap();
    for _ in 0..2 {
        let mut restored = State {
            session: Session::load(session_path.clone()),
            ..Default::default()
        };
        restored.restore_session();
        assert_eq!(restored.docs.len(), 1);
        assert_eq!(restored.active_doc().unwrap().path.as_ref(), Some(&first));
        restored.persist_session(); // ordinary poll and exit both persist this view
        let session = Session::load(session_path.clone());
        let tabs = session.snapshot().tabs();
        assert_eq!(tabs.len(), 2, "unavailable tab metadata must not be erased");
        assert_eq!(tabs[1].target, Target::Named(gone.clone()));
        assert_eq!(tabs[1].view, View::Editor);
        assert_eq!(tabs[1].caret, 4);
    }

    fs::rename(offline, &gone).unwrap();
    let mut restored = State {
        session: Session::load(session_path),
        ..Default::default()
    };
    restored.restore_session();
    assert_eq!(restored.docs.len(), 2);
    assert_eq!(restored.docs[1].path.as_ref(), Some(&gone));
    assert!(!restored.docs[1].resident(), "an available inactive file remains cold");
    assert!(restored.activate_tab(restored.docs[1].id));
    assert_eq!(restored.docs[1].editor().focus, 4);
    assert_eq!(fs::read_to_string(gone).unwrap(), "do not write me");
}

#[test]
fn retry_and_forget_controls_only_change_workspace_metadata() {
    let f = Fixture::new();
    let a = f.file("a.md", "# a");
    let b = f.file("b.md", "# b");
    let c = f.file("c.md", "# c");
    let d = f.file("d.md", "# d");
    let session_path = f.0.join("session");
    let mut original = State {
        session: Session::load(session_path.clone()),
        ..Default::default()
    };
    original.close(0);
    original.open(&[a.clone(), b.clone(), c.clone(), d.clone()]);
    original.docs[1].mode = Mode::Split;
    original.docs[1].editor_mut().set_caret(3);
    original.persist_session();

    let offline_b = f.0.join("offline-b");
    let offline_c = f.0.join("offline-c");
    fs::rename(&b, &offline_b).unwrap();
    fs::rename(&c, &offline_c).unwrap();
    let mut rt = runtime(&[]);
    rt.update(|s, _| {
        s.session = Session::load(session_path.clone());
        s.restore_session();
    });
    assert!(rt.state.has_unavailable_tabs());
    assert_eq!(rt.state.active_doc().unwrap().path.as_ref(), Some(&d));

    more(&mut rt, "retry-unavailable-tabs");
    assert_eq!(rt.state.docs.len(), 2); // nothing reappears while unavailable
    fs::rename(offline_b, &b).unwrap();
    more(&mut rt, "retry-unavailable-tabs");
    assert_eq!(rt.state.docs.len(), 3);
    assert_eq!(rt.state.docs[1].path.as_ref(), Some(&b));
    assert_eq!(rt.state.docs[1].mode, Mode::Split);
    assert_eq!(rt.state.docs[1].editor().focus, 3);
    assert_eq!(rt.state.active_doc().unwrap().path.as_ref(), Some(&d));

    fs::rename(offline_c, &c).unwrap();
    more(&mut rt, "forget-unavailable-tabs");
    assert!(!rt.state.has_unavailable_tabs());
    let saved = Session::load(session_path);
    assert_eq!(saved.snapshot().tabs().len(), 3);
    assert!(
        !saved
            .snapshot()
            .tabs()
            .iter()
            .any(|tab| tab.target == Target::Named(c.clone()))
    );
    for (path, text) in [(a, "# a"), (b, "# b"), (c, "# c"), (d, "# d")] {
        assert_eq!(fs::read_to_string(path).unwrap(), text);
    }
}

#[test]
fn manual_open_claims_the_unavailable_entry_and_close_does_not_revive_it() {
    let f = Fixture::new();
    let a = f.file("first.md", "# a");
    let b = f.file("second.md", "# b");
    let c = f.file("last.md", "# c");
    let mut original = State::default();
    original.session = Session::load(f.0.join("session"));
    original.close(0);
    original.open(&[a.clone(), b.clone(), c.clone()]);
    original.docs[1].pinned = true;
    original.docs[1].mode = Mode::Editor;
    original.persist_session();
    let offline = f.0.join("offline");
    fs::rename(&b, &offline).unwrap();

    let mut rt = runtime(&[]);
    rt.update(|s, _| {
        s.session = Session::load(f.0.join("session"));
        s.restore_session();
    });
    fs::rename(&offline, &b).unwrap();
    settle(&mut rt);
    rt.drop_files(vec![b.clone()], Some((410., 210.)));
    settle(&mut rt);
    assert!(
        !rt.state.has_unavailable_tabs(),
        "drag/drop did not claim tab: {}",
        rt.state.status
    );
    assert_eq!(rt.state.docs[0].path.as_ref(), Some(&b));
    assert!(rt.state.docs[0].pinned);
    assert_eq!(rt.state.docs[0].mode, Mode::Editor);
    rt.state.close(0);
    let mut after = State::default();
    after.session = Session::load(f.0.join("session"));
    after.restore_session();
    assert_eq!(after.docs.len(), 2);
    assert_eq!(after.docs[0].path.as_ref(), Some(&a));
    assert_eq!(after.docs[1].path.as_ref(), Some(&c));
    assert_eq!(fs::read_to_string(b).unwrap(), "# b");
}

#[test]
fn failed_sleeping_target_keeps_tab_and_bookmark_and_cannot_be_saved_as_empty() {
    let f = Fixture::new();
    let sleeping = f.file("sleeping.md", "# Case original");
    let active = f.file("active.md", "# Active");
    let file = f.0.join("session");
    let mut first = State { session: Session::load(file.clone()), ..Default::default() };
    first.close(0);
    first.open(&[sleeping.clone(), active.clone()]);
    first.docs[0].mode = Mode::Editor;
    first.docs[0].editor_mut().set_caret(10);
    first.persist_session();
    // Invalid UTF-8 must not prevent adding an inactive header: no body was read.
    fs::write(&sleeping, [0xff]).unwrap();

    let mut state = State { session: Session::load(file.clone()), ..Default::default() };
    crate::workspace::DISK_HYDRATIONS.with(|n| n.set(0));
    state.restore_session();
    let id = state.docs[0].id;
    assert!(!state.docs[0].resident());
    assert_eq!(crate::workspace::DISK_HYDRATIONS.with(|n| n.get()), 1);
    assert!(state.activate_tab(id));
    assert_eq!(state.active_id(), Some(id));
    assert!(state.active_doc().is_none());
    assert!(!state.status.is_empty());
    assert!(state.save_at(0, sleeping.clone()).is_err());
    assert_eq!(fs::read(&sleeping).unwrap(), [0xff]);
    state.persist_session();
    let persisted = Session::load(file);
    assert_eq!(persisted.snapshot().tabs().len(), 2);
    assert_eq!(persisted.snapshot().active(), Some(0));
    assert_eq!(persisted.snapshot().tabs()[0].caret, 10);

    let corrected = "# Read from disk after repair";
    fs::write(&sleeping, corrected).unwrap();
    assert!(state.refresh(true));
    assert!(state.status.is_empty());
    assert_eq!(state.active_doc().unwrap().editor().text, corrected);
    assert_eq!(state.active_doc().unwrap().editor().focus, 10);
    assert_eq!(crate::workspace::DISK_HYDRATIONS.with(|n| n.get()), 2);
    assert_eq!(fs::read_to_string(sleeping).unwrap(), corrected);
}
