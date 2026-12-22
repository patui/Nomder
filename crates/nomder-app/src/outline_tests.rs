use crate::{
    menu_tests::{Fixture, runtime, settle},
    workspace::Mode,
};
use rune::{FileDialogKind, Key, KeyEvent, Mods};
use std::fs;

fn focused(rt: &rune::Runtime<crate::workspace::State>) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|node| node.focused)
        .and_then(|node| node.key)
}
fn cmd_o(shift: bool) -> KeyEvent {
    KeyEvent {
        key: Key::Command('o'),
        mods: Mods {
            cmd: true,
            ctrl: !cfg!(target_os = "macos"),
            logo: cfg!(target_os = "macos"),
            shift,
            ..Mods::default()
        },
    }
}

#[test]
fn ordinary_open_still_requests_one_picker_but_shift_opens_and_focuses_outline() {
    let f = Fixture::new();
    let path = f.file(
        "headings.md",
        "# First anchor\n\nContent before the end.\n\n# Tail anchor",
    );
    let bytes = fs::read(&path).unwrap();
    let mut rt = runtime(std::slice::from_ref(&path));
    rt.click("mode-editor");
    settle(&mut rt);
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(4));
    let id = rt.state.active_id().unwrap();

    rt.key(cmd_o(false));
    settle(&mut rt);
    assert_eq!(rt.file_dialog().unwrap().0, FileDialogKind::Open);
    rt.key(cmd_o(true));
    settle(&mut rt);
    assert!(
        !rt.state.outline,
        "the pending file picker owns keyboard input"
    );
    assert_eq!(rt.file_dialog().unwrap().0, FileDialogKind::Open);
    rt.resolve_file_dialog(None).unwrap();
    settle(&mut rt);
    assert!(rt.file_dialog().is_none());

    rt.key(cmd_o(true));
    settle(&mut rt);
    assert!(
        rt.file_dialog().is_none(),
        "Shift shortcut opened the file picker"
    );
    assert!(rt.state.outline);
    assert_eq!(rt.state.active_id(), Some(id));
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Split);
    assert_eq!(rt.state.active_doc().unwrap().editor().focus, 4);
    let first = format!("toc-{id}-0");
    assert!(focused(&rt).is_some_and(|key| key.ends_with(&first)));
    rt.key(cmd_o(true));
    settle(&mut rt);
    assert!(rt.state.outline, "focusing twice must not hide the outline");
    assert!(focused(&rt).is_some_and(|key| key.ends_with(&first)));
    rt.key(Key::Escape.into());
    settle(&mut rt);
    assert!(
        rt.state.outline,
        "Esc returns focus without closing the sidebar"
    );
    assert!(focused(&rt).is_some_and(|key| key.ends_with("input")));
    assert_eq!(rt.state.active_doc().unwrap().editor().focus, 4);
    assert_eq!(fs::read(path).unwrap(), bytes);
}

#[test]
fn outline_toolbar_is_direct_and_toggles_without_opening_more() {
    let f = Fixture::new();
    let path = f.file("headings.md", "# First anchor\n\n# Tail anchor");
    let mut rt = runtime(&[path]);
    assert!(
        rt.find("outline-direct").is_some(),
        "missing direct outline control"
    );
    rt.click("outline-direct");
    settle(&mut rt);
    assert!(rt.state.outline && !rt.state.menu);
    rt.click("outline-direct");
    settle(&mut rt);
    assert!(!rt.state.outline && !rt.state.menu);
}

#[test]
fn outline_shortcut_on_an_empty_workspace_does_not_fall_through_to_open() {
    let mut rt = runtime(&[]);
    rt.update(|s, _| s.close(0));
    settle(&mut rt);
    rt.key(cmd_o(true));
    settle(&mut rt);
    assert!(
        rt.file_dialog().is_none(),
        "outline shortcut must not open a native dialog"
    );
    assert!(!rt.state.outline);
}

#[test]
fn outline_altgr_and_open_modal_do_not_dispatch_another_command() {
    let f = Fixture::new();
    let path = f.file("headings.md", "# Heading");
    let mut rt = runtime(&[path]);
    let mut alt = cmd_o(true);
    alt.mods.alt = true;
    rt.key(alt);
    settle(&mut rt);
    assert!(rt.file_dialog().is_none() && !rt.state.outline);
    let mut logo_or_ctrl = cmd_o(true);
    logo_or_ctrl.mods.ctrl = true;
    logo_or_ctrl.mods.logo = true;
    rt.key(logo_or_ctrl);
    settle(&mut rt);
    assert!(rt.file_dialog().is_none() && !rt.state.outline);

    rt.update(|s, tx| crate::ui::settings::open(s, tx));
    settle(&mut rt);
    rt.key(cmd_o(true));
    settle(&mut rt);
    assert!(rt.state.settings.is_open() && !rt.state.outline);
    assert!(rt.file_dialog().is_none());
    rt.key(Key::Escape.into());
    settle(&mut rt);
    assert!(!rt.state.settings.is_open());

    rt.update(|s, _| s.pending_close = Some(crate::workspace::Close::Window));
    rt.key(cmd_o(true));
    settle(&mut rt);
    assert!(!rt.state.outline && rt.state.pending_close.is_some());
    assert!(rt.file_dialog().is_none());
    rt.key(Key::Escape.into());
    settle(&mut rt);
    rt.update(|s, tx| s.save(tx, true));
    settle(&mut rt);
    assert_eq!(rt.file_dialog().unwrap().0, FileDialogKind::Save);
    rt.key(cmd_o(true));
    settle(&mut rt);
    assert!(!rt.state.outline);
    assert_eq!(rt.file_dialog().unwrap().0, FileDialogKind::Save);
    rt.resolve_file_dialog(None).unwrap();
}

#[test]
fn outline_empty_message_outside_settings_is_keyboard_focusable() {
    let f = Fixture::new();
    let path = f.file("plain.md", "Just an ordinary paragraph.");
    let mut rt = runtime(&[path]);
    let id = rt.state.active_id().unwrap();
    rt.key(cmd_o(true));
    settle(&mut rt);
    assert!(rt.state.outline && rt.file_dialog().is_none());
    assert!(focused(&rt).is_some_and(|name| name.ends_with(&format!("outline-empty-{id}"))));
    rt.key(Key::Escape.into());
    settle(&mut rt);
    assert!(focused(&rt).is_some_and(|name| name.ends_with(&format!("scroll-{id}"))));
}

#[test]
fn arrow_navigation_and_enter_reveal_a_formatted_tail_in_a_virtual_outline() {
    let f = Fixture::new();
    let mut markdown = String::new();
    for i in 0..305 {
        markdown.push_str(&format!("# Chapter {i:03}\n\n"));
        markdown.push_str(&"Section text that keeps chunks far apart. ".repeat(6));
        markdown.push_str("\n\n");
    }
    let path = f.file("many-headings.md", &markdown);
    let mut rt = runtime(std::slice::from_ref(&path));
    let id = rt.state.active_id().unwrap();
    assert!(rt.state.active_doc().unwrap().preview_key().is_some());
    let end = format!("toc-{id}-304");
    assert!(
        rt.find(&end).is_none(),
        "tail row should initially be virtual"
    );
    rt.key(cmd_o(true));
    settle(&mut rt);
    assert!(focused(&rt).is_some_and(|key| key.ends_with(&format!("toc-{id}-0"))));
    rt.key(Key::Down.into());
    settle(&mut rt);
    assert!(focused(&rt).is_some_and(|key| key.ends_with(&format!("toc-{id}-1"))));
    rt.key(Key::End.into());
    settle(&mut rt);
    rt.frame(1.25);
    assert!(
        focused(&rt).is_some_and(|key| key.ends_with(&end)),
        "{:?}",
        focused(&rt)
    );
    rt.key(Key::Enter.into());
    settle(&mut rt);
    rt.frame(1.25);
    let nodes = rt.elements();
    let rect = |key: String| {
        nodes
            .iter()
            .find(|e| e.key.as_deref() == Some(key.as_str()))
            .expect(&key)
            .rect
    };
    let [_, top, _, height] = rect(format!("scroll-{id}"));
    let [_, y, _, _] = rect(format!("heading-{id}-304"));
    assert!(
        (top - 1. ..top + height).contains(&y),
        "tail heading Y={y}, viewport={top}..{}",
        top + height
    );
    assert_eq!(fs::read_to_string(path).unwrap(), markdown);
}

#[test]
fn narrow_light_and_dark_split_keep_outline_and_both_panes_reachable() {
    let f = Fixture::new();
    let path = f.file("narrow.md", "# First heading at minimum width");
    for dark in [false, true] {
        use crate::workspace::State;
        use nomder_core::window_geometry::MIN_SIZE;
        let mut rt = crate::app::build()
            .with_state(State::default())
            .headless_runtime(MIN_SIZE, rune::Env::new(false, 1.0));
        rt.update(|s, _| {
            s.open(std::slice::from_ref(&path));
            s.dark = dark;
        });
        rt.frame(0.);
        rt.click("mode-editor");
        settle(&mut rt);
        rt.click("outline-direct");
        settle(&mut rt);
        let id = rt.state.active_id().unwrap();
        assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Split);
        let nodes = rt.elements();
        let find = |key: &str| {
            nodes
                .iter()
                .find(|el| el.key.as_deref() == Some(key))
                .unwrap()
                .rect
        };
        for key in [
            "outline-direct",
            "more",
            "input",
            &format!("scroll-{id}"),
            &format!("toc-{id}-0"),
        ] {
            let [x, _, width, _] = find(key);
            assert!(
                x >= 0. && width > 0. && x + width <= MIN_SIZE.0 + 1.,
                "{key} at x={x}, width={width}"
            );
        }
    }
}

#[test]
fn literal_read_only_pages_disable_outline_without_opening_a_picker() {
    use std::io::Write;
    let f = Fixture::new();
    let path = f.file("literal.md", "");
    let mut out = fs::File::create(&path).unwrap();
    for _ in 0..257 {
        out.write_all(&[b'x'; 65_536]).unwrap();
    }
    drop(out);
    let mut rt = runtime(&[path]);
    assert!(rt.state.active_doc().unwrap().literal_page());
    rt.key(cmd_o(true));
    settle(&mut rt);
    assert!(rt.file_dialog().is_none() && !rt.state.outline);
    rt.click("outline-direct");
    settle(&mut rt);
    assert!(!rt.state.outline);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Preview);
}
