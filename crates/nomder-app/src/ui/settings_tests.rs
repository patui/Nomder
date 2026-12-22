use crate::{
    menu_tests::{key, more, runtime, settle},
    workspace::Mode,
};
use nomder_core::preview_style::{Store, Style};
use rune::{Key, KeyEvent, Mods};

fn command(c: char) -> KeyEvent {
    KeyEvent {
        key: Key::Command(c),
        mods: Mods {
            ctrl: !cfg!(target_os = "macos"),
            cmd: true,
            ..Default::default()
        },
    }
}

#[test]
fn from_more_settings_is_not_a_document_and_cannot_edit_or_close_the_source() {
    let mut rt = runtime(&[]);
    rt.click("mode-editor");
    settle(&mut rt);
    key(&mut rt, Key::Text("sentinel".into()));
    let docs = rt.state.docs.len();
    let doc = rt.state.active_doc().unwrap();
    let (id, source, caret) = (doc.id, doc.editor().text.clone(), doc.editor().focus);
    let active = rt.state.active_index().unwrap();
    more(&mut rt, "settings");
    assert!(rt.find("settings-view").is_some());
    assert!(rt.find(&format!("source-{id}")).is_none());
    key(&mut rt, Key::Text("MUST NOT BE INSERTED".into()));
    rt.key(command('n'));
    rt.key(command(','));
    settle(&mut rt);
    assert_eq!(rt.state.docs.len(), docs);
    assert_eq!(rt.state.active_index().unwrap(), active);
    rt.key(command('w'));
    settle(&mut rt);
    assert!(!rt.state.settings.is_open());
    assert_eq!(rt.state.active_doc().unwrap().id, id);
    assert_eq!(rt.state.active_doc().unwrap().editor().text, source);
    assert_eq!(rt.state.active_doc().unwrap().editor().focus, caret);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Editor);
    assert!(rt.find(&format!("source-{id}")).is_some());
    assert!(rt.state.pending_close.is_none());
    assert!(rt.state.active_doc().unwrap().editor().focused);

    // The visible return button reuses the same route as the existing shortcut.
    more(&mut rt, "settings");
    rt.click("settings-editing");
    settle(&mut rt);
    rt.click("settings-back");
    settle(&mut rt);
    assert!(!rt.state.settings.is_open());
    assert_eq!(rt.state.docs.len(), docs);
    assert_eq!(rt.state.active_index().unwrap(), active);
    let doc = rt.state.active_doc().unwrap();
    assert_eq!(doc.editor().text, source);
    assert_eq!(doc.editor().focus, caret);
    assert_eq!(doc.mode, Mode::Editor);
    assert!(doc.editor().focused);
    let mut expected = source;
    expected.insert(caret, '!');
    key(&mut rt, Key::Text("!".into()));
    assert_eq!(rt.state.active_doc().unwrap().editor().text, expected);
}
#[test]
fn shortcut_settings_uses_existing_preferences_and_nested_back_stays_on_settings() {
    let fixture = crate::menu_tests::Fixture::new();
    let saved = fixture.0.join("preview-style");
    let mut rt = runtime(&[]);
    rt.state.preview_style = Store::load(saved.clone());
    rt.key(command(','));
    settle(&mut rt);
    assert!(rt.state.settings.is_open());
    rt.click("settings-dark");
    settle(&mut rt);
    assert!(rt.state.dark);
    rt.click("settings-github");
    settle(&mut rt);
    assert_eq!(Store::load(saved).selected(), Style::GitHub);
    rt.click("settings-images");
    settle(&mut rt);
    rt.click("settings-clear");
    settle(&mut rt);
    assert!(rt.find("settings-keep").is_some());
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    assert!(rt.state.settings.is_open());
    assert!(!rt.state.settings.confirm_clear);
    rt.click("settings-system");
    settle(&mut rt);
    assert!(rt.find("settings-diagnostics").is_some());
    rt.click("settings-associations");
    settle(&mut rt);
    assert!(rt.state.association_panel.is_some());
    rt.key(command('w'));
    settle(&mut rt);
    assert!(rt.state.association_panel.is_none());
    assert!(rt.state.settings.is_open());
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    assert!(!rt.state.settings.is_open());
    rt.key(command(','));
    settle(&mut rt);
    assert!(rt.find("settings-light").is_some());
    rt.click("settings-light");
    settle(&mut rt);
    assert_eq!(rt.state.preview_style.selected(), Style::GitHub);
    assert!(!rt.state.dark);
}

#[test]
fn preview_and_split_offsets_survive_settings_round_trip() {
    let fixture = crate::menu_tests::Fixture::new();
    let long = (0..180)
        .map(|i| format!("## Heading {i}\n\nParagraph {i} with a few words.\n\n"))
        .collect::<String>();
    let file = fixture.file("long.md", &long);
    let mut rt = runtime(&[file]);
    for split in [false, true] {
        if split {
            rt.click("mode-split");
            settle(&mut rt);
        }
        let (x, y) = rt.find("scroll-1").expect("mounted preview");
        rt.wheel(x, y, -450.);
        settle(&mut rt);
        settle(&mut rt);
        let preview = rt.scroll_offset_f64("scroll-1").unwrap().1;
        assert!(preview > 60.);
        let editor = if split {
            rt.scroll_offset_f64("editor-scroll-1").unwrap().1
        } else {
            0.
        };
        rt.key(command(','));
        settle(&mut rt);
        assert!(rt.find("settings-view").is_some());
        rt.click("settings-back");
        settle(&mut rt);
        settle(&mut rt);
        assert!((rt.scroll_offset_f64("scroll-1").unwrap().1 - preview).abs() < 2.);
        if split {
            assert!((rt.scroll_offset_f64("editor-scroll-1").unwrap().1 - editor).abs() < 2.);
        }
    }
}

#[test]
fn responsive_settings_keep_top_left_back_and_all_font_controls_reachable() {
    for (width, height, dark) in [(980., 650., false), (940., 580., true), (440., 420., true)] {
        let mut rt = crate::app::build()
            .with_state(crate::workspace::State::default())
            .headless_runtime((width, height), rune::Env::new(dark, 1.));
        rt.update(|s, _| {
            s.dark = dark;
        });
        rt.key(command(','));
        settle(&mut rt);
        let rect = |rt: &rune::Runtime<crate::workspace::State>, key: &str| {
            rt.elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("{key} is missing at {width}"))
                .rect
        };
        let [nx, ny, nw, nh] = rect(&rt, "settings-navigation");
        let [cx, cy, cw, ch] = rect(&rt, "settings-content");
        let back = rect(&rt, "settings-back");
        let [bx, by, bw, bh] = back;
        let [first_x, first_y, first_w, _] = rect(&rt, "settings-appearance");
        assert!(rt.find_by_role("button", "Back to app").is_ok());
        assert!(rt.find("settings-footer").is_none());
        assert!(bx >= nx && bx <= nx + 12. && bx + bw <= nx + nw);
        assert!(by >= ny && by + bh <= first_y);
        assert!(by + bh <= height);
        assert_eq!(
            rt.elements()
                .into_iter()
                .filter(|e| !e.exiting && e.key.as_deref() == Some("settings-back"))
                .count(),
            1,
        );
        if width < 640. {
            assert!(cy >= ny + nh);
            assert!((bx - nx - 9.).abs() < 1. && (bw - (nw - 18.)).abs() < 1.);
        } else {
            assert!(cx >= nx + nw);
            assert!(
                (bx - first_x).abs() < 1. && (bw - first_w).abs() < 1.,
                "Back must have the same horizontal bounds as a sidebar row"
            );
        }
        let [x, _, w, _] = rect(&rt, "settings-editor-family-value-trigger");
        assert!(w > 60. && x >= cx && x + w <= cx + cw + 1.);
        let [px, _, pw, _] = rect(&rt, "settings-preview-family-value-trigger");
        assert!((px - x).abs() < 1. && (pw - w).abs() < 1.);
        if width < 640. {
            let (hx, hy) = rt.find("settings-content").unwrap();
            rt.wheel(hx, hy, -400.);
            settle(&mut rt);
            assert!(rt.scroll_offset_f64("settings-content").unwrap().1 > 1.);
            assert_eq!(rect(&rt, "settings-back"), back, "Back must not scroll");
            rt.update(|_, tx| tx.scroll_into_view("settings-preview-larger"));
            settle(&mut rt);
            let [_, btn_y, _, bh] = rect(&rt, "settings-preview-larger");
            assert!(
                btn_y >= cy && btn_y + bh <= cy + ch + 1.,
                "last control unreachable: {btn_y}"
            );
        }
        for section in [
            "settings-editing",
            "settings-images",
            "settings-system",
            "settings-appearance",
        ] {
            rt.click(section);
            settle(&mut rt);
            assert!(rt.find("settings-section-title").is_some());
            assert_eq!(
                rect(&rt, "settings-back"),
                back,
                "Back must not move with sections"
            );
        }
        // Click the empty space near the right edge, not the label.
        let (x, y) = (bx + bw - 10., by + bh / 2.);
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        settle(&mut rt);
        assert!(!rt.state.settings.is_open());
    }
}
