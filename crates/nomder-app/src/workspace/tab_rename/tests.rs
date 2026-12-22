#![cfg(any(target_os = "linux", windows))]
use super::*;
use std::{
    fs as disk,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static N: AtomicU64 = AtomicU64::new(0);
        let p = std::env::temp_dir().join(format!(
            "nomder-path-ui-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        disk::create_dir(&p).unwrap();
        Self(disk::canonicalize(p).unwrap())
    }
    fn open_two(&self) -> (State, PathBuf, PathBuf) {
        let a = self.0.join("first.md");
        let b = self.0.join("second.md");
        disk::write(&a, "disk version").unwrap();
        disk::write(&b, "visible").unwrap();
        let mut s = State::default();
        s.docs.clear();
        s.open(&[a.clone(), b.clone()]);
        (s, a, b)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = disk::remove_dir_all(&self.0);
    }
}
#[test]
fn rename_inactive_pinned_dirty_file_preserves_order_focus_caret_and_bytes() {
    let f = Fixture::new();
    let (mut s, a, b) = f.open_two();
    let id = s.docs[0].id;
    let active = s.active_doc().unwrap().id;
    s.docs[0].pinned = true;
    s.docs[0].replace_editor(TextEdit::new("unsaved text"));
    s.docs[0].editor_mut().set_caret(5);
    let new = f.0.join("改名.md");
    s.start_named_rename(id).unwrap();
    s.rename_name = TextEdit::new("改名.md");
    s.commit_tab_rename().unwrap();
    assert_eq!(
        s.docs.iter().map(|d| d.id).collect::<Vec<_>>(),
        vec![id, active]
    );
    assert_eq!(s.active_doc().unwrap().path.as_ref(), Some(&b));
    assert!(s.docs[0].pinned);
    assert_eq!(s.docs[0].editor().text, "unsaved text");
    assert_eq!(s.docs[0].editor().focus, 5);
    assert!(s.docs[0].dirty());
    assert_eq!(s.docs[0].path.as_ref(), Some(&new));
    assert_eq!(disk::read_to_string(new.clone()).unwrap(), "disk version");
    assert!(!a.exists());
    assert!(s.recent.paths().contains(&new));
    assert!(!s.recent.paths().contains(&a));
}
#[test]
fn disallow_collision_and_replaced_source_without_state_commit() {
    let f = Fixture::new();
    let (mut s, a, b) = f.open_two();
    let id = s.docs[0].id;
    let recent = s.recent.paths().to_vec();
    s.start_named_rename(id).unwrap();
    s.rename_name = TextEdit::new("second.md");
    assert!(s.commit_tab_rename().is_err());
    assert_eq!(s.docs[0].path.as_ref(), Some(&a));
    assert_eq!(s.recent.paths(), recent);
    assert_eq!(disk::read_to_string(&b).unwrap(), "visible");
    let backup = f.0.join("moved.md");
    disk::rename(&a, &backup).unwrap();
    disk::write(&a, "disk version").unwrap();
    s.rename_name = TextEdit::new("new.md");
    assert!(s.commit_tab_rename().is_err());
    assert_eq!(s.docs[0].path.as_ref(), Some(&a));
    assert!(a.exists());
    assert!(!f.0.join("new.md").exists());
    assert_eq!(s.recent.paths(), recent);
}
#[test]
fn stale_dialog_never_renames_replacement_tab() {
    let f = Fixture::new();
    let (mut s, a, b) = f.open_two();
    let id = s.docs[0].id;
    s.start_named_rename(id).unwrap();
    s.docs.remove(0);
    assert!(s.activate_tab(s.docs[0].id));
    s.rename_name = TextEdit::new("new.md");
    assert!(s.commit_tab_rename().is_err());
    assert!(a.exists());
    assert!(b.exists());
    assert!(!f.0.join("new.md").exists());
}
