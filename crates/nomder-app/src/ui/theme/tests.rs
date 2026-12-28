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
    let dark_resolved = state.resolved_for(true, false);
    assert!(dark_resolved.dark);
    assert!(!dark_resolved.high_contrast);
    let wt_dark = WindowTheme::from_resolved(dark_resolved, None);
    assert_eq!(wt_dark.palette.reading, Color::srgb_u8(30, 31, 34));
    assert_eq!(wt_dark.palette.top, Color::srgb_u8(42, 43, 45));

    let light_resolved = state.resolved_for(false, false);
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
    let hc_resolved = state.resolved_for(true, true);
    let wt_forced = WindowTheme::from_resolved(hc_resolved, Some(forced));
    assert_eq!(wt_forced.kit.forced, Some(forced.highlight));
    assert_eq!(wt_forced.palette.reading, forced.window);
    assert_eq!(wt_forced.kit.c.text_base, forced.text);
}
