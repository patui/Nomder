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

#[test]
fn expanded_session_restores_a_thousand_named_headers_without_probing_unselected_paths() {
    use nomder_core::session::{Snapshot, Tab};

    let fixture = Fixture::new();
    let path = fixture.0.join("open-tabs-v1");
    let active = fixture.file("document-0999.md", "# Active on launch\n\nActive content.");
    let paths: Vec<_> = (0..1000)
        .map(|i| fixture.0.join(format!("document-{i:04}.md")))
        .collect();
    let reading = Reading {
        offset_q: 64,
        width_q: 3200,
        fraction: 300_000,
        layout: 2,
        file_len: 34,
        source_stamp: 1,
        page_start: None,
        anchor: Some((4, 0)),
    };
    let snapshot = Snapshot::new(
        paths.iter().cloned().enumerate().map(|(i, path)| Tab {
            target: Target::Named(path),
            view: if i == 500 { View::Split } else { View::Preview },
            caret: if i == 500 { 5 } else { 0 },
            pinned: i < 12,
            reading: (i == 500).then_some(reading),
            continuous: None,
        }),
        Some(&Target::Named(active.clone())),
    );
    let mut store = Session::load_managed(path.clone());
    store.save(snapshot.clone()).unwrap();

    // Most paths are intentionally absent at start: discovering that eagerly
    // would relocate hundreds of uncached headers into an error queue. They
    // must stay in original order, with no filesystem prerequisite to draw.
    let mut state = State { session: Session::load_managed(path.clone()), ..Default::default() };
    crate::workspace::DISK_HYDRATIONS.with(|n| n.set(0));
    state.restore_session();
    assert_eq!(state.docs.len(), 1000);
    assert!(state.docs.iter().map(|d| d.path.as_ref().unwrap()).eq(paths.iter()));
    assert_eq!(state.docs.iter().filter(|d| d.pinned).count(), 12);
    assert_eq!(state.docs.iter().filter(|d| d.resident()).count(), 1);
    assert_eq!(crate::workspace::DISK_HYDRATIONS.with(|n| n.get()), 1);
    assert_eq!(state.active_doc().unwrap().path.as_ref(), Some(&active));
    assert!(!state.has_unavailable_tabs());
    state.persist_session();
    assert_eq!(Session::load_managed(path.clone()).snapshot(), &snapshot);

    let missing = state.docs[500].id;
    assert!(state.activate_tab(missing));
    assert!(state.active_doc().is_none());
    assert!(!state.status.is_empty());
    assert!(state.save_at(500, paths[500].clone()).is_err());
    assert!(!paths[500].exists());
    fs::write(&paths[500], "# Restored when its path comes back").unwrap();
    assert!(state.refresh(true));
    let found = state.active_doc().unwrap();
    assert_eq!(found.editor().focus, 5);
    assert_eq!(found.mode, Mode::Split);
    assert_eq!(found.reading_position.session, Some(reading));
    assert_eq!(crate::workspace::DISK_HYDRATIONS.with(|n| n.get()), 2);

    let cold = state.docs[400].id;
    state.close(400);
    assert!(state.docs.iter().all(|doc| doc.id != cold));
    let mut restarted = State { session: Session::load_managed(path), ..Default::default() };
    restarted.restore_session();
    assert_eq!(restarted.docs.len(), 999);
    assert!(restarted.docs.iter().all(|d| d.path.as_ref() != Some(&paths[400])));
    assert_eq!(restarted.active_doc().unwrap().path.as_ref(), Some(&paths[500]));
    assert_eq!(fs::read_to_string(active).unwrap(), "# Active on launch\n\nActive content.");
}

#[cfg(unix)]
#[test]
fn expanded_session_checks_aliases_only_when_activated_and_does_not_open_a_second_editor() {
    use nomder_core::session::{Snapshot, Tab};

    let fixture = Fixture::new();
    let path = fixture.0.join("open-tabs-v1");
    let original = fixture.file("original.md", "# One authoritative editor");
    let alternate = fixture.0.join("alias.md");
    std::os::unix::fs::symlink(&original, &alternate).unwrap();
    let tabs = [original.clone(), alternate.clone()].into_iter().map(|target| Tab {
        target: Target::Named(target),
        view: View::Editor,
        caret: 4,
        pinned: false,
        reading: None,
        continuous: None,
    });
    Session::load_v5(path.clone()).save(Snapshot::new(
        tabs, Some(&Target::Named(original.clone())),
    )).unwrap();
    let mut state = State { session: Session::load_managed(path), ..Default::default() };
    state.restore_session();
    assert_eq!(state.docs.len(), 2);
    assert_eq!(state.active_doc().unwrap().path.as_ref(), Some(&original));
    assert!(state.activate_tab(state.docs[1].id));
    assert!(state.active_doc().is_none());
    assert!(state.status.contains("already open"), "{}", state.status);
    assert!(state.save_at(1, alternate).is_err());
    assert_eq!(fs::read_to_string(original).unwrap(), "# One authoritative editor");
}

#[test]
fn invalid_managed_session_is_visible_without_overwriting_its_bytes() {
    let fixture = Fixture::new();
    let path = fixture.0.join("open-tabs-v1");
    fs::write(&path, b"Nomder open tabs v5").unwrap();
    let mut state = State { session: Session::load_managed(path.clone()), ..Default::default() };
    state.restore_session();
    assert!(state.session_warning.as_deref().unwrap().contains("will not overwrite"));
    let original = fixture.file("still-readable.md", "# Normal files still open");
    state.open(std::slice::from_ref(&original));
    state.persist_session();
    assert_eq!(state.active_doc().unwrap().path.as_ref(), Some(&original));
    assert_eq!(fs::read(path).unwrap(), b"Nomder open tabs v5");
}

#[test]
fn expanded_session_preserves_recovered_named_edits_and_closed_draft_tombstones() {
    use nomder_core::{
        drafts::{Drafts, Snapshot as Draft},
        session::{Snapshot, Tab, Untitled},
    };

    let fixture = Fixture::new();
    let file = fixture.0.join("open-tabs-v1");
    let original = fixture.file("recovered.md", "# Original");
    let cold = fixture.file("cold.md", "# No startup body read");
    let removed = Untitled { id: 417, number: 3 };
    let live = Untitled { id: 431, number: 4 };
    {
        let (store, _) = Drafts::open(&fixture.0).unwrap();
        store.save(store.new_key(91), Draft {
            path: Some(&original),
            hint: "Recovered named tab",
            saved: "# Original",
            text: "# Local recovery must survive",
            bom: false,
            caret: 7,
        }).unwrap();
        store.close_untitled(removed.id, None).unwrap();
    }
    let target = Target::Named(original.clone());
    let entries = [
        Target::Named(cold),
        Target::Untitled(removed),
        target.clone(),
        Target::Untitled(live),
    ];
    Session::load_v5(file.clone()).save(Snapshot::new(entries.into_iter().map(|target| Tab {
        target, view: View::Preview, caret: 1, pinned: false, reading: None, continuous: None,
    }), Some(&target))).unwrap();
    let mut state = State { session: Session::load_managed(file), ..Default::default() };
    state.load_drafts_at(&fixture.0).unwrap();
    state.restore_session();
    assert_eq!(state.docs.len(), 3);
    assert!(state.docs.iter().all(|doc| doc.untitled != Some(removed)));
    assert!(!state.docs[0].resident());
    assert_eq!(state.docs[2].untitled, Some(live));
    let recovered = state.active_doc().unwrap();
    assert_eq!(recovered.path.as_ref(), Some(&original));
    assert_eq!(recovered.editor().text, "# Local recovery must survive");
    assert_eq!(recovered.editor().focus, 7);
    assert_eq!(recovered.mode, Mode::Editor);
    assert!(recovered.dirty());
    assert_eq!(fs::read_to_string(original).unwrap(), "# Original");
}

#[test]
fn expanded_tab_strip_keeps_real_targets_reachable_without_mounting_1000_nodes() {
    use nomder_core::session::{Snapshot, Tab};

    let fixture = Fixture::new();
    let path = fixture.0.join("open-tabs-v1");
    let mid = fixture.file("tab-500.md", "# Visible midpoint");
    let last = fixture.file("tab-999.md", "# Visible initially");
    let entries = (0..1000).map(|i| Tab {
        target: Target::Named(fixture.0.join(format!("tab-{i:03}.md"))),
        view: View::Preview,
        caret: 0,
        pinned: i < 10,
        reading: None,
        continuous: None,
    });
    Session::load_managed(path.clone()).save(Snapshot::new(
        entries, Some(&Target::Named(last.clone())),
    )).unwrap();
    let mut state = State { session: Session::load_managed(path), ..Default::default() };
    state.restore_session();
    let mut rt = crate::app::build()
        .with_state(state)
        .headless_runtime((957., 522.), rune::Env::new(false, 1.0));
    rt.frame(0.0);
    settle(&mut rt);
    assert_eq!(rt.state.docs.len(), 1000);
    let mounted = |rt: &rune::Runtime<State>| {
        rt.state.docs.iter().filter(|d| rt.find(&format!("select-{}", d.id)).is_some()).count()
    };
    assert!(mounted(&rt) <= 16, "mounted {} tab cells", mounted(&rt));
    assert_eq!(rt.state.active_doc().unwrap().path.as_ref(), Some(&last));
    let last_id = rt.state.docs[999].id;
    let last_x = rt.find(&format!("select-{last_id}")).expect("the last active tab is mounted").0;
    assert!((0. ..835.).contains(&last_x), "last tab not in viewport: {last_x}");

    let middle_id = rt.state.docs[500].id;
    rt.click("open-tabs-button");
    settle(&mut rt);
    assert!(rt.state.tab_picker.is_open(), "the keyboard-searchable tab picker did not open");
    crate::menu_tests::key(&mut rt, rune::Key::Text("tab-500.md".into()));
    settle(&mut rt);
    crate::menu_tests::key(&mut rt, rune::Key::Enter);
    settle(&mut rt);
    assert!(!rt.state.tab_picker.is_open());
    let center = rt.find(&format!("select-{middle_id}")).expect("the middle tab is mounted").0;
    assert!((0. ..835.).contains(&center), "middle tab not in viewport: {center}");
    assert_eq!(rt.state.active_doc().unwrap().path.as_ref(), Some(&mid));
    assert!(rt.find(&format!("select-{last_id}")).is_none());
    assert!(mounted(&rt) <= 16);
    rt.update(|s, tx| s.cycle_tab(false, tx));
    settle(&mut rt);
    assert_eq!(rt.state.active_index(), Some(501));
    assert!(mounted(&rt) <= 16);

    // The laid-out cells and virtual gaps share the same coordinates. A
    // pointer move animates the neighbor without changing the persistent
    // order until release; pinning then reveals the new group membership.
    let dragged = rt.state.docs[501].id;
    let (x, y) = rt.find(&format!("select-{dragged}")).unwrap();
    let (neighbor_x, _) = rt.find(&format!("select-{middle_id}")).unwrap();
    rt.pointer_down(x, y);
    rt.pointer_move(neighbor_x - 8., y);
    settle(&mut rt);
    assert_eq!(rt.state.docs[501].id, dragged);
    let shifted = rt.find(&format!("select-{middle_id}")).unwrap().0;
    assert!(shifted > neighbor_x + 100., "{neighbor_x} -> {shifted}");
    rt.pointer_up(neighbor_x - 8., y);
    settle(&mut rt);
    assert_eq!(rt.state.docs[500].id, dragged);
    assert_eq!(rt.state.active_id(), Some(dragged));
    rt.click(&format!("pin-{dragged}"));
    settle(&mut rt);
    assert_eq!(rt.state.active_index(), Some(10));
    assert!(rt.state.docs[10].pinned);
    assert_eq!(rt.state.active_id(), Some(dragged));
    assert!(mounted(&rt) <= 16);
}

#[test]
fn opening_a_thousand_explicit_files_reads_one_named_body_before_activation() {
    let fixture = Fixture::new();
    let path = fixture.0.join("open-tabs-v1");
    let paths = (0..1000).map(|i| {
        fixture.file(&format!("explicit-{i:04}.md"), "# Explicit bulk file")
    }).collect::<Vec<_>>();
    let mut state = State { session: Session::load_managed(path.clone()), ..Default::default() };
    state.close(0);
    crate::workspace::DISK_HYDRATIONS.with(|n| n.set(0));
    state.open(&paths);
    assert_eq!(state.docs.len(), 1000);
    assert!(state.docs.iter().map(|d| d.path.as_ref().unwrap()).eq(paths.iter()));
    assert_eq!(state.docs.iter().filter(|d| d.resident()).count(), 1);
    assert_eq!(state.active_doc().unwrap().path.as_ref(), paths.last());
    assert!(state.status.is_empty());
    assert_eq!(state.recent.paths().len(), 20);
    assert!(state.activate_tab(state.docs[123].id));
    assert_eq!(state.active_doc().unwrap().path.as_ref(), Some(&paths[123]));
    assert_eq!(state.docs.iter().filter(|d| d.resident()).count(), 2);
    state.persist_session();
    let snapshot = Session::load_managed(path);
    assert!(snapshot.expanded());
    assert_eq!(snapshot.snapshot().tabs().len(), 1000);
}
