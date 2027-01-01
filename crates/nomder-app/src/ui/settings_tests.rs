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
    assert!(rt.state.is_dark());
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
    assert!(rt.find("settings-associations").is_none());
    rt.click("settings-file-associations");
    settle(&mut rt);
    assert_eq!(
        rt.state.settings.section,
        crate::ui::settings_route::Section::FileAssociations
    );
    assert!(rt.find("settings-file-associations-panel").is_some());
    assert!(rt.find("association-register").is_some());
    assert!(rt.find("file-associations-dialog").is_none());
    // The inline section is not a nested dialog, so Escape leaves Settings.
    rt.key(command('w'));
    settle(&mut rt);
    assert!(!rt.state.settings.is_open());
    rt.key(command(','));
    settle(&mut rt);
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
    assert!(!rt.state.is_dark());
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
            s.set_dark(dark);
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

fn focused_key(rt: &rune::Runtime<crate::workspace::State>) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|node| node.focused)
        .and_then(|node| node.key)
}

#[test]
fn about_section_shows_only_app_name_and_version_and_is_keyboard_reachable() {
    use crate::ui::settings_route::Section;
    for (width, height) in [(980., 650.), (440., 420.)] {
        let mut rt = crate::app::build()
            .with_state(crate::workspace::State::default())
            .headless_runtime((width, height), rune::Env::new(false, 1.));
        rt.key(command(','));
        settle(&mut rt);
        assert!(rt.find("settings-about").is_some());
        // Tab from the initial Back focus walks the navigation in order.
        let mut visited = vec![focused_key(&rt)];
        for _ in 0..12 {
            if focused_key(&rt).as_deref() == Some("settings-about") {
                break;
            }
            key(&mut rt, Key::Tab);
            settle(&mut rt);
            visited.push(focused_key(&rt));
        }
        assert_eq!(
            focused_key(&rt).as_deref(),
            Some("settings-about"),
            "About not reachable by Tab at {width}: {visited:?}"
        );
        key(&mut rt, Key::Text(" ".into()));
        settle(&mut rt);
        assert!(rt.state.settings.is_open());
        assert_eq!(rt.state.settings.section, Section::About);
        let title = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("settings-section-title"))
            .and_then(|e| e.text);
        assert_eq!(title.as_deref(), Some("About"));
        let texts: Vec<String> = rt
            .elements()
            .into_iter()
            .filter(|e| {
                matches!(
                    e.key.as_deref(),
                    Some("settings-about-name" | "settings-about-version")
                )
            })
            .filter_map(|e| e.text)
            .collect();
        assert_eq!(
            texts,
            vec![
                "Nomder".to_owned(),
                format!("Version {}", env!("CARGO_PKG_VERSION"))
            ]
        );
        let content_texts: Vec<String> = rt
            .elements()
            .into_iter()
            .filter(|e| {
                e.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("settings-about-"))
            })
            .filter_map(|e| e.text)
            .collect();
        assert!(
            content_texts
                .iter()
                .all(|t| !t.contains("http") && !t.contains("github")),
            "About must not show a repository URL: {content_texts:?}"
        );
        key(&mut rt, Key::Escape);
        settle(&mut rt);
        assert!(!rt.state.settings.is_open());
    }
}

#[test]
fn file_associations_section_is_listed_between_images_and_system() {
    let mut rt = runtime(&[]);
    rt.key(command(','));
    settle(&mut rt);
    let rect = |rt: &rune::Runtime<crate::workspace::State>, key: &str| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("{key} missing"))
            .rect
    };
    let images = rect(&rt, "settings-images")[1];
    let associations = rect(&rt, "settings-file-associations")[1];
    let system = rect(&rt, "settings-system")[1];
    let about = rect(&rt, "settings-about")[1];
    assert!(images < associations && associations < system && system < about);
    rt.click("settings-system");
    settle(&mut rt);
    assert!(rt.find("settings-associations").is_none());
    assert!(rt.find("settings-diagnostics").is_some());
}

#[test]
fn settings_sections_keep_every_control_reachable_and_in_order_after_unification() {
    // #191 regression: routing the remaining persisted preferences through the
    // shared pipeline must not move, rename or drop any Settings control.
    let mut rt = runtime(&[]);
    rt.key(command(','));
    settle(&mut rt);
    let present = |rt: &rune::Runtime<crate::workspace::State>, key: &str| {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .map(|e| e.rect)
    };
    let nav = [
        "settings-appearance",
        "settings-editing",
        "settings-images",
        "settings-file-associations",
        "settings-system",
        "settings-about",
    ];
    let mut last = f32::MIN;
    for key in nav {
        let rect = present(&rt, key).unwrap_or_else(|| panic!("{key} missing"));
        assert!(rect[1] > last, "{key} moved out of sidebar order");
        last = rect[1];
    }
    let sections: [(&str, &[&str]); 5] = [
        (
            "settings-appearance",
            &[
                "settings-nomder",
                "settings-github",
                "settings-editor-family-value-trigger",
                "settings-preview-family-value-trigger",
                "settings-view-mode-source-show",
                "settings-view-mode-source-hide",
                "settings-view-mode-live-show",
                "settings-view-mode-live-hide",
                "settings-view-mode-split-show",
                "settings-view-mode-split-hide",
                "settings-view-mode-preview-show",
                "settings-view-mode-preview-hide",
            ],
        ),
        ("settings-images", &["settings-cache", "settings-offline", "settings-clear"]),
        ("settings-system", &[
            "settings-diagnostics",
            "settings-open-log",
            "settings-export-diagnostics",
            "settings-clear-logs",
        ]),
        ("settings-editing", &[]),
        ("settings-about", &["settings-about-name", "settings-about-version"]),
    ];
    for (section, keys) in sections {
        rt.click(section);
        settle(&mut rt);
        let mut previous = f32::MIN;
        for key in keys {
            rt.update(|_, tx| tx.scroll_into_view(*key));
            settle(&mut rt);
            let rect = present(&rt, key).unwrap_or_else(|| panic!("{key} missing in {section}"));
            assert!(rect[2] > 0. && rect[3] > 0., "{key} has no size");
            if section != "settings-appearance" || !key.ends_with("-hide") {
                assert!(rect[1] >= previous, "{key} moved above the previous control");
                previous = rect[1];
            }
        }
        assert!(present(&rt, "settings-back").is_some());
    }
    // Editor and Preview font controls stay separate.
    rt.click("settings-appearance");
    settle(&mut rt);
    let editor = present(&rt, "settings-editor-family-value-trigger").unwrap();
    let preview = present(&rt, "settings-preview-family-value-trigger").unwrap();
    assert!(preview[1] > editor[1]);
}

#[test]
fn settings_view_mode_and_remote_image_changes_keep_existing_behavior() {
    let mut rt = runtime(&[]);
    rt.key(command(','));
    settle(&mut rt);
    use nomder_core::view_modes::ViewMode;
    rt.update(|s, _| {
        assert!(s.set_view_mode_available(ViewMode::Split, false));
        assert!(s.set_view_mode_available(ViewMode::Source, false));
        assert!(s.set_view_mode_available(ViewMode::Live, false));
        // Last enabled mode is refused and stays available.
        assert!(!s.set_view_mode_available(ViewMode::Preview, false));
        // Re-selecting the current value is accepted.
        assert!(s.set_view_mode_available(ViewMode::Preview, true));
    });
    settle(&mut rt);
    let available = rt.state.available_modes();
    assert!(available.is_last(ViewMode::Preview));
    rt.update(|s, _| {
        for mode in [ViewMode::Split, ViewMode::Source, ViewMode::Live] {
            assert!(s.set_view_mode_available(mode, true));
        }
    });
    assert_eq!(rt.state.available_modes().count(), 4);

    rt.click("settings-images");
    settle(&mut rt);
    let before = rt.state.remote_images.borrow().enabled(true);
    rt.click("settings-offline");
    settle(&mut rt);
    assert_eq!(rt.state.remote_images.borrow().enabled(true), !before);
    rt.click("settings-offline");
    settle(&mut rt);
    assert_eq!(rt.state.remote_images.borrow().enabled(true), before);
}

/// #303: the retired preference file is deliberately ignored, not migrated or
/// deleted. Exercise startup with a real legacy profile in a child process so
/// the test never changes process-wide environment for other test threads.
#[test]
fn retired_window_material_profile_keeps_all_modes_opaque() {
    const CHILD_PROFILE: &str = "NOMDER_TEST_RETIRED_MATERIAL_PROFILE";
    const LEGACY: &str = "nomder-window-material-v1\nmaterial=acrylic\nsidebar=70\neditor=90\n";
    if let Some(profile) = std::env::var_os(CHILD_PROFILE) {
        let profile = std::path::PathBuf::from(profile);
        let mut rt = crate::app::build().headless_runtime((1200., 1000.), rune::Env::new(false, 1.));
        assert!(rt.state.is_dark());
        assert_eq!(rt.state.appearance.current().editor_size, 17);
        rt.update(|s, _| {
            s.open(&[profile.join("document.md")]);
            s.set_workspace_visible(true);
        });
        rt.frame(0.);
        settle(&mut rt);
        let d = rt.state.active_doc().unwrap();
        let (id, source) = (d.id, d.editor().text.clone());
        for (mode, button) in [
            (Mode::Editor, "mode-editor"),
            (Mode::Live, "mode-live"),
            (Mode::Split, "mode-split"),
            (Mode::Preview, "mode-preview"),
        ] {
            rt.click(button);
            // Let the pre-existing mode transition finish before inspecting opacity.
            for _ in 0..80 { rt.frame(1.0 / 60.0); }
            assert_eq!(rt.state.active_doc().unwrap().mode, mode);
            let mut keys = vec!["workspace-content".to_string(), "workspace-top-bar".to_string()];
            match mode {
                Mode::Editor => keys.push(format!("editor-scroll-{id}")),
                Mode::Live => keys.push("live-viewport".into()),
                Mode::Split => {
                    keys.push(format!("editor-scroll-{id}"));
                    keys.push(format!("scroll-{id}"));
                }
                Mode::Preview => keys.push(format!("scroll-{id}")),
            }
            for key in keys {
                let node = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key.as_str()) && !e.exiting)
                    .unwrap_or_else(|| panic!("missing {key}"));
                assert_eq!(node.fill.a, 1., "non-opaque surface: {key}");
                assert_eq!(node.opacity, 1., "non-opaque group: {key}");
            }
            assert_eq!(rt.state.active_doc().unwrap().editor().text, source);
        }
        more(&mut rt, "settings");
        assert!(rt.find("settings-theme-neutral").is_some());
        assert!(rt.find("settings-dark").is_some());
        for key in ["settings-material-solid", "settings-material-system", "settings-material-acrylic",
                    "settings-material-mica", "settings-material-mica-alt", "settings-material-glass",
                    "settings-sidebar-opacity", "settings-editor-opacity"] {
            assert!(rt.find(key).is_none(), "retired control remains: {key}");
        }
        rt.click("settings-back");
        settle(&mut rt);
        assert_eq!(rt.state.active_doc().unwrap().editor().text, source);
        assert_eq!(std::fs::read_to_string(profile.join("document.md")).unwrap(), source);
        assert_eq!(std::fs::read_to_string(profile.join("window-material-v1")).unwrap(), LEGACY);
        return;
    }

    let fixture = crate::menu_tests::Fixture::new();
    fixture.file("window-material-v1", LEGACY);
    fixture.file("theme-v1", "nomder-theme-v1\ntheme=neutral\nappearance=dark\ncontrast=standard\n");
    fixture.file("appearance-v1", "nomder-appearance-v1\n17\n125\n\n\n");
    fixture.file("document.md", "# Heading\n\nA **bold** sentence.\n");
    let name = format!("{}::retired_window_material_profile_keeps_all_modes_opaque",
        module_path!().split_once("::").unwrap().1);
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &name, "--nocapture", "--test-threads=1"])
        .env(CHILD_PROFILE, &fixture.0)
        .env("NOMDER_STATE_DIR", &fixture.0)
        .env_remove("NOMDER_DOCUMENTS_DIR")
        .env("NOMDER_REMOTE_IMAGES", "0")
        .env("NOMDER_AUTO_SAVE", "0")
        .env("NOMDER_NATIVE_MATERIAL_EXPERIMENT", "1")
        .output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success() && stdout.contains("1 passed"),
        "child did not pass:\n{stdout}\n{}", String::from_utf8_lossy(&output.stderr));
}
