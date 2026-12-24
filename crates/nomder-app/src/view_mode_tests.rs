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
