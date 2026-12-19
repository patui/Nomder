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
    assert_eq!(s.active, 1);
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
    s.docs[1].edit = TextEdit::new("# 中文\r\n");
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
    s.docs[1].edit = TextEdit::new("Local edit");
    fs::write(&p, "External edit").unwrap();
    assert!(s.refresh(true));
    assert!(s.docs[1].disk_changed);
    assert_eq!(s.docs[1].edit.text, "Local edit");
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
    s.docs[0].edit = TextEdit::new("Do not lose this");
    s.request_close(0);
    assert!(matches!(s.pending_close, Some(Close::Tab(0))));
    assert_eq!(s.docs[0].edit.text, "Do not lose this");
}

#[test]
fn batch_close_keeps_dirty_tabs() {
    let left = temp_doc("batch-left");
    let right = temp_doc("batch-right");
    fs::write(&left, "Left").unwrap();
    fs::write(&right, "Right").unwrap();
    let mut s = State::default();
    s.open(&[left.clone(), right.clone()]);
    s.docs[1].edit = TextEdit::new("Unsaved left");
    s.close_group(0, true);
    assert_eq!(s.docs.len(), 2);
    assert_eq!(s.docs[1].edit.text, "Unsaved left");
    assert!(s.status.contains("Kept 1"));
    fs::remove_file(left).unwrap();
    fs::remove_file(right).unwrap();
}
