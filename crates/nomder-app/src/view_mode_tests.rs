//! Available View Modes (#82): settings toggles, last-mode guard, fallback,
//! hidden-mode blocking and state preservation.
use crate::{
    menu_tests::{more, runtime, settle},
    workspace::{Mode, State},
};
use nomder_core::view_modes::ViewMode;
use rune::Runtime;
use std::{fs, path::PathBuf};

fn doc(name: &str, text: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nomder-view-modes-app-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    fs::write(&path, text).unwrap();
    path
}

fn open_settings(rt: &mut Runtime<State>) {
    more(rt, "settings");
    rt.click("settings-appearance");
    settle(rt);
}

fn view_mode(name: &str) -> ViewMode {
    match name {
        "preview" => ViewMode::Preview,
        "live" => ViewMode::Live,
        "source" => ViewMode::Source,
        _ => ViewMode::Split,
    }
}

/// The same state change the settings "Hidden" button performs. The controls sit
/// below the fold in the small headless window, so tests call it directly; the
/// real clicks are covered by the xvfb acceptance run.
fn hide(rt: &mut Runtime<State>, mode: &str) {
    let mode = view_mode(mode);
    rt.update(|s, _| {
        if !s.set_view_mode_available(mode, false) {
            s.status = crate::ui::settings::LAST_VIEW_MODE.into();
        }
    });
    settle(rt);
}

fn mode(rt: &Runtime<State>) -> Mode {
    rt.state.active_doc().unwrap().mode
}

fn switcher(rt: &Runtime<State>) -> Vec<&'static str> {
    ["mode-editor", "mode-live", "mode-split", "mode-preview"]
        .into_iter()
        .filter(|k| rt.find(k).is_some())
        .collect()
}

#[test]
fn settings_lists_four_modes_shown_by_default() {
    let mut rt = runtime(&[doc("default.md", "# Title\n\nBody\n")]);
    open_settings(&mut rt);
    for mode in ["preview", "live", "source", "split"] {
        assert!(
            rt.find(&format!("settings-view-mode-{mode}-show"))
                .is_some(),
            "{mode}"
        );
        assert!(
            rt.find(&format!("settings-view-mode-{mode}-hide"))
                .is_some(),
            "{mode}"
        );
    }
    assert_eq!(rt.state.available_modes().count(), 4);
    rt.click("settings-back");
    settle(&mut rt);
    assert_eq!(switcher(&rt).len(), 4);
}

#[test]
fn hiding_modes_removes_switcher_entries_and_falls_back_without_losing_state() {
    let path = doc("hide.md", "# Title\n\nBody text\n");
    let mut rt = runtime(&[path]);
    rt.click("mode-split");
    settle(&mut rt);
    rt.state.active_doc_mut().unwrap().editor_mut().insert("X");
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    assert_eq!(d.mode, Mode::Split);
    let (source, caret, dirty) = (d.editor().text.clone(), d.editor().focus, d.dirty());
    assert!(dirty && source.starts_with('X'));

    open_settings(&mut rt);
    hide(&mut rt, "split");
    assert!(!rt.state.mode_available(Mode::Split));
    // Split falls back to the nearest editing context: Live Edit.
    assert_eq!(mode(&rt), Mode::Live);
    let d = rt.state.active_doc().unwrap();
    assert_eq!(d.editor().text, source);
    assert_eq!(d.editor().focus, caret);
    assert!(d.dirty());
    rt.click("settings-back");
    settle(&mut rt);
    assert_eq!(
        switcher(&rt),
        vec!["mode-editor", "mode-live", "mode-preview"]
    );

    // Undo still works after the fallback.
    rt.state.active_doc_mut().unwrap().editor_mut().undo();
    assert!(
        !rt.state
            .active_doc()
            .unwrap()
            .editor()
            .text
            .starts_with('X')
    );
}

#[test]
fn ordinary_requests_for_hidden_modes_use_the_fallback() {
    let mut rt = runtime(&[doc("request.md", "# Title\n\nBody\n")]);
    open_settings(&mut rt);
    hide(&mut rt, "split");
    hide(&mut rt, "source");
    rt.click("settings-back");
    settle(&mut rt);
    assert_eq!(switcher(&rt), vec!["mode-live", "mode-preview"]);
    rt.update(|s, tx| s.request_mode(Mode::Split, tx));
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Live);
    // Find from Live would normally open Split; it stays in an enabled mode.
    rt.key(rune::KeyEvent {
        key: rune::Key::Command('f'),
        mods: rune::Mods {
            ctrl: !cfg!(target_os = "macos"),
            cmd: true,
            ..Default::default()
        },
    });
    settle(&mut rt);
    assert!(rt.state.mode_available(rt.state.active_doc().unwrap().mode));
    // A new tab would normally open Source.
    rt.update(|s, tx| s.new_tab(tx));
    settle(&mut rt);
    assert!(rt.state.mode_available(rt.state.active_doc().unwrap().mode));
    assert_ne!(rt.state.active_doc().unwrap().mode, Mode::Editor);
}

#[test]
fn last_enabled_mode_cannot_be_hidden_and_settings_explains_why() {
    let mut rt = runtime(&[doc("last.md", "# Title\n")]);
    open_settings(&mut rt);
    for mode in ["source", "live", "split"] {
        hide(&mut rt, mode);
    }
    assert!(rt.state.available_modes().is_last(ViewMode::Preview));
    hide(&mut rt, "preview");
    assert!(rt.state.mode_available(Mode::Preview));
    assert_eq!(rt.state.status, crate::ui::settings::LAST_VIEW_MODE);
    rt.update(|s, _| {
        s.set_view_mode_available(ViewMode::Live, true);
    });
    settle(&mut rt);
    hide(&mut rt, "preview");
    assert!(!rt.state.mode_available(Mode::Preview));
    assert!(rt.state.mode_available(Mode::Live));
}

#[test]
fn hidden_source_keeps_the_explicit_live_open_in_source_escape() {
    let mut rt = runtime(&[doc("escape.md", "# Title\n\nBody\n")]);
    rt.click("mode-live");
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Live);
    open_settings(&mut rt);
    hide(&mut rt, "source");
    rt.click("settings-back");
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Live);
    assert!(rt.find("mode-editor").is_none());
    rt.update(|s, tx| s.open_in_source(tx));
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Editor);
    assert!(!rt.state.mode_available(Mode::Editor));
    // Polling does not undo the intentional escape.
    rt.state.enforce_view_modes_if_needed();
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Editor);
    // Leaving Source ends the temporary escape; ordinary requests cannot reopen it.
    rt.click("mode-live");
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Live);
    rt.update(|s, tx| s.request_mode(Mode::Editor, tx));
    settle(&mut rt);
    assert_ne!(rt.state.active_doc().unwrap().mode, Mode::Editor);
}

#[test]
fn fallback_is_deferred_while_source_input_is_being_composed() {
    let mut rt = runtime(&[doc("ime.md", "# Title\n\nBody\n")]);
    rt.click("mode-editor");
    settle(&mut rt);
    rt.click("input");
    settle(&mut rt);
    rt.state
        .active_doc_mut()
        .unwrap()
        .editor_mut()
        .ime(&rune::Ime::Preedit("かな".into(), None, Vec::new()));
    open_settings(&mut rt);
    hide(&mut rt, "source");
    // Still composing: the view does not switch underneath the composition.
    if rt.state.active_doc().unwrap().editor().is_composing() {
        assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Editor);
        rt.state
            .active_doc_mut()
            .unwrap()
            .editor_mut()
            .ime(&rune::Ime::Commit("".into()));
        rt.state.enforce_view_modes_if_needed();
    }
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Live);
}

// ---- Reopened #82: dormant restored tabs and focus after fallback ----

fn command_z() -> rune::KeyEvent {
    rune::KeyEvent {
        key: rune::Key::Command('z'),
        mods: rune::Mods {
            ctrl: !cfg!(target_os = "macos"),
            cmd: true,
            ..Default::default()
        },
    }
}

fn focused(rt: &Runtime<State>) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|node| node.focused)
        .and_then(|node| node.key)
}

/// Session with `count` tabs; the last one is active. Returns the session file.
fn saved_session(f: &crate::menu_tests::Fixture, count: usize, mode: Mode) -> PathBuf {
    use nomder_core::session::Session;
    let files = (0..count)
        .map(|i| f.file(&format!("doc-{count}-{i}-{mode:?}.md"), &format!("# Tiny document {i}\n\nContent {i}.\n")))
        .collect::<Vec<_>>();
    let session_path = f.0.join(format!("session-{count}-{mode:?}"));
    let mut first = State {
        session: Session::load(session_path.clone()),
        ..Default::default()
    };
    first.close(0);
    first.open(&files);
    for d in &mut first.docs {
        d.mode = mode;
    }
    first.persist_session();
    session_path
}

fn restored_runtime(session_path: PathBuf) -> Runtime<State> {
    use nomder_core::session::Session;
    let mut state = State {
        session: Session::load(session_path),
        ..Default::default()
    };
    state.restore_session();
    let mut rt = crate::app::build()
        .with_state(state)
        .headless_runtime((957., 522.), rune::Env::new(false, 1.0));
    rt.frame(0.0);
    settle(&mut rt);
    rt
}

#[test]
fn hiding_modes_with_dormant_restored_tabs_never_panics_or_hydrates_them() {
    let f = crate::menu_tests::Fixture::new();
    // Every restorable mode, every mode that can be hidden, several tab counts.
    for stored in [Mode::Preview, Mode::Split, Mode::Editor] {
        for hidden in ["preview", "split", "live", "source"] {
            for count in [2usize, 3, 5] {
                let session = saved_session(&f, count, stored);
                let mut rt = restored_runtime(session);
                assert_eq!(rt.state.docs.len(), count, "{stored:?} {hidden} {count}");
                let dormant_before = rt.state.docs.iter().filter(|d| !d.resident()).count();
                assert_eq!(dormant_before, count - 1, "inactive restored tabs stay dormant");
                crate::workspace::DISK_HYDRATIONS.with(|c| c.set(0));
                open_settings(&mut rt);
                hide(&mut rt, hidden);
                settle(&mut rt);
                let hydrations = crate::workspace::DISK_HYDRATIONS.with(|c| c.get());
                assert_eq!(hydrations, 0, "hiding {hidden} must not materialize sleeping tabs");
                assert_eq!(
                    rt.state.docs.iter().filter(|d| !d.resident()).count(),
                    dormant_before,
                    "{stored:?} {hidden} {count}"
                );
                for d in &rt.state.docs {
                    assert!(
                        rt.state.mode_available(d.mode) || d.large.is_some(),
                        "tab kept hidden mode {:?} after hiding {hidden} (stored {stored:?})",
                        d.mode
                    );
                }
                // Activating a sleeping tab later loads it in an available mode.
                let sleeping = rt.state.docs.iter().find(|d| !d.resident()).map(|d| d.id).unwrap();
                rt.state.activate_tab(sleeping);
                settle(&mut rt);
                let d = rt.state.active_doc().expect("activated tab hydrated");
                assert!(rt.state.mode_available(d.mode), "activated tab mode {:?}", d.mode);
                assert!(!d.editor().text.is_empty());
            }
        }
    }
}

#[test]
fn dormant_tab_falls_back_to_live_when_live_is_the_nearest_enabled_mode() {
    let f = crate::menu_tests::Fixture::new();
    let session = saved_session(&f, 2, Mode::Split);
    let mut rt = restored_runtime(session);
    open_settings(&mut rt);
    hide(&mut rt, "split");
    hide(&mut rt, "source");
    settle(&mut rt);
    // Split -> Live is the deterministic fallback; a sleeping tab must not be
    // treated as "Live unsupported" merely because its body is not loaded.
    for d in &rt.state.docs {
        assert_eq!(d.mode, Mode::Live, "resident={}", d.resident());
    }
    let sleeping = rt.state.docs.iter().find(|d| !d.resident()).map(|d| d.id).unwrap();
    rt.state.activate_tab(sleeping);
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Live);
}

#[test]
fn closing_settings_after_active_fallback_returns_focus_and_keyboard_undo() {
    let path = doc("focus.md", "# Title\n\nBody text\n");
    let mut rt = runtime(&[path]);
    rt.click("mode-split");
    settle(&mut rt);
    rt.state.active_doc_mut().unwrap().editor_mut().insert("X");
    settle(&mut rt);
    let source = rt.state.active_doc().unwrap().editor().text.clone();
    assert!(source.starts_with('X'));

    open_settings(&mut rt);
    hide(&mut rt, "split");
    assert_eq!(mode(&rt), Mode::Live);
    rt.click("settings-back");
    settle(&mut rt);
    assert_eq!(focused(&rt).as_deref(), Some("input"), "editing surface regains focus");
    rt.key(command_z());
    settle(&mut rt);
    assert_ne!(
        rt.state.active_doc().unwrap().editor().text,
        source,
        "Ctrl+Z right after closing Settings undoes the edit"
    );
}

#[test]
fn closing_settings_without_active_fallback_keeps_previous_focus_return() {
    let path = doc("focus-preview.md", "# Title\n\nBody text\n");
    let mut rt = runtime(&[path]);
    rt.click("mode-preview");
    settle(&mut rt);
    open_settings(&mut rt);
    hide(&mut rt, "split");
    assert_eq!(mode(&rt), Mode::Preview);
    rt.click("settings-back");
    settle(&mut rt);
    assert_ne!(focused(&rt).as_deref(), Some("input"));
    assert!(!rt.state.view_mode_refocus());
}
