use crate::{
    app,
    workspace::{Close, Mode, State},
};
use rune::{Env, FileDialogKind, Key, KeyEvent, PathAction, PathRequest, Runtime};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

static SEQ: AtomicU64 = AtomicU64::new(0);
pub(super) struct Fixture(pub(super) PathBuf);
impl Fixture {
    pub(super) fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "nomder-menu-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&p).unwrap();
        Self(p.canonicalize().unwrap())
    }
    pub(super) fn file(&self, name: &str, text: &str) -> PathBuf {
        let p = self.0.join(name);
        fs::write(&p, text).unwrap();
        p
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn runtime(paths: &[PathBuf]) -> Runtime<State> {
    let mut rt = app::build()
        .with_state(State::default())
        .headless_runtime((957., 522.), Env::new(false, 1.0));
    rt.update(|s, _| s.open(paths));
    rt.frame(0.0);
    rt
}
pub(super) fn settle(rt: &mut Runtime<State>) {
    for _ in 0..20 {
        rt.frame(1.0 / 60.0);
    }
}
pub(super) fn more(rt: &mut Runtime<State>, item: &str) {
    rt.click("more");
    settle(rt);
    assert!(rt.state.menu.is_more(), "⋮ did not open");
    rt.click(item);
    settle(rt);
}
fn context(rt: &mut Runtime<State>, id: u64, item: &str) {
    let (x, y) = rt
        .find(&format!("select-{id}"))
        .expect("tab must be visible");
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    settle(rt);
    assert_eq!(rt.state.tab_context.map(|(id, _)| id), Some(id));
    rt.click(item);
    settle(rt);
}
pub(super) fn key(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent::from(key));
    rt.frame(1.0 / 60.0);
}
pub(super) fn edit(rt: &mut Runtime<State>, letter: &str) {
    rt.click("mode-editor");
    settle(rt);
    key(rt, Key::Text(letter.into()));
    assert!(
        rt.state.docs[rt.state.active_index().unwrap()].dirty(),
        "editing did not reach selected tab"
    );
}
pub(super) fn active_path(rt: &Runtime<State>) -> Option<&Path> {
    rt.state.docs[rt.state.active_index().unwrap()].path.as_deref()
}
pub(super) fn open_ids(rt: &Runtime<State>) -> Vec<u64> {
    rt.state.docs.iter().map(|d| d.id).collect()
}

#[test]
fn more_open_selects_files_and_cancel_does_not_add_tab() {
    let f = Fixture::new();
    let a = f.file("中文 A.md", "# Alpha");
    let b = f.file("B.md", "# Beta");
    let mut rt = runtime(&[]);
    more(&mut rt, "open");
    assert_eq!(rt.file_dialog().unwrap().0, FileDialogKind::Open);
    assert!(rt.file_dialog_multiple());
    rt.resolve_file_dialog_files(Some(vec![a, b.clone()]))
        .unwrap();
    settle(&mut rt);
    assert_eq!(open_ids(&rt), vec![0, 1, 2]);
    assert_eq!(active_path(&rt), Some(b.as_path()));
    more(&mut rt, "open");
    rt.resolve_file_dialog_files(None).unwrap();
    settle(&mut rt);
    assert_eq!(open_ids(&rt), vec![0, 1, 2]);
}
#[test]
fn more_new_creates_a_focused_empty_tab() {
    let mut rt = runtime(&[]);
    more(&mut rt, "new");
    assert_eq!(open_ids(&rt), vec![0, 1]);
    assert_eq!(rt.state.docs[1].mode, Mode::Editor);
    assert!(rt.state.docs[1].editor().text.is_empty());
    assert!(rt.state.docs[1].editor().focused);
}
#[test]
fn more_save_writes_modified_file_and_not_other_document() {
    let f = Fixture::new();
    let a = f.file("A.md", "# Alpha");
    let b = f.file("B.md", "# Beta");
    let mut rt = runtime(&[a.clone(), b.clone()]);
    edit(&mut rt, "X");
    let expected = rt.state.docs[2].editor().text.clone();
    assert_eq!(fs::read_to_string(&b).unwrap(), "# Beta");
    more(&mut rt, "save");
    assert_eq!(fs::read_to_string(&b).unwrap(), expected);
    assert_eq!(fs::read_to_string(a).unwrap(), "# Alpha");
    assert!(!rt.state.docs[2].dirty());
    assert!(rt.state.status.is_empty());
}
#[test]
fn more_save_as_creates_copy_without_clobbering_existing_file() {
    let f = Fixture::new();
    let a = f.file("A.md", "# Alpha");
    let existing = f.file("Exists.md", "# Existing");
    let mut rt = runtime(std::slice::from_ref(&a));
    edit(&mut rt, "Z");
    let expected = rt.state.docs[1].editor().text.clone();
    more(&mut rt, "save-as");
    assert_eq!(rt.file_dialog().unwrap().0, FileDialogKind::Save);
    rt.resolve_file_dialog(Some(existing.clone())).unwrap();
    settle(&mut rt);
    assert_eq!(fs::read_to_string(existing).unwrap(), "# Existing");
    assert!(rt.state.docs[1].dirty());
    more(&mut rt, "save-as");
    rt.resolve_file_dialog(Some(f.0.join("副本"))).unwrap();
    settle(&mut rt);
    let copy = f.0.join("副本.md");
    assert_eq!(fs::read_to_string(&copy).unwrap(), expected);
    assert_eq!(fs::read_to_string(a).unwrap(), "# Alpha");
    assert_eq!(active_path(&rt), Some(copy.as_path()));
    assert!(!rt.state.docs[1].dirty());
}
#[test]
fn save_as_only_accepts_paths_that_nomder_can_reopen() {
    let f = Fixture::new();
    let source = f.file("Original.md", "# Original");
    let bad = f.0.join("report.log");
    let accepted = f.0.join("报告.TXT");
    let mut rt = runtime(std::slice::from_ref(&source));
    rt.update(|s, _| s.autosave = false);
    edit(&mut rt, "Z");
    let edited = rt.state.active_doc().unwrap().editor().text.clone();

    more(&mut rt, "save-as");
    rt.resolve_file_dialog(Some(bad.clone())).unwrap();
    settle(&mut rt);
    assert!(!bad.exists(), "unsupported Save As target was written");
    assert!(rt.state.status.contains(".md"));
    assert_eq!(active_path(&rt), Some(source.as_path()));
    assert!(rt.state.active_doc().unwrap().dirty());
    assert_eq!(fs::read_to_string(&source).unwrap(), "# Original");

    more(&mut rt, "save-as");
    rt.resolve_file_dialog(Some(accepted.clone())).unwrap();
    settle(&mut rt);
    assert_eq!(active_path(&rt), Some(accepted.as_path()));
    assert_eq!(fs::read_to_string(&accepted).unwrap(), edited);
    let reopened = runtime(&[accepted.clone()]);
    assert_eq!(active_path(&reopened), Some(accepted.as_path()));
    assert_eq!(reopened.state.active_doc().unwrap().editor().text, edited);
}

#[test]
fn more_find_shows_and_focuses_rendered_search_from_editor() {
    let f = Fixture::new();
    let a = f.file("A.md", "# Title\n\nNeedle and another Needle");
    let mut rt = runtime(&[a]);
    rt.click("mode-editor");
    settle(&mut rt);
    more(&mut rt, "show-find");
    assert!(rt.state.find_open);
    assert_eq!(rt.state.docs[1].mode, Mode::Split);
    assert!(rt.state.query.focused);
    key(&mut rt, Key::Text("Needle".into()));
    assert_eq!(rt.state.query.text, "Needle");
    assert_eq!(
        rune_kit::markdown::find(
            &rt.state.docs[1].editor().text,
            &rt.state.query.text,
            rune_kit::markdown::Case::Insensitive
        )
        .len(),
        2
    );
}
#[test]
fn document_outline_toggles_and_heading_is_clickable_without_duplicate_more_action() {
    let f = Fixture::new();
    let a = f.file("A.md", "# Title\n\n## Child");
    let mut rt = runtime(&[a]);
    rt.click("more");settle(&mut rt);
    assert!(rt.find("outline").is_none());
    rt.click("more");settle(&mut rt);
    rt.click("outline-direct");settle(&mut rt);
    assert!(rt.state.outline);
    assert!(rt.find("toc-1-1").is_some());
    rt.click("toc-1-1");settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().reading_position.outline_heading.map(|(_,_,i)|i),Some(1));
    rt.click("outline-direct");settle(&mut rt);
    assert!(!rt.state.outline);
    assert!(rt.find("toc-1-1").is_none());
}
#[test]
fn more_reload_reads_external_edit_and_is_disabled_on_dirty_tab() {
    let f = Fixture::new();
    let a = f.file("A.md", "# Before");
    let mut rt = runtime(std::slice::from_ref(&a));
    rt.click("more");
    settle(&mut rt);
    fs::write(&a, "# After").unwrap();
    assert_eq!(
        rt.state.docs[1].editor().text, "# Before",
        "test requires pre-reload state"
    );
    rt.click("reload");
    settle(&mut rt);
    assert_eq!(rt.state.docs[1].editor().text, "# After");
    edit(&mut rt, "X");
    let draft = rt.state.docs[1].editor().text.clone();
    rt.click("more");
    settle(&mut rt);
    fs::write(&a, "# External changes").unwrap();
    if let Some((x, y)) = rt.find("reload") {
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        settle(&mut rt);
    }
    assert_eq!(rt.state.docs[1].editor().text, draft);
    assert_eq!(fs::read_to_string(a).unwrap(), "# External changes");
}
#[test]
fn settings_theme_switches_both_ways() {
    let mut rt = runtime(&[]);
    assert!(!rt.state.is_dark());
    more(&mut rt, "settings");
    rt.click("settings-dark");
    settle(&mut rt);
    assert!(rt.state.is_dark());
    rt.click("settings-light");
    settle(&mut rt);
    assert!(!rt.state.is_dark());
}
#[test]
fn exit_paths_emit_real_shell_quit_and_guard_dirty_tabs() {
    for exit in ["exit", "window-close"] {
        let invoke = |rt: &mut Runtime<State>| {
            if exit == "exit" {
                more(rt, exit);
            } else {
                rt.click(exit);
                settle(rt);
            }
        };
        let mut clean = runtime(&[]);
        invoke(&mut clean);
        assert_eq!(
            clean.take_shell_request(),
            Some(rune::Shell::Quit),
            "{exit}"
        );

        let f = Fixture::new();
        let a = f.file("A.md", "# Alpha");
        let mut dirty = runtime(std::slice::from_ref(&a));
        edit(&mut dirty, "X");
        invoke(&mut dirty);
        assert_eq!(dirty.take_shell_request(), None);
        assert!(matches!(dirty.state.pending_close, Some(Close::Window)));
        dirty.click("keep-editing");
        settle(&mut dirty);
        assert!(dirty.state.pending_close.is_none());
        assert_eq!(dirty.take_shell_request(), None);
        assert!(dirty.state.docs[1].dirty());

        invoke(&mut dirty);
        dirty.click("discard");
        settle(&mut dirty);
        assert_eq!(dirty.take_shell_request(), Some(rune::Shell::Quit));
        assert_eq!(fs::read_to_string(a).unwrap(), "# Alpha");
    }
}

#[test]
fn tab_close_applies_to_right_clicked_tab_not_current() {
    let f = Fixture::new();
    let a = f.file("A.md", "# A");
    let b = f.file("B.md", "# B");
    let mut rt = runtime(&[a, b.clone()]);
    context(&mut rt, 1, "tab-close");
    assert_eq!(open_ids(&rt), vec![0, 2]);
    assert_eq!(active_path(&rt), Some(b.as_path()));
}
fn middle_click(rt: &mut Runtime<State>, target: &str) {
    let (x, y) = rt
        .find(target)
        .expect("middle-click target must be visible");
    rt.button_down(x, y, rune::PointerButton::Middle);
    rt.button_up(x, y, rune::PointerButton::Middle);
    settle(rt);
}

#[test]
fn middle_click_closes_inactive_tab_without_activating_it() {
    let f = Fixture::new();
    let a = f.file("A.md", "# A");
    let b = f.file("B.md", "# B");
    let mut rt = runtime(&[a, b.clone()]);
    middle_click(&mut rt, "empty-tab-strip");
    assert_eq!(open_ids(&rt), vec![0, 1, 2]);
    let (x, y) = rt.find("select-1").unwrap();
    let (to_x, to_y) = rt.find("select-2").unwrap();
    rt.button_down(x, y, rune::PointerButton::Middle);
    rt.button_up(to_x, to_y, rune::PointerButton::Middle);
    settle(&mut rt);
    assert_eq!(
        open_ids(&rt),
        vec![0, 1, 2],
        "release outside the pressed tab cancels"
    );
    middle_click(&mut rt, "select-1");
    assert_eq!(open_ids(&rt), vec![0, 2]);
    assert_eq!(active_path(&rt), Some(b.as_path()));
}

#[test]
fn middle_click_uses_normal_unsaved_guard_without_switching_tabs() {
    let f = Fixture::new();
    let a = f.file("A.md", "# A");
    let b = f.file("B.md", "# B");
    let mut rt = runtime(&[a.clone(), b.clone()]);
    rt.click("select-1");
    settle(&mut rt);
    edit(&mut rt, "X");
    rt.click("select-2");
    settle(&mut rt);
    middle_click(&mut rt, "select-1");
    assert!(matches!(rt.state.pending_close, Some(Close::Tab(1))));
    assert_eq!(open_ids(&rt), vec![0, 1, 2]);
    assert_eq!(active_path(&rt), Some(b.as_path()));
    rt.click("keep-editing");
    settle(&mut rt);
    assert!(rt.state.pending_close.is_none());
    assert!(rt.state.docs[1].dirty());
    assert_eq!(fs::read_to_string(a).unwrap(), "# A");
}

#[test]
fn middle_click_autosaves_named_changes_before_close() {
    let f = Fixture::new();
    let a = f.file("A.md", "# A");
    let mut rt = runtime(std::slice::from_ref(&a));
    edit(&mut rt, "X");
    let latest = rt.state.docs[1].editor().text.clone();
    rt.update(|s, _| s.autosave = true);
    middle_click(&mut rt, "select-1");
    assert_eq!(open_ids(&rt), vec![0]);
    assert!(rt.state.pending_close.is_none());
    assert_eq!(fs::read_to_string(a).unwrap(), latest);
}

#[test]
fn close_others_preserves_dirty_pinned_tab_and_ordinary_target() {
    let f = Fixture::new();
    let a = f.file("A.md", "# A");
    let b = f.file("B.md", "# B");
    let c = f.file("C.md", "# C");
    let mut rt = runtime(&[a.clone(), b.clone(), c]);
    context(&mut rt, 1, "tab-pin");
    rt.click("select-1");
    edit(&mut rt, "X");
    rt.update(|s, _| {
        s.autosave = true;
        // Only the bulk command, not the periodic checkpoint, should be on trial.
        s.docs[0].autosave_due =
            Some(std::time::Instant::now() + std::time::Duration::from_secs(60));
    });
    rt.click("select-2");
    settle(&mut rt);
    context(&mut rt, 2, "tab-close-others");
    assert_eq!(open_ids(&rt), [1, 2]);
    assert!(rt.state.docs[0].pinned && rt.state.docs[0].dirty());
    assert_eq!(fs::read_to_string(a).unwrap(), "# A");
    assert_eq!(active_path(&rt), Some(b.as_path()));
}

#[test]
fn close_right_of_pinned_target_skips_other_pins_and_single_close_still_works() {
    let f = Fixture::new();
    let a = f.file("A.md", "# A");
    let b = f.file("B.md", "# B");
    let c = f.file("C.md", "# C");
    let mut rt = runtime(&[a, b, c]);
    context(&mut rt, 1, "tab-pin");
    context(&mut rt, 2, "tab-pin");
    context(&mut rt, 1, "tab-close-right");
    assert_eq!(open_ids(&rt), [1, 2]);
    assert!(rt.state.docs.iter().all(|d| d.pinned));
    assert!(!rt.state.can_close_group(0, false));
    assert!(!rt.state.can_close_group(0, true));
    context(&mut rt, 1, "tab-close");
    assert_eq!(open_ids(&rt), [2]);
}

#[test]
fn tab_close_others_preserves_target_and_dirty_tab() {
    let f = Fixture::new();
    let a = f.file("A.md", "# A");
    let b = f.file("B.md", "# B");
    let c = f.file("C.md", "# C");
    let mut rt = runtime(&[a, b, c]);
    rt.click("select-2");
    edit(&mut rt, "X");
    context(&mut rt, 1, "tab-close-others");
    assert_eq!(open_ids(&rt), vec![1, 2]);
    assert!(rt.state.docs[1].dirty());
    assert!(rt.state.status.contains("Kept 1"));
}
#[test]
fn tab_close_right_does_not_close_left_or_dirty_tab() {
    let f = Fixture::new();
    let a = f.file("A.md", "# A");
    let b = f.file("B.md", "# B");
    let c = f.file("C.md", "# C");
    let mut rt = runtime(&[a, b, c]);
    edit(&mut rt, "X");
    context(&mut rt, 1, "tab-close-right");
    assert_eq!(open_ids(&rt), vec![0, 1, 3]);
    assert!(rt.state.docs[2].dirty());
}
#[test]
fn tab_copy_path_writes_the_right_clicked_file_to_clipboard() {
    let f = Fixture::new();
    let a = f.file("中文 A.md", "# A");
    let b = f.file("B.md", "# B");
    let mut rt = runtime(&[a.clone(), b.clone()]);
    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);
    context(&mut rt, 1, "tab-copy-path");
    assert_eq!(board.content().unwrap().text(), a.to_string_lossy());
    assert_eq!(active_path(&rt), Some(b.as_path()));
}
#[test]
fn tab_reveal_requests_the_right_clicked_file_from_host() {
    let f = Fixture::new();
    let a = f.file("中文 A.md", "# A");
    let b = f.file("B.md", "# B");
    let mut rt = runtime(&[a.clone(), b.clone()]);
    context(&mut rt, 1, "tab-reveal");
    assert_eq!(
        rt.take_path_requests(),
        vec![PathRequest {
            path: a,
            action: PathAction::Reveal
        }]
    );
    assert_eq!(active_path(&rt), Some(b.as_path()));
}

#[test]
fn tab_hover_shows_close_and_delayed_full_path_without_shifting_neighbors() {
    let f = Fixture::new();
    let a = f.file("中文 文件 with an intentionally long name.md", "# A");
    let b = f.file("B.md", "# B");
    let mut rt = runtime(&[a.clone(), b.clone()]);
    let (x, y) = rt.find("select-1").unwrap();
    let neighbor = rt.find("select-2").unwrap();
    assert!(rt.find("close-1").is_none());

    rt.pointer_move(x, y);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.hovered_tab, Some(1));
    assert!(rt.find("close-1").is_some());
    assert_eq!(rt.find("select-2").unwrap(), neighbor);
    assert!(
        rt.help_tooltip().is_none(),
        "path tooltip must wait for a hover"
    );
    rt.frame(0.60);
    let (tip, rect) = rt.help_tooltip().expect("path tooltip after delay");
    let display = a.to_string_lossy();
    let display = display.strip_prefix(r"\\?\").unwrap_or(&display);
    assert_eq!(tip, display);
    assert!(rect[1] > y);

    let (cx, cy) = rt.find("close-1").unwrap();
    rt.pointer_move(cx, cy);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.hovered_tab,
        Some(1),
        "moving to × stays inside the tab"
    );
    rt.click("close-1");
    settle(&mut rt);
    assert_eq!(open_ids(&rt), vec![0, 2]);
    assert_eq!(
        active_path(&rt),
        Some(b.as_path()),
        "× must not select the inactive tab"
    );
}

#[test]
fn tab_hover_background_covers_the_icon_and_matches_the_underline_width() {
    let f = Fixture::new();
    let a = f.file("A.md", "# A");
    let b = f.file("B.md", "# B");
    let mut rt = runtime(&[a, b]);
    let (x, y) = rt.find("select-1").unwrap();
    rt.pointer_move(x, y);
    rt.frame(1.0 / 60.0);
    let elements = rt.elements();
    let node = |key: &str| {
        elements
            .iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing {key}"))
    };
    let tab = node("tab-1");
    let face = node("tab-face-1");
    let select = node("select-1");
    let close = node("close-1");
    assert!(face.hover > 0., "the whole tab face should take the hover");
    assert!((face.rect[2] - tab.rect[2]).abs() < 1.);
    assert!(select.rect[0] >= face.rect[0]);
    assert!(close.rect[0] + close.rect[2] <= face.rect[0] + face.rect[2] + 0.5);
    assert_eq!(select.hover, 0., "title chip should no longer paint its own hover fill");
}

#[test]
fn leaving_the_tab_hides_its_tooltip_and_close_and_unsaved_still_prompts() {
    let f = Fixture::new();
    let a = f.file("A.md", "# A");
    let b = f.file("B.md", "# B");
    let mut rt = runtime(&[a, b]);
    let (x, y) = rt.find("select-1").unwrap();
    rt.pointer_move(x, y);
    settle(&mut rt);
    rt.frame(0.60);
    assert!(rt.help_tooltip().is_some());
    rt.pointer_leave();
    settle(&mut rt);
    assert!(rt.help_tooltip().is_none());
    assert!(rt.find("close-1").is_none());

    rt.click("select-1");
    edit(&mut rt, "Unsaved");
    rt.click("select-2");
    settle(&mut rt);
    rt.pointer_move(x, y);
    settle(&mut rt);
    rt.click("close-1");
    settle(&mut rt);
    assert!(matches!(rt.state.pending_close, Some(Close::Tab(1))));
    assert_eq!(open_ids(&rt), vec![0, 1, 2]);
}

#[test]
fn virtual_welcome_has_no_fake_file_path_tooltip() {
    let mut rt = runtime(&[]);
    let (x, y) = rt.find("select-0").unwrap();
    rt.pointer_move(x, y);
    settle(&mut rt);
    rt.frame(0.70);
    assert!(rt.help_tooltip().is_none());
}

#[test]
fn recent_menu_reopens_and_promotes_without_duplicate_tabs() {
    let f = Fixture::new();
    let a = f.file("中文 文件 A.md", "# Alpha");
    let b = f.file("B.md", "# Beta");
    let mut rt = runtime(&[a.clone(), b.clone()]);
    assert_eq!(rt.state.recent.paths(), &[b.clone(), a.clone()]);
    more(&mut rt, "show-recent");
    assert!(rt.state.menu.is_recent());
    assert!(rt.find("recent-item-1").is_some());
    rt.click("recent-item-1");
    settle(&mut rt);
    assert!(!rt.state.menu.is_recent());
    assert_eq!(open_ids(&rt), vec![0, 1, 2]);
    assert_eq!(active_path(&rt), Some(a.as_path()));
    assert_eq!(rt.state.recent.paths().first(), Some(&a));
    rt.click("close-1");
    settle(&mut rt);

    let ev = KeyEvent {
        key: Key::Command('e'),
        mods: rune::Mods {
            ctrl: !cfg!(target_os = "macos"),
            cmd: true,
            ..Default::default()
        },
    };
    rt.key(ev);
    settle(&mut rt);
    assert!(rt.state.menu.is_recent(), "Ctrl+E did not open Recent Files");
    key(&mut rt, Key::Enter);
    settle(&mut rt);
    assert_eq!(active_path(&rt), Some(a.as_path()));
    assert_eq!(open_ids(&rt), vec![0, 2, 3]);
}

#[test]
fn recent_prunes_missing_paths_but_clear_leaves_open_tabs() {
    let f = Fixture::new();
    let a = f.file("A.md", "# Alpha");
    let b = f.file("Missing.md", "# Beta");
    let mut rt = runtime(&[a, b.clone()]);
    rt.click("close-2");
    settle(&mut rt);
    fs::remove_file(&b).unwrap();
    more(&mut rt, "show-recent");
    rt.click("recent-item-0");
    settle(&mut rt);
    assert_eq!(rt.state.recent.paths().len(), 1);
    assert!(rt.state.status.contains("no longer exists"));
    assert_eq!(open_ids(&rt), vec![0, 1]);

    more(&mut rt, "show-recent");
    rt.click("recent-clear");
    settle(&mut rt);
    assert!(rt.state.recent.paths().is_empty());
    assert_eq!(open_ids(&rt), vec![0, 1]);
    more(&mut rt, "show-recent");
    assert!(rt.find("recent-empty").is_some());
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    assert!(!rt.state.menu.is_recent());
}

pub(super) fn open_associations_from_settings(rt: &mut Runtime<State>) {
    if !rt.state.settings.is_open() {
        more(rt, "settings");
    }
    rt.click("settings-file-associations");
    settle(rt);
}

#[test]
fn file_association_settings_can_register_open_defaults_and_remove() {
    let mut rt = runtime(&[]);
    open_associations_from_settings(&mut rt);
    // The controls are inline in the dedicated section, not in a dialog.
    assert_eq!(
        rt.state.settings.section,
        crate::ui::settings_route::Section::FileAssociations
    );
    assert!(rt.find("settings-file-associations-panel").is_some());
    assert!(rt.find("file-associations-dialog").is_none());
    assert!(rt.find("association-close").is_none());
    let shown = |rt: &Runtime<State>, label: &str| {
        rt.elements()
            .iter()
            .any(|el| el.text.as_deref() == Some(label))
    };
    for extension in [".md", ".markdown", ".mdown"] {
        assert!(shown(&rt, extension));
    }
    assert!(shown(&rt, "Not added to Open with"));
    assert!(rt.find("association-unregister").is_none());
    rt.click("association-register");
    settle(&mut rt);
    assert!(shown(
        &rt,
        "Added to Open with. Your default app was not changed."
    ));
    assert!(rt.find("association-register").is_none());
    rt.click("association-defaults");
    settle(&mut rt);
    assert!(shown(
        &rt,
        "Choose the default app for each extension in Windows Settings."
    ));
    rt.click("association-unregister");
    settle(&mut rt);
    assert!(shown(&rt, "Removed Nomder's Open with registration."));
    // Leaving the section and coming back re-reads the registration status.
    rt.click("settings-system");
    settle(&mut rt);
    assert!(rt.find("settings-file-associations-panel").is_none());
    assert!(rt.find("settings-associations").is_none());
    assert!(rt.find("settings-diagnostics").is_some());
    open_associations_from_settings(&mut rt);
    assert!(shown(&rt, "Not added to Open with"));
    // No nested dialog: Escape returns to the app directly.
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    assert!(!rt.state.settings.is_open());
}

#[test]
fn file_association_section_controls_fit_the_settings_pane() {
    use nomder_core::window_geometry::MIN_SIZE;
    let mut fills = Vec::new();
    for dark in [false, true] {
        let mut rt = app::build()
            .with_state(State::default())
            .headless_runtime(MIN_SIZE, Env::new(dark, 1.5));
        rt.update(|s, _| s.set_dark(dark));
        rt.frame(0.);
        open_associations_from_settings(&mut rt);
        let elements = rt.elements();
        let node = |key: &str| {
            elements
                .iter()
                .find(|e| e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("missing {key}"))
        };
        let content = node("settings-content");
        let panel = node("settings-file-associations-panel");
        let card = node("association-status-card");
        let defaults = node("association-system-section");
        assert!(rt.find("file-associations-dialog").is_none());
        assert!(
            panel.rect[0] >= content.rect[0]
                && panel.rect[0] + panel.rect[2] <= content.rect[0] + content.rect[2] + 1.,
            "association panel must stay inside the settings pane"
        );
        assert!((card.rect[0] - panel.rect[0]).abs() < 1.);
        assert!((defaults.rect[0] - card.rect[0]).abs() < 1.);
        assert!(defaults.rect[1] >= card.rect[1] + card.rect[3]);
        assert!(rt.find("association-register").is_some());
        assert!(rt.find("association-defaults").is_some());
        fills.push(card.fill);
    }
    assert_ne!(fills[0], fills[1], "status card should follow the app theme");
}

#[test]
fn closing_first_run_welcome_survives_restart_even_without_opening_a_file() {
    let fixture = Fixture::new();
    let session_path = fixture.0.join("session");
    let mut rt = runtime(&[]);
    rt.state.session = nomder_core::session::Session::load(session_path.clone());
    rt.state.persist_session();
    assert!(
        !session_path.exists(),
        "untouched Welcome remains first-run"
    );
    assert_eq!(open_ids(&rt), [0]);
    rt.click("close-0");
    settle(&mut rt);
    assert!(rt.find("empty-workspace").is_some());
    assert!(rt.state.docs.is_empty());
    assert!(
        session_path.is_file(),
        "closing Welcome persisted an empty session"
    );

    let mut restarted = State {
        session: nomder_core::session::Session::load(session_path),
        ..State::default()
    };
    restarted.restore_session();
    assert!(restarted.docs.is_empty());
}

#[test]
fn last_named_tab_closes_and_empty_workspace_can_open_files_again() {
    let fixture = Fixture::new();
    let source = fixture.file("note.md", "# Real document");
    let mut rt = runtime(std::slice::from_ref(&source));
    rt.state.session = nomder_core::session::Session::load(fixture.0.join("session"));
    rt.state.close(0);
    settle(&mut rt);
    assert_eq!(open_ids(&rt), [1]);
    middle_click(&mut rt, "select-1");
    settle(&mut rt);
    assert!(rt.find("empty-workspace").is_some());
    assert!(rt.state.docs.is_empty());

    rt.update(|s, tx| {
        // Inputs guarded by the workspace may still arrive from keyboard shortcuts.
        s.cycle_tab(true, tx);
        s.request_close(0);
        s.save(tx, true);
        s.set_mode(Mode::Split, tx);
        s.go_to_page(Some(1), tx);
        crate::ui::panels::reveal_find(s, tx);
    });
    assert!(!rt.state.find_open);
    assert!(rt.file_dialog().is_none());

    rt.drop_files(vec![source.clone()], Some((400., 220.)));
    settle(&mut rt);
    assert_eq!(open_ids(&rt), [2]);
    assert_eq!(active_path(&rt), Some(source.as_path()));
}

#[test]
fn image_settings_toggles_offline_and_disk_independently() {
    let dir = Fixture::new();
    let mut rt = runtime(&[]);
    rt.update(|s, _| s.remote_images.borrow_mut().test_storage(&dir.0));
    more(&mut rt, "settings");
    rt.click("settings-images");
    settle(&mut rt);
    for (key, offline, disk) in [
        ("settings-offline", true, true),
        ("settings-cache", true, false),
        ("settings-clear", true, false),
    ] {
        rt.click(key);
        settle(&mut rt);
        if key == "settings-clear" {
            assert!(rt.find("settings-confirm-clear").is_some());
            rt.click("settings-confirm-clear");
            settle(&mut rt);
        }
        assert_eq!(rt.state.remote_images.borrow().enabled(true), offline);
        assert_eq!(rt.state.remote_images.borrow().enabled(false), disk);
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while fs::read_to_string(dir.0.join("image-prefs")).unwrap_or_default() != "disk=0\noffline=1\n"
    {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    rt.update(|s, _| s.remote_images.borrow_mut().test_storage(&dir.0));
    assert!(rt.state.remote_images.borrow().enabled(true));
    assert!(!rt.state.remote_images.borrow().enabled(false));
}

#[test]
fn menu_exit_has_one_short_label() {
    let mut rt = runtime(&[]);
    rt.click("more");
    settle(&mut rt);
    let exits: Vec<_> = rt.elements().into_iter()
        .filter(|e| e.key.as_deref() == Some("exit"))
        .map(|e| e.label)
        .collect();
    assert_eq!(exits, [Some("Exit".to_owned())]);
}

#[test]
fn menu_escape_preserves_find_below_more() {
    let f = Fixture::new();
    let mut rt = runtime(&[f.file("find.md", "Needle")]);
    more(&mut rt, "show-find");
    key(&mut rt, Key::Text("Needle".into()));
    assert_eq!(rt.state.query.text, "Needle");
    rt.click("more");
    settle(&mut rt);
    assert!(rt.find("exit").is_some());
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    assert!(rt.find("exit").is_none());
    assert!(rt.state.find_open);
    assert_eq!(rt.state.query.text, "Needle");
}

#[test]
fn menu_recent_shortcut_toggles_closed() {
    let f = Fixture::new();
    let mut rt = runtime(&[f.file("a.md", "A")]);
    let toggle = || KeyEvent {
        key: Key::Command('e'),
        mods: rune::Mods { ctrl: !cfg!(target_os = "macos"), cmd: true, ..Default::default() },
    };
    rt.key(toggle());
    settle(&mut rt);
    assert!(rt.find("recent-item-0").is_some());
    rt.key(toggle());
    settle(&mut rt);
    assert!(rt.find("recent-item-0").is_none());
}

#[test]
fn menu_old_selection_and_dismissal_cannot_consume_another_opening() {
    let mut left = State::default().menu;
    let mut right = State::default().menu;
    assert!(left.toggle_more(left));
    let old = left;
    assert!(right.toggle_more(right));
    assert!(!right.select(old));
    right.dismiss(old);
    assert!(right.is_more());

    assert!(left.select(old));
    assert!(!left.select(old));
    left.show_recent();
    let recent = left;
    left.dismiss(old);
    assert!(!left.toggle_more(old));
    assert_eq!(left, recent);
    assert!(left.toggle_more(recent));
    let current = left;
    assert_ne!(old, current);
    left.dismiss(old);
    assert!(!left.select(old));
    assert_eq!(left, current);
    assert!(left.select(current));
    assert!(!left.is_open());
}

#[test]
fn menu_follows_tab_mode_and_modal_ownership() {
    let f = Fixture::new();
    let mut rt = runtime(&[f.file("a.md", "A"), f.file("b.md", "B")]);
    more(&mut rt, "show-recent");
    let recent = rt.state.menu;
    rt.update(|s, _| assert!(s.activate_tab(2)));
    assert_eq!(rt.state.menu, recent);
    rt.update(|s, _| assert!(s.activate_tab(1)));
    settle(&mut rt);
    assert!(!rt.state.menu.is_open());
    assert!(!rt.state.menu.select(recent));
    rt.click("more");
    settle(&mut rt);
    assert!(rt.state.menu.is_more());
    rt.update(|s, tx| s.set_mode(Mode::Editor, tx));
    settle(&mut rt);
    assert!(!rt.state.menu.is_open());
    more(&mut rt, "show-recent");
    rt.update(|s, tx| s.open_diagram_viewer("graph TD; A-->B".into(), "more".into(), tx));
    settle(&mut rt);
    assert!(!rt.state.menu.is_open());
    assert!(rt.state.has_active_modal());
    assert_eq!(rt.state.active_doc().unwrap().editor().text, "A");
}

#[test]
fn menu_outside_press_dismisses_without_running_the_underlying_command() {
    let f = Fixture::new();
    let mut rt = runtime(&[f.file("a.md", "A")]);
    let initial = rt.state.active_doc().unwrap().mode;
    rt.click("more");
    settle(&mut rt);
    assert!(rt.state.menu.is_more());
    rt.click("mode-editor");
    settle(&mut rt);
    assert!(!rt.state.menu.is_open());
    assert_eq!(rt.state.active_doc().unwrap().mode, initial);
    rt.click("mode-editor");
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Editor);
}
