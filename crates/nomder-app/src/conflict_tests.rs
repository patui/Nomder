//! Real workspace/UI actions on synthetic files (no user paths or data).
use crate::menu_tests::{Fixture, active_path, edit, key, more, runtime, settle};
use crate::workspace::State;
use rune::{FileDialogKind, Key, Runtime};
use std::{collections::HashSet, fs, path::Path};

const INITIAL: &str = "# ORIGINAL\r\n";
const EXTERNAL: &str = "# EXTERNAL\r\n";
const EXTERNAL_AGAIN: &str = "# NEW-DISK\r\n";

fn external(rt: &mut Runtime<State>, path: &Path, text: &str) {
    // Atomic replacement, same length and stamp: feed the watcher route, not
    // an arbitrary sleep waiting for the polling fallback to notice a change.
    let modified = fs::metadata(path).unwrap().modified().unwrap();
    let swap = path.with_extension("replacement");
    fs::write(&swap, text).unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&swap)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(modified))
        .unwrap();
    #[cfg(windows)]
    fs::remove_file(path).unwrap();
    fs::rename(swap, path).unwrap();
    rt.update(|s, _| {
        s.refresh_watched(&HashSet::from([fs::canonicalize(path).unwrap()]));
    });
    settle(rt);
}

fn conflict(f: &Fixture) -> (Runtime<State>, std::path::PathBuf, String) {
    let source = f.file("Origin.md", INITIAL);
    let mut rt = runtime(std::slice::from_ref(&source));
    rt.update(|s, _| s.load_drafts_at(&f.0.join("profile")).unwrap());
    edit(&mut rt, "LOCAL");
    let local = rt.state.active_doc().unwrap().editor().text.clone();
    external(&mut rt, &source, EXTERNAL);
    let d = rt.state.active_doc().unwrap();
    assert!(d.dirty() && d.disk_changed);
    assert_eq!(d.editor().text, local);
    (rt, source, local)
}

#[test]
fn external_conflict_actions_are_visible_even_with_status_and_session_warning() {
    let f = Fixture::new();
    let (mut rt, source, local) = conflict(&f);
    rt.update(|s, _| {
        s.status = "Unrelated action status".into();
        s.session_warning = Some("Unrelated session warning".into());
    });
    settle(&mut rt);
    assert!(
        rt.find("conflict-save-as").is_some()
            && rt.find("conflict-reload").is_some()
            && rt.find("workspace-status").is_some(),
        "both conflict actions must be reachable without hiding session status"
    );
    assert_eq!(rt.state.active_doc().unwrap().editor().text, local);
    assert_eq!(fs::read(source).unwrap(), EXTERNAL.as_bytes());
}

#[test]
fn external_conflict_never_writebacks_when_path_returns_to_previous_bytes() {
    let f = Fixture::new();
    let (mut rt, source, local) = conflict(&f);
    external(&mut rt, &source, INITIAL);
    rt.update(|s, _| {
        let i = s.active_index().unwrap();
        assert!(s.auto_commit(i), "local journal should be usable");
    });
    assert_eq!(
        fs::read(&source).unwrap(),
        INITIAL.as_bytes(),
        "an observed conflict must not resolve by writing local edits into the original"
    );
    assert!(rt.state.active_doc().unwrap().dirty());
    assert_eq!(rt.state.active_doc().unwrap().editor().text, local);
}

#[test]
fn external_conflict_under_existing_save_as_cannot_save_back_to_original() {
    let f = Fixture::new();
    let (mut rt, source, local) = conflict(&f);
    more(&mut rt, "save-as");
    assert_eq!(rt.file_dialog().unwrap().0, FileDialogKind::Save);
    external(&mut rt, &source, INITIAL);
    rt.resolve_file_dialog(Some(source.clone())).unwrap();
    settle(&mut rt);
    assert_eq!(
        fs::read(&source).unwrap(),
        INITIAL.as_bytes(),
        "legacy Save As must not silently overwrite the conflicted source"
    );
    assert_eq!(active_path(&rt), Some(source.as_path()));
    assert_eq!(rt.state.active_doc().unwrap().editor().text, local);
    assert!(rt.state.active_doc().unwrap().dirty());
}

fn local_editor(rt: &Runtime<State>, source: &Path, local: &str) {
    let d = rt.state.active_doc().unwrap();
    assert_eq!(d.path.as_deref(), Some(source));
    assert!(d.has_disk_conflict());
    assert_eq!(d.editor().text, local);
}

fn choose_conflict_copy(rt: &mut Runtime<State>) {
    rt.click("conflict-save-as");
    settle(rt);
    let dialog = rt.file_dialog().expect("conflict Save As opens a picker");
    assert_eq!(dialog.0, FileDialogKind::Save);
}

fn confirm_reload(rt: &mut Runtime<State>) {
    rt.click("conflict-reload");
    settle(rt);
    assert!(rt.find("conflict-keep-editing").is_some());
    rt.click("conflict-confirm-reload");
    settle(rt);
}

#[test]
fn external_conflict_copy_cancels_stale_selection_and_rejects_existing_or_same_path() {
    let f = Fixture::new();
    let (mut rt, source, local) = conflict(&f);
    let other = f.file("Other.md", "# Neighbor");
    let existing = f.0.join("New.md");
    let stale = f.0.join("Stale.md");
    let invalid = f.0.join("Extension.log");
    let caret = rt.state.active_doc().unwrap().editor().focus;
    let selection = rt.state.active_id();
    choose_conflict_copy(&mut rt);
    rt.resolve_file_dialog(None).unwrap();
    settle(&mut rt);
    local_editor(&rt, &source, &local);
    assert_eq!(rt.state.active_doc().unwrap().editor().focus, caret);
    assert!(rt.state.active_doc().unwrap().draft_key.is_some());

    let same_via_parent = f.0.join("inside");
    fs::create_dir(&same_via_parent).unwrap();
    for path in [
        same_via_parent.join("..").join("Origin.md"),
        invalid.clone(),
    ] {
        choose_conflict_copy(&mut rt);
        rt.resolve_file_dialog(Some(path)).unwrap();
        settle(&mut rt);
        local_editor(&rt, &source, &local);
    }
    assert!(!invalid.exists());

    #[cfg(unix)]
    {
        let link = f.0.join("Source Alias.md");
        std::os::unix::fs::symlink(&source, &link).unwrap();
        choose_conflict_copy(&mut rt);
        rt.resolve_file_dialog(Some(link)).unwrap();
        settle(&mut rt);
        local_editor(&rt, &source, &local);
    }

    choose_conflict_copy(&mut rt);
    // Another ordinary program wins after this user opened the picker.
    fs::write(&existing, b"Other process won").unwrap();
    rt.resolve_file_dialog(Some(existing.clone())).unwrap();
    settle(&mut rt);
    assert_eq!(fs::read(existing).unwrap(), b"Other process won");
    local_editor(&rt, &source, &local);

    choose_conflict_copy(&mut rt);
    rt.update(|s, _| {
        s.open(std::slice::from_ref(&other));
        assert!(s.activate_tab(selection.unwrap()));
    });
    rt.resolve_file_dialog(Some(stale.clone())).unwrap();
    settle(&mut rt);
    assert!(
        !stale.exists(),
        "a tab-selection roundtrip must expire the picker callback"
    );
    local_editor(&rt, &source, &local);

    choose_conflict_copy(&mut rt);
    let fresh = f.0.join("Local copy");
    rt.resolve_file_dialog(Some(fresh.clone())).unwrap();
    settle(&mut rt);
    let fresh = fresh.with_extension("md");
    assert_eq!(rt.state.active_id(), selection);
    assert_eq!(active_path(&rt), Some(fresh.as_path()));
    assert_eq!(rt.state.active_doc().unwrap().editor().focus, caret);
    assert!(!rt.state.active_doc().unwrap().dirty());
    assert_eq!(fs::read(fresh).unwrap(), local.as_bytes());
    assert_eq!(fs::read(source).unwrap(), EXTERNAL.as_bytes());
    assert_eq!(fs::read(other).unwrap(), b"# Neighbor");
}

#[test]
fn external_conflict_reload_keeps_edits_on_cancel_missing_or_failed_journal() {
    let f = Fixture::new();
    let (mut rt, source, local) = conflict(&f);
    let caret = rt.state.active_doc().unwrap().editor().focus;
    let mode = rt.state.active_doc().unwrap().mode;
    rt.click("conflict-reload");
    settle(&mut rt);
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    assert!(rt.find("conflict-confirm-reload").is_none());
    local_editor(&rt, &source, &local);
    assert_eq!(rt.state.active_doc().unwrap().editor().focus, caret);
    assert_eq!(rt.state.active_doc().unwrap().mode, mode);

    fs::remove_file(&source).unwrap();
    confirm_reload(&mut rt);
    assert!(rt.state.status.contains("Your edits are still open"));
    assert!(!source.exists());
    local_editor(&rt, &source, &local);

    // Unsupported or invalid disk data must not displace the editor.
    fs::write(&source, [0xff, 0xfe]).unwrap();
    confirm_reload(&mut rt);
    assert!(rt.state.status.contains("UTF-8"));
    local_editor(&rt, &source, &local);
    assert_eq!(fs::read(&source).unwrap(), [0xff, 0xfe]);
    fs::write(&source, EXTERNAL_AGAIN).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let before = fs::metadata(&source).unwrap().permissions();
        fs::set_permissions(&source, fs::Permissions::from_mode(0)).unwrap();
        // A privileged test process may still read mode 000; on an ordinary
        // account assert the real OS read failure keeps the editor intact.
        if fs::read(&source).is_err() {
            confirm_reload(&mut rt);
            assert!(rt.state.status.contains("Could not reload safely"));
            local_editor(&rt, &source, &local);
        }
        fs::set_permissions(&source, before).unwrap();
        assert_eq!(fs::read(&source).unwrap(), EXTERNAL_AGAIN.as_bytes());
    }
    rt.update(|s, _| {
        let i = s.active_index().unwrap();
        assert!(s.auto_commit(i)); // establish a prior safe draft
    });
    let runs = f.0.join("profile/drafts");
    let folder = fs::read_dir(&runs).unwrap().next().unwrap().unwrap().path();
    // Fault the draft replacement itself. Renaming the run directory fails on
    // Windows (error 5) while this session holds its `.lock` open inside it.
    // Moving the unlocked `<tab>.draft` record aside and putting a directory at
    // its name makes the atomic rename of the new snapshot fail on every OS,
    // and keeps the prior record bytes intact for the recovery check below.
    let record = fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().is_some_and(|ext| ext == "draft"))
        .expect("prior draft record");
    let prior = fs::read(&record).unwrap();
    let parked = record.with_extension("parked");
    fs::rename(&record, &parked).unwrap();
    fs::create_dir(&record).unwrap();

    confirm_reload(&mut rt);
    assert!(rt.state.status.contains("Could not reload safely"));
    local_editor(&rt, &source, &local);
    assert_eq!(fs::read(&source).unwrap(), EXTERNAL_AGAIN.as_bytes());
    rt.click("conflict-save-as");
    settle(&mut rt);
    assert!(rt.file_dialog().is_none());
    assert!(rt.state.status.contains("Could not store a recovery draft"));
    local_editor(&rt, &source, &local);
    fs::remove_dir(&record).unwrap();
    fs::rename(&parked, &record).unwrap();
    assert_eq!(fs::read(&record).unwrap(), prior, "failed replacement kept the prior draft");
    drop(rt);
    let (_drafts, recovered) = nomder_core::drafts::Drafts::open(&f.0.join("profile")).unwrap();
    let [draft] = recovered.as_slice() else {
        panic!("prior draft should survive failed replacement")
    };
    assert_eq!(draft.path, None);
    assert_eq!(draft.text, local);
}

#[test]
fn external_conflict_reload_opens_latest_disk_and_recovers_detached_draft_after_clean_exit() {
    let f = Fixture::new();
    let (mut rt, source, local) = conflict(&f);
    let profile = f.0.join("profile");
    let other = f.file("Neighbor.md", "# untouched");
    let id = rt.state.active_id().unwrap();
    rt.update(|s, _| {
        s.open(std::slice::from_ref(&other));
        assert!(s.activate_tab(id));
    });
    settle(&mut rt);
    rt.click("conflict-reload");
    settle(&mut rt);
    rt.update(|s, _| {
        assert!(s.activate_tab(id + 1));
        assert!(s.activate_tab(id));
    });
    settle(&mut rt);
    assert!(rt.find("conflict-confirm-reload").is_none());
    local_editor(&rt, &source, &local);

    rt.click("conflict-reload");
    settle(&mut rt);
    external(&mut rt, &source, EXTERNAL_AGAIN);
    let caret = rt.state.active_doc().unwrap().editor().focus;
    rt.click("conflict-confirm-reload");
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    assert_eq!(d.id, id);
    assert_eq!(d.editor().text, EXTERNAL_AGAIN);
    assert!(d.draft_key.is_none() && !d.dirty() && !d.disk_changed);
    assert!(rt.find("conflict-reload").is_none());
    assert!(rt.state.status.contains("separate recovery draft"));
    assert_eq!(fs::read(&source).unwrap(), EXTERNAL_AGAIN.as_bytes());
    assert_eq!(fs::read(&other).unwrap(), b"# untouched");

    rt.update(|s, tx| {
        s.autosave = true;
        s.request_exit(tx);
    });
    assert_eq!(rt.take_shell_request(), Some(rune::Shell::Quit));
    drop(rt);

    // Returning to the original baseline after the process exits cannot
    // rebind the independent draft or make it overwrite this disk revision.
    fs::write(&source, INITIAL).unwrap();
    let mut reopened = runtime(std::slice::from_ref(&source));
    reopened.update(|s, _| {
        s.autosave = true;
        s.load_drafts_at(&profile).unwrap();
        assert!(s.flush_autosave());
    });
    let recovered = reopened.state.active_doc().unwrap();
    assert_eq!(recovered.path, None);
    assert_eq!(recovered.editor().text, local);
    assert_eq!(recovered.editor().focus, caret);
    assert_eq!(reopened.state.docs[1].editor().text, INITIAL);
    assert_eq!(fs::read(source).unwrap(), INITIAL.as_bytes());
}

#[test]
fn external_conflict_first_seen_by_save_detaches_the_draft_before_return() {
    let f = Fixture::new();
    let source = f.file("Before watcher.md", INITIAL);
    let profile = f.0.join("profile");
    let mut rt = runtime(std::slice::from_ref(&source));
    rt.update(|s, _| s.load_drafts_at(&profile).unwrap());
    edit(&mut rt, "LOCAL");
    let local = rt.state.active_doc().unwrap().editor().text.clone();
    // Do not feed a watcher event. The actual autosave path must classify its
    // own freshly read baseline mismatch, not depend on a later watcher probe.
    rt.update(|s, _| {
        fs::write(&source, EXTERNAL).unwrap();
        assert!(s.auto_commit(s.active_index().unwrap()));
    });
    local_editor(&rt, &source, &local);
    assert_eq!(fs::read(&source).unwrap(), EXTERNAL.as_bytes());
    drop(rt);
    fs::write(&source, INITIAL).unwrap();
    let mut reopened = runtime(&[]);
    reopened.update(|s, _| {
        s.load_drafts_at(&profile).unwrap();
        assert!(s.flush_autosave());
    });
    assert_eq!(active_path(&reopened), None);
    assert_eq!(reopened.state.active_doc().unwrap().editor().text, local);
    assert_eq!(fs::read(source).unwrap(), INITIAL.as_bytes());
}

#[test]
fn external_conflict_reload_rejects_confirmation_for_an_older_editor_revision() {
    let f = Fixture::new();
    let (mut rt, source, before) = conflict(&f);
    rt.click("conflict-reload");
    settle(&mut rt);
    rt.update(|s, _| {
        s.active_doc_mut()
            .unwrap()
            .editor_mut()
            .insert("Second edit")
    });
    let latest = rt.state.active_doc().unwrap().editor().text.clone();
    assert_ne!(before, latest);
    rt.click("conflict-confirm-reload");
    settle(&mut rt);
    assert!(rt.state.status.contains("request Reload again"));
    local_editor(&rt, &source, &latest);
    assert_eq!(fs::read(source).unwrap(), EXTERNAL.as_bytes());
}

#[test]
fn an_ordinary_dialog_opened_before_conflict_cannot_apply_its_result_after_tab_roundtrip() {
    let f = Fixture::new();
    let source = f.file("Origin.md", INITIAL);
    let mut rt = runtime(std::slice::from_ref(&source));
    rt.update(|s, _| s.load_drafts_at(&f.0.join("profile")).unwrap());
    edit(&mut rt, "LOCAL");
    let local = rt.state.active_doc().unwrap().editor().text.clone();
    let id = rt.state.active_id().unwrap();
    more(&mut rt, "save-as");
    external(&mut rt, &source, EXTERNAL);
    rt.update(|s, _| {
        assert!(s.activate_tab(0));
        assert!(s.activate_tab(id));
    });
    let target = f.0.join("stale-ordinary-copy.md");
    rt.resolve_file_dialog(Some(target.clone())).unwrap();
    settle(&mut rt);
    assert!(!target.exists());
    local_editor(&rt, &source, &local);
    assert_eq!(fs::read(source).unwrap(), EXTERNAL.as_bytes());
}

#[test]
fn first_manual_save_conflict_is_durable_before_the_next_poll() {
    use nomder_core::drafts::{Drafts, Snapshot};
    let f = Fixture::new();
    let source = f.file("Origin.md", INITIAL);
    let profile = f.0.join("profile");
    let local = "LOCAL edit predating the conflict\r\n";
    let (store, _) = Drafts::open(&profile).unwrap();
    store
        .save(
            store.new_key(1),
            Snapshot {
                path: Some(&source),
                hint: "",
                saved: INITIAL,
                text: local,
                bom: false,
                caret: 10,
            },
        )
        .unwrap();
    drop(store);
    let mut rt = runtime(&[]);
    rt.update(|s, tx| {
        s.load_drafts_at(&profile).unwrap();
        assert_eq!(s.active_doc().unwrap().path.as_ref(), Some(&source));
        fs::write(&source, EXTERNAL).unwrap();
        s.save(tx, false);
        assert!(s.status.contains("File changed on disk"));
        assert!(s.active_doc().unwrap().has_disk_conflict());
    });
    // No next polling/paint/regular exit step: an acknowledgement must never
    // leave behind an older binding that could write the source after restart.
    drop(rt);
    fs::write(&source, INITIAL).unwrap();
    let (_store, recovered) = Drafts::open(&profile).unwrap();
    let [draft] = recovered.as_slice() else {
        panic!("one durable journal expected")
    };
    assert_eq!(
        draft.path, None,
        "the older checkpoint could rebind to the original"
    );
    assert_eq!(draft.text, local);
    assert_eq!(fs::read(source).unwrap(), INITIAL.as_bytes());
}

#[test]
fn manual_conflict_copy_without_autosave_keeps_edits_and_refuses_the_deleted_source_alias() {
    let f = Fixture::new();
    let source = f.file("Origin.md", INITIAL);
    let mut rt = runtime(std::slice::from_ref(&source));
    assert!(!rt.state.autosave && rt.state.drafts.is_none());
    edit(&mut rt, "LOCAL");
    let local = rt.state.active_doc().unwrap().editor().text.clone();
    external(&mut rt, &source, EXTERNAL);
    fs::remove_file(&source).unwrap();
    confirm_reload(&mut rt);
    local_editor(&rt, &source, &local);
    choose_conflict_copy(&mut rt);
    rt.resolve_file_dialog(None).unwrap();
    settle(&mut rt);
    local_editor(&rt, &source, &local);
    let similar = f.0.join("origin.MD");
    choose_conflict_copy(&mut rt);
    rt.resolve_file_dialog(Some(similar.clone())).unwrap();
    settle(&mut rt);
    assert!(!source.exists() && !similar.exists());
    local_editor(&rt, &source, &local);
    assert!(rt.state.status.contains("different filename"));
    let copy = f.0.join("Distinct.md");
    choose_conflict_copy(&mut rt);
    rt.resolve_file_dialog(Some(copy.clone())).unwrap();
    settle(&mut rt);
    assert_eq!(fs::read(&copy).unwrap(), local.as_bytes());
    assert!(!source.exists() && !similar.exists());
    assert_eq!(active_path(&rt), Some(copy.as_path()));
}
