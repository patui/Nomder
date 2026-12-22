use crate::workspace::Close;
use crate::workspace::State;
use nomder_core::{files::read_disk, outline::headings};
use rune::TextEdit;
use rune_kit::markdown::{self, Case};
use std::{fs, path::PathBuf};
#[test]
fn outline_ignores_code() {
    let h = headings("# Hello\n\n```md\n# Not a heading\n```\n\n## 中文 **标题**\n");
    assert_eq!(h.len(), 2);
    assert_eq!(h[1].title, "中文 标题");
}
#[test]
fn close_last_tab() {
    let mut s = State::default();
    s.close(0);
    assert!(s.docs.is_empty());
    assert!(s.active_doc().is_none());
}
#[test]
fn open_refresh_and_deduplicate() {
    let p = std::env::temp_dir().join(format!("nomder-refresh-{}.md", std::process::id()));
    fs::write(&p, "# First").unwrap();
    let mut s = State::default();
    s.open(&[p.clone(), p.clone()]);
    assert_eq!(s.docs.len(), 2);
    assert_eq!(s.active_index().unwrap(), 1);
    assert_eq!(s.docs[1].outline[0].title, "First");
    fs::write(&p, "# Second heading").unwrap();
    assert!(s.refresh(false));
    assert_eq!(s.docs[1].outline[0].title, "Second heading");
    fs::remove_file(p).unwrap();
}
#[test]
fn search_rendered_text() {
    assert_eq!(
        markdown::find("**Hello** hello", "hello", Case::Insensitive).len(),
        2
    );
}
#[test]
fn invalid_utf8() {
    let p = std::env::temp_dir().join(format!("nomder-test-{}.md", std::process::id()));
    fs::write(&p, [0xff]).unwrap();
    assert!(read_disk(&p).is_err());
    fs::remove_file(p).unwrap();
}
fn temp_doc(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("nomder-{tag}-{}.md", std::process::id()))
}

#[test]
fn saves_utf8_bom_and_leaves_other_tabs_untouched() {
    let p = temp_doc("save");
    let other = temp_doc("other");
    fs::write(&p, b"\xef\xbb\xbf# Old\r\n").unwrap();
    fs::write(&other, "Other").unwrap();
    let mut s = State::default();
    s.open(&[p.clone(), other.clone()]);
    s.docs[1].replace_editor(TextEdit::new("# 中文\r\n"));
    assert!(s.docs[1].dirty());
    s.save_at(1, p.clone()).unwrap();
    assert!(!s.docs[1].dirty());
    assert_eq!(&fs::read(&p).unwrap()[..3], b"\xef\xbb\xbf");
    assert_eq!(read_disk(&p).unwrap().text, "# 中文\r\n");
    assert_eq!(fs::read_to_string(&other).unwrap(), "Other");
    fs::remove_file(p).unwrap();
    fs::remove_file(other).unwrap();
}

#[test]
fn detects_disk_conflict_and_protects_both_versions() {
    let p = temp_doc("conflict");
    let copy = temp_doc("copy");
    fs::write(&p, "Original").unwrap();
    let mut s = State::default();
    s.open(std::slice::from_ref(&p));
    s.docs[1].replace_editor(TextEdit::new("Local edit"));
    fs::write(&p, "External edit").unwrap();
    assert!(s.refresh(true));
    assert!(s.docs[1].disk_changed);
    assert_eq!(s.docs[1].editor().text, "Local edit");
    assert!(s.save_at(1, p.clone()).is_err());
    assert_eq!(fs::read_to_string(&p).unwrap(), "External edit");
    fs::write(&copy, "Existing").unwrap();
    assert!(s.save_at(1, copy.clone()).is_err());
    assert_eq!(fs::read_to_string(&copy).unwrap(), "Existing");
    fs::remove_file(&copy).unwrap();
    s.save_at(1, copy.clone()).unwrap();
    assert_eq!(fs::read_to_string(&copy).unwrap(), "Local edit");
    fs::remove_file(p).unwrap();
    fs::remove_file(copy).unwrap();
}

#[test]
fn closing_a_dirty_tab_does_not_discard_it() {
    let mut s = State::default();
    s.docs[0].replace_editor(TextEdit::new("Do not lose this"));
    s.request_close(0);
    assert!(matches!(s.pending_close, Some(Close::Tab(0))));
    assert_eq!(s.docs[0].editor().text, "Do not lose this");
}

#[test]
fn batch_close_keeps_dirty_tabs() {
    let left = temp_doc("batch-left");
    let right = temp_doc("batch-right");
    fs::write(&left, "Left").unwrap();
    fs::write(&right, "Right").unwrap();
    let mut s = State::default();
    s.open(&[left.clone(), right.clone()]);
    s.docs[1].replace_editor(TextEdit::new("Unsaved left"));
    s.close_group(0, true);
    assert_eq!(s.docs.len(), 2);
    assert_eq!(s.docs[1].editor().text, "Unsaved left");
    assert!(s.status.contains("Kept 1"));
    fs::remove_file(left).unwrap();
    fs::remove_file(right).unwrap();
}

#[test]
fn notification_reads_same_size_and_mtime_without_reloading_own_saved_bytes() {
    use std::collections::HashSet;
    let path = temp_doc("watch-same-stamp");
    let other = temp_doc("watch-unrelated");
    fs::write(&path, "# First").unwrap();
    fs::write(&other, "# Other").unwrap();
    let mut s = State::default();
    s.open(&[path.clone(), other.clone()]);
    let ids = HashSet::from([fs::canonicalize(&path).unwrap()]);
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    fs::write(&path, "# Third").unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(modified))
        .unwrap();
    fs::write(&other, "# Unrelated edit").unwrap();
    assert!(s.refresh_watched(&ids));
    assert_eq!(s.docs[1].editor().text, "# Third");
    assert_eq!(
        s.docs[2].editor().text, "# Other",
        "notification scope is just the changed path"
    );
    s.docs[1].replace_editor(TextEdit::new("# Own save"));
    s.docs[1].editor_mut().set_caret(4);
    s.save_at(1, path.clone()).unwrap();
    let rev = s.docs[1].preview_revision;
    assert!(!s.refresh_watched(&ids));
    assert_eq!(s.docs[1].preview_revision, rev);
    assert_eq!(
        s.docs[1].editor().focus, 4,
        "a self-notification must not reload"
    );
    fs::remove_file(path).unwrap();
    fs::remove_file(other).unwrap();
}

#[test]
fn external_deletion_retains_last_copy_recreation_reloads_and_preserves_caret() {
    use crate::workspace::Mode;
    use std::collections::HashSet;
    let path = temp_doc("watch-recreated");
    fs::write(&path, "Start\nread here\nEnd\n").unwrap();
    let mut s = State::default();
    s.open(std::slice::from_ref(&path));
    let ids = HashSet::from([fs::canonicalize(&path).unwrap()]);
    s.docs[1].sync_mode(Mode::Split);
    s.docs[1].editor_mut().set_caret("Start\nread".len());
    fs::remove_file(&path).unwrap();
    assert!(s.refresh_watched(&ids));
    assert!(s.docs[1].disk_changed);
    assert_eq!(s.docs[1].editor().text, "Start\nread here\nEnd\n");
    fs::write(&path, "# New intro\nnext here\n").unwrap();
    assert!(s.refresh_watched(&ids));
    assert!(!s.docs[1].disk_changed);
    assert_eq!(s.docs[1].editor().text, "# New intro\nnext here\n");
    assert_eq!(s.docs[1].mode, Mode::Split);
    assert_eq!(s.docs[1].editor().focus, "# New intro\nnext".len());
    fs::remove_file(path).unwrap();
}

#[test]
fn watcher_conflict_never_replaces_dirty_recovery_or_external_file() {
    use crate::menu_tests::Fixture;
    use std::collections::HashSet;
    let f = Fixture::new();
    let path = f.file("watch-recovery.md", "# Original");
    let recovery = f.0.join("journal");
    let mut s = State::default();
    s.autosave = true;
    s.load_drafts_at(&recovery).unwrap();
    s.open(std::slice::from_ref(&path));
    let ids = HashSet::from([fs::canonicalize(&path).unwrap()]);
    s.docs[1].replace_editor(TextEdit::new("# Private local edit"));
    fs::write(&path, "# Changed by another editor").unwrap();
    assert!(s.refresh_watched(&ids));
    assert!(s.docs[1].disk_changed);
    assert_eq!(s.docs[1].editor().text, "# Private local edit");
    assert!(s.auto_commit(1));
    assert!(s.docs[1].draft_key.is_some());
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "# Changed by another editor"
    );
    drop(s); // A live process owns its journal until it exits.
    let mut restored = State::default();
    restored.autosave = true;
    restored.load_drafts_at(&recovery).unwrap();
    let d = restored.active_doc().unwrap();
    assert_eq!(d.editor().text, "# Private local edit");
    assert!(d.path.is_none());
}
