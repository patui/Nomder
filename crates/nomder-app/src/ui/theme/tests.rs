use crate::{
    menu_tests::{Fixture, key, runtime, settle},
    ui::theme::{THEME_PERSIST_FAILED, WindowTheme},
    workspace::Mode,
};
use nomder_core::{
    preview_style::Style,
    theme::{AppearancePreference, ContrastPreference, ThemeId, ThemePreference, ThemeState},
};
use rune::{Color, Key, KeyEvent, Mods, SystemContrast};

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
fn settings_appearance_switches_palettes_contrast_persists_and_resets() {
    let fixture = Fixture::new();
    let path = fixture.0.join("theme-v1");
    let mut rt = runtime(&[]);
    rt.state.theme = ThemeState::load(path.clone());

    rt.key(command(','));
    settle(&mut rt);
    assert!(rt.find("settings-theme-neutral").is_some());
    assert!(rt.find("settings-theme-warm").is_some());
    assert!(rt.find("settings-theme-matcha").is_some());
    assert!(rt.find("settings-theme-tide").is_some());
    assert!(rt.find("settings-system-theme").is_some());
    assert!(rt.find("settings-contrast-high").is_some());

    // Switch palette to Warm, appearance to Dark, contrast to High
    rt.click("settings-theme-warm");
    settle(&mut rt);
    rt.click("settings-dark");
    settle(&mut rt);
    rt.click("settings-contrast-high");
    settle(&mut rt);

    let committed = rt.state.theme.committed();
    assert_eq!(committed.theme, ThemeId::Warm);
    assert_eq!(committed.appearance, AppearancePreference::Dark);
    assert_eq!(committed.contrast, ContrastPreference::High);
    assert!(rt.state.is_dark());
    assert!(rt.state.theme.is_high_contrast());

    // Reload from disk confirms atomic persistence
    assert_eq!(ThemeState::load(path.clone()).committed(), committed);

    // Reset restores defaults and persists
    rt.click("settings-theme-reset");
    settle(&mut rt);
    assert_eq!(rt.state.theme.committed(), ThemePreference::default());
    assert_eq!(ThemeState::load(path).committed(), ThemePreference::default());
}

#[test]
fn theme_preview_and_switch_leave_document_caret_dirty_and_preview_style_intact() {
    let fixture = Fixture::new();
    let path = fixture.0.join("theme-v1");
    let mut rt = runtime(&[]);
    rt.state.theme = ThemeState::load(path.clone());

    // Edit document in Source mode so it has dirty state and a non-zero caret
    rt.click("mode-editor");
    settle(&mut rt);
    key(&mut rt, Key::Text("hello theme".into()));
    settle(&mut rt);

    let doc_before = rt.state.active_doc().unwrap();
    let text_before = doc_before.editor().text.clone();
    let caret_before = doc_before.editor().focus;
    let dirty_before = doc_before.dirty();
    let rev_before = doc_before.preview_revision;
    let style_before = rt.state.preview_style.selected();

    // Open Settings, run rapid transient previews, then cancel via Escape
    rt.key(command(','));
    settle(&mut rt);
    rt.update(|s, _| {
        s.preview_theme(ThemePreference {
            theme: ThemeId::Matcha,
            appearance: AppearancePreference::Dark,
            contrast: ContrastPreference::Standard,
        });
        s.preview_theme(ThemePreference {
            theme: ThemeId::Tide,
            appearance: AppearancePreference::Light,
            contrast: ContrastPreference::High,
        });
    });
    settle(&mut rt);
    assert!(rt.state.theme.is_previewing());
    assert_eq!(rt.state.theme.resolved().id, ThemeId::Tide);
    assert!(!path.exists(), "transient preview must never write disk");

    // Escape leaves Settings and cancels transient preview, restoring committed Neutral
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    assert!(!rt.state.settings.is_open());
    assert!(!rt.state.theme.is_previewing());
    assert_eq!(rt.state.theme.resolved().id, ThemeId::Neutral);

    // Document bytes, dirty state, caret, mode, revision, and preview style are untouched
    let doc_after = rt.state.active_doc().unwrap();
    assert_eq!(doc_after.editor().text, text_before);
    assert_eq!(doc_after.editor().focus, caret_before);
    assert_eq!(doc_after.dirty(), dirty_before);
    assert_eq!(doc_after.preview_revision, rev_before);
    assert_eq!(doc_after.mode, Mode::Editor);
    assert_eq!(rt.state.preview_style.selected(), style_before);

    // Independent Preview style selection still works alongside built-in themes
    rt.key(command(','));
    settle(&mut rt);
    rt.click("settings-theme-matcha");
    settle(&mut rt);
    rt.click("settings-github");
    settle(&mut rt);
    assert_eq!(rt.state.theme.committed().theme, ThemeId::Matcha);
    assert_eq!(rt.state.preview_style.selected(), Style::GitHub);
}

#[test]
fn persist_failure_reports_truthfully_and_preserves_last_saved_theme() {
    let fixture = Fixture::new();
    let blocked = fixture.0.join("blocked-theme-dir");
    std::fs::create_dir_all(&blocked).unwrap();

    let mut rt = runtime(&[]);
    rt.state.theme = ThemeState::load(blocked);
    rt.key(command(','));
    settle(&mut rt);

    rt.click("settings-theme-tide");
    settle(&mut rt);
    assert_eq!(rt.state.status, THEME_PERSIST_FAILED);
    assert_eq!(rt.state.theme.committed().theme, ThemeId::Neutral);
}

#[test]
fn system_dark_and_forced_contrast_resolve_atomically_in_window_theme() {
    let state = ThemeState::default();
    state.observe_system(true, false);
    let dark_resolved = state.resolved();
    assert!(dark_resolved.dark);
    assert!(!dark_resolved.high_contrast);
    let wt_dark = WindowTheme::from_resolved(dark_resolved, None);
    assert_eq!(wt_dark.palette.reading, Color::srgb_u8(30, 31, 34));
    assert_eq!(wt_dark.palette.top, Color::srgb_u8(42, 43, 45));

    state.observe_system(false, false);
    let light_resolved = state.resolved();
    let wt_light = WindowTheme::from_resolved(light_resolved, None);
    assert_eq!(wt_light.palette.reading, Color::srgb_u8(255, 255, 255));
    assert_eq!(wt_light.palette.top, Color::srgb_u8(247, 247, 247));

    // Forced high-contrast system colors override Kit & Palette cleanly
    let forced = SystemContrast {
        window: Color::BLACK,
        text: Color::WHITE,
        highlight: Color::srgb_u8(255, 255, 0),
        highlight_text: Color::BLACK,
        disabled: Color::srgb_u8(160, 160, 160),
        button: Color::BLACK,
        button_text: Color::WHITE,
        link: Color::srgb_u8(0, 255, 255),
    };
    state.observe_system(true, true);
    let hc_resolved = state.resolved();
    let wt_forced = WindowTheme::from_resolved(hc_resolved, Some(forced));
    assert_eq!(wt_forced.kit.forced, Some(forced.highlight));
    assert_eq!(wt_forced.palette.reading, forced.window);
    assert_eq!(wt_forced.kit.c.text_base, forced.text);
}

#[test]
fn github_preview_style_keeps_classic_neutral_and_follows_all_other_themes() {
    use crate::ui::preview_style::GitHub;
    use crate::ui::theme::color;

    // Classic Neutral Light & Dark Standard keep exact pixel-identical GitHub RGBs
    let mut store = ThemeState::default();
    store.apply(ThemePreference {
        theme: ThemeId::Neutral,
        appearance: AppearancePreference::Light,
        contrast: ContrastPreference::Standard,
    }).unwrap();
    let neutral_light = GitHub::for_resolved(store.resolved());
    assert_eq!(neutral_light.background, Color::srgb_u8(255, 255, 255));
    assert_eq!(neutral_light.text_color(), Color::srgb_u8(31, 35, 40));
    assert_eq!(neutral_light.muted_color(), Color::srgb_u8(89, 99, 110));
    assert_eq!(neutral_light.line_color(), Color::srgb_u8(209, 217, 224));
    assert_eq!(neutral_light.surface_color(), Color::srgb_u8(246, 248, 250));
    assert_eq!(neutral_light.inline_color(), Color::srgb_u8(239, 241, 243));
    assert_eq!(neutral_light.link_color(), Color::srgb_u8(9, 105, 218));

    store.apply(ThemePreference {
        theme: ThemeId::Neutral,
        appearance: AppearancePreference::Dark,
        contrast: ContrastPreference::Standard,
    }).unwrap();
    let neutral_dark = GitHub::for_resolved(store.resolved());
    assert_eq!(neutral_dark.background, Color::srgb_u8(13, 17, 23));
    assert_eq!(neutral_dark.text_color(), Color::srgb_u8(240, 246, 252));
    assert_eq!(neutral_dark.muted_color(), Color::srgb_u8(145, 152, 161));
    assert_eq!(neutral_dark.line_color(), Color::srgb_u8(61, 68, 77));
    assert_eq!(neutral_dark.surface_color(), Color::srgb_u8(21, 27, 35));
    assert_eq!(neutral_dark.inline_color(), Color::srgb_u8(33, 40, 48));
    assert_eq!(neutral_dark.link_color(), Color::srgb_u8(88, 166, 255));

    // Every non-Neutral built-in theme (Light & Dark, Standard & High) and Neutral High-Contrast
    // derive all GitHub preview colors from active semantic ThemeTokens.
    for theme in ThemeId::ALL {
        for appearance in [AppearancePreference::Light, AppearancePreference::Dark] {
            for contrast in [ContrastPreference::Standard, ContrastPreference::High] {
                if theme == ThemeId::Neutral && contrast == ContrastPreference::Standard {
                    continue;
                }
                store.apply(ThemePreference { theme, appearance, contrast }).unwrap();
                let resolved = store.resolved();
                let t = resolved.tokens;
                let gh = GitHub::for_resolved(resolved);
                assert_eq!(gh.background, color(t.canvas), "{theme:?} {appearance:?} {contrast:?} bg");
                assert_eq!(gh.text_color(), color(t.text_primary), "{theme:?} {appearance:?} {contrast:?} text");
                assert_eq!(gh.muted_color(), color(t.text_muted), "{theme:?} {appearance:?} {contrast:?} muted");
                let expected_line = if resolved.high_contrast { t.border_strong } else { t.table_border };
                assert_eq!(gh.line_color(), color(expected_line), "{theme:?} {appearance:?} {contrast:?} line");
                assert_eq!(gh.surface_color(), color(t.table_header_bg), "{theme:?} {appearance:?} {contrast:?} surface");
                assert_eq!(gh.inline_color(), color(t.inline_code_bg), "{theme:?} {appearance:?} {contrast:?} inline");
                assert_eq!(gh.link_color(), color(t.link), "{theme:?} {appearance:?} {contrast:?} link");
                if theme != ThemeId::Neutral {
                    assert_ne!(gh.background, Color::srgb_u8(255, 255, 255), "{theme:?} must not stay stark white");
                    assert_ne!(gh.background, Color::srgb_u8(13, 17, 23), "{theme:?} must not stay classic dark");
                }
            }
        }
    }
}

#[test]
fn non_neutral_theme_propagates_to_split_github_preview_frontmatter_chrome_and_outline() {
    use crate::ui::theme::color;

    let fixture = Fixture::new();
    let doc_text = "---\ntitle: Warm Check\ntags: theme\n---\n# Heading One\n\n| A | B |\n|---|---|\n| 1 | 2 |\n";
    let path = fixture.0.join("warm-check.md");
    std::fs::write(&path, doc_text).unwrap();
    let mut rt = runtime(&[path]);
    rt.state.theme = ThemeState::load(fixture.0.join("theme-split"));
    let doc_id = rt.state.active_doc().unwrap().id;
    rt.update(|s, tx| {
        s.preview_style.choose(Style::GitHub).unwrap();
        s.request_mode(Mode::Split, tx);
        s.apply_theme(ThemePreference {
            theme: ThemeId::Warm,
            appearance: AppearancePreference::Light,
            contrast: ContrastPreference::Standard,
        });
    });
    settle(&mut rt);

    let warm_tokens = rt.state.theme.resolved().tokens;
    let preview_scroll = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(&format!("scroll-{doc_id}")))
        .expect("split preview scroll container");
    assert_eq!(preview_scroll.fill, color(warm_tokens.canvas));
    assert_ne!(preview_scroll.fill, Color::srgb_u8(255, 255, 255));

    let fm_card = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref().is_some_and(|k| k.starts_with("frontmatter-") && !k.starts_with("frontmatter-toggle-")))
        .expect("frontmatter properties card");
    assert_eq!(fm_card.fill, color(warm_tokens.table_header_bg));

    let tab_ind = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(&format!("tab-indicator-{doc_id}")))
        .expect("selected tab indicator");
    assert_eq!(tab_ind.fill, color(warm_tokens.accent));

    let active_mode = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("mode-split"))
        .expect("active split mode button");
    assert_eq!(active_mode.fill, color(warm_tokens.surface_pressed));

    // Open Outline and confirm active heading row uses Warm semantic selected_bg rather than hardcoded blue.
    rt.update(|s, _| s.outline = true);
    settle(&mut rt);
    let toc_row = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(&format!("toc-{doc_id}-0")))
        .expect("active outline heading row");
    assert_eq!(toc_row.fill, color(warm_tokens.selected_bg));
    assert_ne!(toc_row.fill, Color::srgb_u8(230, 236, 248));

    // Switching back to Neutral Light Standard restores exact classic GitHub/Neutral fills.
    rt.update(|s, _| {
        s.apply_theme(ThemePreference {
            theme: ThemeId::Neutral,
            appearance: AppearancePreference::Light,
            contrast: ContrastPreference::Standard,
        });
    });
    settle(&mut rt);

    let preview_neutral = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(&format!("scroll-{doc_id}")))
        .expect("neutral split preview scroll container");
    assert_eq!(preview_neutral.fill, Color::srgb_u8(255, 255, 255));
    let toc_neutral = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(&format!("toc-{doc_id}-0")))
        .expect("neutral active outline heading row");
    assert_eq!(toc_neutral.fill, Color::srgb_u8(230, 236, 248));
}

#[test]
fn every_theme_variant_renders_consistent_preview_controls_and_diagrams() {
    use crate::ui::theme::{color, control_tok, kit_control_tok, outline_active_colors};
    use nomder_core::theme::contrast_ratio;
    use rune::{HelpLook, tok};

    let fixture = Fixture::new();
    let path = fixture.0.join("theme-matrix.md");
    std::fs::write(
        &path,
        "---\ntitle: Matrix\n---\n# Heading One\n\n> quote\n\n| A | B |\n|---|---|\n| 1 | 2 |\n",
    ).unwrap();
    let yaml = fixture.0.join("theme-matrix-yaml.md");
    std::fs::write(&yaml, "---\nitems: [one, two]\n---\n# YAML Heading\n").unwrap();
    let mut rt = runtime(&[path]);
    rt.state.theme = ThemeState::load(fixture.0.join("theme-matrix"));

    let mut variants = 0;
    for theme in ThemeId::ALL {
        for appearance in [AppearancePreference::Light, AppearancePreference::Dark] {
            for contrast in [ContrastPreference::Standard, ContrastPreference::High] {
                variants += 1;
                let dark = appearance == AppearancePreference::Dark;
                let neutral = theme == ThemeId::Neutral && contrast == ContrastPreference::Standard;
                rt.update(|s, tx| {
                    s.apply_theme(ThemePreference { theme, appearance, contrast });
                    s.preview_style.choose(Style::GitHub).unwrap();
                    s.request_mode(Mode::Preview, tx);
                    s.outline = true;
                    s.viewing_diagram = None;
                });
                settle(&mut rt);
                let resolved = rt.state.theme.resolved();
                let t = resolved.tokens;
                let label = format!("{theme:?} {appearance:?} {contrast:?}");
                let find = |elements: Vec<rune::ElementInfo>, name: &str| {
                    elements.into_iter().find(|e| e.key.as_deref() == Some(name))
                        .unwrap_or_else(|| panic!("{label}: missing {name}"))
                };
                let id = rt.state.active_doc().unwrap().id;
                let wt = WindowTheme::from_resolved(resolved, None);

                let expected_bg = if !neutral {
                    color(t.canvas)
                } else if dark {
                    Color::srgb_u8(13, 17, 23)
                } else {
                    Color::srgb_u8(255, 255, 255)
                };
                assert_eq!(find(rt.elements(), &format!("scroll-{id}")).fill, expected_bg, "{label} preview");
                let expected_fm = if !neutral {
                    color(t.table_header_bg)
                } else if dark {
                    Color::srgb_u8(21, 27, 35)
                } else {
                    Color::srgb_u8(246, 248, 250)
                };
                let fm = rt.elements().into_iter()
                    .find(|e| e.key.as_deref().is_some_and(|k| k.starts_with("frontmatter-") && !k.starts_with("frontmatter-toggle-")))
                    .unwrap_or_else(|| panic!("{label}: missing frontmatter"));
                assert_eq!(fm.fill, expected_fm, "{label} frontmatter");

                let (fg, bg) = outline_active_colors(resolved);
                assert_eq!(find(rt.elements(), &format!("toc-{id}-0")).fill, bg, "{label} outline");
                let control = control_tok(resolved);
                assert_eq!(kit_control_tok(&wt.kit).hover, control.hover, "{label} toolbar hover");
                assert_eq!(kit_control_tok(&wt.kit).press, control.press, "{label} toolbar press");
                let tooltip = crate::ui::overlay::tooltip::help_look(&wt);
                if neutral {
                    let legacy = tok::theme(dark);
                    assert_eq!(control.hover, legacy.hover, "{label}");
                    assert_eq!(control.press, legacy.press, "{label}");
                    assert_eq!(control.text, legacy.text, "{label}");
                    assert_eq!(control.bg, legacy.bg, "{label}");
                    assert_eq!(control.card, legacy.card, "{label}");
                    assert_eq!(tooltip, HelpLook::system(dark), "{label} tooltip");
                } else {
                    assert_eq!(control.hover, color(t.surface_hover), "{label}");
                    assert_eq!(control.text, color(t.text_primary), "{label}");
                    assert_eq!(fg, color(t.selected_fg), "{label}");
                    assert_eq!(find(rt.elements(), &format!("tab-indicator-{id}")).fill, color(t.accent), "{label} tab");
                    assert_eq!(tooltip.fill, wt.kit.c.surface_raised, "{label} tooltip");
                    assert_eq!(tooltip.ink, wt.kit.c.text_base, "{label} tooltip ink");
                    for (name, back) in [
                        ("canvas", t.canvas),
                        ("header", t.table_header_bg),
                        ("inline", t.inline_code_bg),
                    ] {
                        assert!(contrast_ratio(t.text_primary, back) >= 4.5, "{label} text on {name}");
                    }
                    assert!(contrast_ratio(t.link, t.canvas) >= 4.5, "{label} link");
                    assert!(contrast_ratio(t.selected_fg, t.selected_bg) >= 4.5, "{label} selection");
                    assert!(contrast_ratio(t.text_inverse, t.text_primary) >= 4.5, "{label} diagram close");
                }

                rt.update(|s, _| s.viewing_diagram = Some("graph TD; A-->B".into()));
                settle(&mut rt);
                let (card, canvas) = if !neutral {
                    (color(t.surface_overlay), color(t.canvas))
                } else if dark {
                    (Color::srgb_u8(28, 28, 32), Color::srgb_u8(20, 20, 23))
                } else {
                    (Color::srgb_u8(255, 255, 255), Color::srgb_u8(248, 249, 250))
                };
                assert_eq!(find(rt.elements(), "diagram-preview").fill, card, "{label} diagram card");
                assert_eq!(find(rt.elements(), "diagram-preview-viewport").fill, canvas, "{label} diagram canvas");
                let close = if !neutral {
                    color(t.text_primary)
                } else if dark {
                    Color::srgb_u8(244, 244, 245)
                } else {
                    Color::srgb_u8(24, 24, 27)
                };
                assert_eq!(find(rt.elements(), "diagram-close").fill, close, "{label} diagram close");

                rt.update(|s, _| {
                    s.viewing_diagram = None;
                    s.preview_style.choose(Style::Nomder).unwrap();
                });
                settle(&mut rt);
                assert_eq!(find(rt.elements(), &format!("scroll-{id}")).fill, color(t.canvas), "{label} Nomder preview");
                let fm = rt.elements().into_iter()
                    .find(|e| e.key.as_deref().is_some_and(|k| k.starts_with("frontmatter-") && !k.starts_with("frontmatter-toggle-")))
                    .unwrap_or_else(|| panic!("{label}: missing Nomder frontmatter"));
                assert_eq!(fm.fill, color(t.surface_secondary), "{label} Nomder frontmatter");
            }
        }
    }
    assert_eq!(variants, 16);

    // YAML fallback cards follow the same GitHub preview palette when the theme changes.
    let mut yaml_rt = runtime(&[yaml]);
    yaml_rt.state.theme = ThemeState::load(fixture.0.join("theme-matrix-yaml"));
    yaml_rt.update(|s, tx| {
        s.preview_style.choose(Style::GitHub).unwrap();
        s.request_mode(Mode::Preview, tx);
        s.apply_theme(ThemePreference {
            theme: ThemeId::Tide,
            appearance: AppearancePreference::Dark,
            contrast: ContrastPreference::High,
        });
    });
    settle(&mut yaml_rt);
    let fallback = yaml_rt.elements().into_iter()
        .find(|e| e.key.as_deref() == Some("frontmatter-yaml-fallback"));
    assert!(fallback.is_some(), "YAML fallback card");
    assert_eq!(fallback.unwrap().fill, color(yaml_rt.state.theme.resolved().tokens.table_header_bg));
}

#[test]
fn real_view_observes_host_before_resolving_github_preview_and_split() {
    let fixture = Fixture::new();
    let path = fixture.0.join("system.md");
    let raw = b"\xef\xbb\xbf# Theme\r\n\r\nA **bold** line.\r\n";
    std::fs::write(&path, raw).unwrap();
    let mut rt = runtime(std::slice::from_ref(&path));
    rt.state.theme = ThemeState::load(fixture.0.join("theme-v1"));
    rt.update(|s, _| { s.preview_style.choose(Style::GitHub).unwrap(); });
    let id = rt.state.active_doc().unwrap().id;
    let preview_key = format!("scroll-{id}");
    let forced = SystemContrast {
        window: Color::srgb_u8(12, 22, 32), text: Color::WHITE,
        highlight: Color::srgb_u8(255, 255, 0), highlight_text: Color::BLACK,
        disabled: Color::srgb_u8(150, 150, 150), button: Color::BLACK,
        button_text: Color::WHITE, link: Color::srgb_u8(0, 255, 255),
    };
    for mode in [Mode::Preview, Mode::Split] {
        rt.update(|s, tx| { s.request_mode(mode, tx); });
        for (dark, hc, colors) in [
            (false, false, None), (true, false, None), (true, true, None),
            (false, false, Some(forced)), (false, false, None),
        ] {
            rt.set_system_dark(dark);
            rt.set_system_increased_contrast(hc);
            rt.set_system_contrast(colors);
            settle(&mut rt);
            let theme = rt.state.theme.resolved();
            assert_eq!((theme.dark, theme.high_contrast), (dark, hc || colors.is_some()));
            let expected = if let Some(sc) = colors {
                sc.window
            } else if hc {
                crate::ui::theme::color(theme.tokens.canvas)
            } else if dark {
                Color::srgb_u8(13, 17, 23)
            } else {
                Color::WHITE
            };
            let canvas = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(&preview_key))
                .expect("GitHub reading pane is still mounted");
            assert_eq!(canvas.fill, expected);
            let doc = rt.state.active_doc().unwrap();
            assert_eq!((doc.id, doc.mode, doc.dirty()), (id, mode, false));
        }
    }
    assert_eq!(std::fs::read(path).unwrap(), raw);
    assert!(!fixture.0.join("theme-v1").exists(), "frame observation must not persist");
}
