use super::*;
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nomder-theme-test-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn all_theme_ids_are_unique_and_round_trip() {
    let mut seen = HashSet::new();
    for id in ThemeId::ALL {
        assert!(seen.insert(id.id()), "duplicate theme id {}", id.id());
        assert_eq!(ThemeId::parse(id.id()), Some(id));
    }
    assert_eq!(ThemeId::parse("unknown-theme"), None);
}

#[test]
fn neutral_standard_preserves_exact_existing_workspace_palette_pixels() {
    let light = generated::lookup(ThemeId::Neutral, false, false);
    assert_eq!(light.canvas, Rgb::new(255, 255, 255));
    assert_eq!(light.surface, Rgb::new(247, 247, 247));
    assert_eq!(light.divider, Rgb::new(230, 230, 230));
    assert_eq!(light.chrome_icon, Rgb::new(106, 114, 130));

    let dark = generated::lookup(ThemeId::Neutral, true, false);
    assert_eq!(dark.canvas, Rgb::new(30, 31, 34));
    assert_eq!(dark.surface, Rgb::new(42, 43, 45));
    assert_eq!(dark.divider, Rgb::new(56, 57, 59));
    assert_eq!(dark.chrome_icon, Rgb::new(176, 183, 193));
}

#[test]
fn standard_chrome_dividers_stay_as_subtle_as_neutral_in_every_theme() {
    // Neutral Standard pins the reviewed default divider pixels.
    assert_eq!(
        generated::lookup(ThemeId::Neutral, false, false).divider,
        Rgb::new(230, 230, 230)
    );
    assert_eq!(
        generated::lookup(ThemeId::Neutral, true, false).divider,
        Rgb::new(56, 57, 59)
    );

    for id in ThemeId::ALL {
        for dark in [false, true] {
            let t = generated::lookup(id, dark, false);
            let label = format!("{id:?} dark={dark}");
            for (bg_name, bg) in [("canvas", t.canvas), ("surface", t.surface)] {
                let cr = contrast_ratio(t.divider, bg);
                // Light dividers sit near 1.25:1 on the canvas; dark Neutral is
                // 1.43:1 on its canvas and 1.23:1 on its surface.
                assert!(
                    (1.10..=1.45).contains(&cr),
                    "{label}: divider on {bg_name} = {cr:.2}, expected 1.10..=1.45"
                );
            }
            // A chrome divider must stay subtler than the document border.
            assert!(
                contrast_ratio(t.divider, t.canvas) < contrast_ratio(t.border, t.canvas),
                "{label}: divider should be subtler than border"
            );
            if id != ThemeId::Neutral {
                // Generated dividers keep the theme hue instead of turning gray.
                let d = t.divider;
                assert!(
                    d.r != d.g || d.g != d.b,
                    "{label}: divider lost its theme tint"
                );
            }

            // High-contrast variants keep their strong divider.
            let hc = generated::lookup(id, dark, true);
            let hc_cr = contrast_ratio(hc.divider, hc.canvas);
            assert!(
                hc_cr >= 3.0,
                "{id:?} dark={dark} high contrast: divider on canvas = {hc_cr:.2}"
            );
        }
    }
}

#[test]
fn all_16_variants_meet_wcag_contrast_invariants() {
    for id in ThemeId::ALL {
        for dark in [false, true] {
            for hc in [false, true] {
                let t = generated::lookup(id, dark, hc);
                let principal = if hc { 7.0 } else { 4.5 };
                let label = format!("{:?} dark={dark} hc={hc}", id);
                for (bg_name, bg) in [
                    ("canvas", t.canvas),
                    ("surface", t.surface),
                    ("surface_secondary", t.surface_secondary),
                    ("surface_overlay", t.surface_overlay),
                ] {
                    assert!(
                        contrast_ratio(t.text_primary, bg) >= principal,
                        "{label}: text_primary on {bg_name} = {:.2}",
                        contrast_ratio(t.text_primary, bg)
                    );
                    assert!(
                        contrast_ratio(t.text_secondary, bg) >= 4.5,
                        "{label}: text_secondary on {bg_name} = {:.2}",
                        contrast_ratio(t.text_secondary, bg)
                    );
                    assert!(
                        contrast_ratio(t.text_muted, bg) >= 4.5,
                        "{label}: text_muted on {bg_name} = {:.2}",
                        contrast_ratio(t.text_muted, bg)
                    );
                }
                assert!(contrast_ratio(t.link, t.canvas) >= principal, "{label}: link");
                assert!(contrast_ratio(t.accent_fg, t.accent) >= principal, "{label}: accent_fg");
                assert!(contrast_ratio(t.selected_fg, t.selected_bg) >= principal, "{label}: selected_fg");
                assert!(contrast_ratio(t.added_fg, t.added_bg) >= principal, "{label}: added_fg");
                assert!(contrast_ratio(t.removed_fg, t.removed_bg) >= principal, "{label}: removed_fg");
                assert!(contrast_ratio(t.warning_fg, t.warning_bg) >= principal, "{label}: warning_fg");
                assert!(contrast_ratio(t.error_fg, t.error_bg) >= principal, "{label}: error_fg");
                assert!(contrast_ratio(t.gutter_fg, t.gutter_bg) >= 4.5, "{label}: gutter_fg");
                assert!(contrast_ratio(t.gutter_active_fg, t.gutter_bg) >= principal, "{label}: gutter_active_fg");
                assert!(contrast_ratio(t.focus_ring, t.canvas) >= 3.0, "{label}: focus_ring");
                assert!(contrast_ratio(t.caret, t.canvas) >= 3.0, "{label}: caret");
                assert!(contrast_ratio(t.border_strong, t.canvas) >= 3.0, "{label}: border_strong");
                for (name, syn) in [
                    ("keyword", t.syntax_keyword),
                    ("string", t.syntax_string),
                    ("number", t.syntax_number),
                    ("function", t.syntax_function),
                    ("type", t.syntax_type),
                    ("operator", t.syntax_operator),
                ] {
                    assert!(contrast_ratio(syn, t.canvas) >= principal, "{label}: syntax_{name} on canvas");
                    assert!(contrast_ratio(syn, t.code_block_bg) >= principal, "{label}: syntax_{name} on code_block_bg");
                }
                assert!(contrast_ratio(t.syntax_comment, t.canvas) >= 4.5, "{label}: syntax_comment");
                assert!(contrast_ratio(t.syntax_comment, t.code_block_bg) >= 4.5, "{label}: syntax_comment on code_block_bg");
            }
        }
    }
}

#[test]
fn transient_preview_latest_wins_and_cancel_restores_committed_without_disk_writes() {
    let dir = temp_dir("preview");
    let path = dir.join("theme-v1");
    let mut state = ThemeState::load(path.clone());
    let g0 = state.generation();

    let warm = ThemePreference {
        theme: ThemeId::Warm,
        ..ThemePreference::default()
    };
    let matcha = ThemePreference {
        theme: ThemeId::Matcha,
        appearance: AppearancePreference::Dark,
        contrast: ContrastPreference::High,
    };

    let ev1 = state.preview(warm).expect("preview emits event");
    assert_eq!(ev1.kind, ThemeEventKind::Preview);
    assert_eq!(ev1.theme, ThemeId::Warm);
    assert!(state.is_previewing());
    assert!(!path.exists(), "preview must not touch disk");

    let ev2 = state.preview(matcha).expect("latest-wins preview");
    assert_eq!(ev2.theme, ThemeId::Matcha);
    assert!(ev2.dark);
    assert!(ev2.high_contrast);
    assert_eq!(state.resolved().id, ThemeId::Matcha);
    assert!(state.generation() > g0);

    let ev3 = state.cancel_preview().expect("cancel restores committed");
    assert_eq!(ev3.kind, ThemeEventKind::CancelPreview);
    assert!(!state.is_previewing());
    assert_eq!(state.resolved().id, ThemeId::Neutral);
    assert!(!path.exists());
    assert!(state.cancel_preview().is_none(), "second cancel is a no-op");

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn apply_persists_atomically_and_handles_corrupt_unknown_and_disk_failure() {
    let dir = temp_dir("persist");
    let path = dir.join("theme-v1");
    let mut state = ThemeState::load(path.clone());
    let pref = ThemePreference {
        theme: ThemeId::Tide,
        appearance: AppearancePreference::Dark,
        contrast: ContrastPreference::High,
    };
    let ev = state.apply(pref).unwrap().expect("apply emits event");
    assert_eq!(ev.kind, ThemeEventKind::Apply);
    assert_eq!(state.committed(), pref);

    // Reloading reads persisted preference
    let reloaded = ThemeState::load(path.clone());
    assert_eq!(reloaded.committed(), pref);

    // Applying identical preference is a no-op
    assert!(state.apply(pref).unwrap().is_none());

    // Reset returns to default and persists
    let reset = state.reset_to_default().unwrap().expect("reset emits event");
    assert_eq!(reset.kind, ThemeEventKind::Reset);
    assert_eq!(ThemeState::load(path.clone()).committed(), ThemePreference::default());

    // Unknown IDs fall back safely while valid fields survive
    fs::write(&path, "nomder-theme-v1\ntheme=nonexistent\nappearance=dark\ncontrast=high\n").unwrap();
    let partial = ThemeState::load(path.clone());
    assert_eq!(partial.committed().theme, ThemeId::Neutral);
    assert_eq!(partial.committed().appearance, AppearancePreference::Dark);
    assert_eq!(partial.committed().contrast, ContrastPreference::High);

    // Corrupt header falls back safely to default
    fs::write(&path, "garbage-header\ntheme=warm\n").unwrap();
    assert_eq!(ThemeState::load(path.clone()).committed(), ThemePreference::default());

    // Disk write failure (path is an existing directory) preserves last saved preference
    let blocked = dir.join("blocked-dir");
    fs::create_dir_all(&blocked).unwrap();
    let mut failing = ThemeState::load(blocked);
    let err = failing.apply(pref).unwrap_err();
    assert_eq!(err.0, ThemePersistError::WriteFailed);
    assert_eq!(err.1.kind, ThemeEventKind::PersistFailed);
    assert_eq!(failing.committed(), ThemePreference::default());

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn system_appearance_and_contrast_observation_respects_preferences() {
    let mut state = ThemeState::default();
    assert!(!state.is_dark());
    assert!(!state.is_high_contrast());

    let ev = state.observe_system(true, true).expect("system change fires");
    assert_eq!(ev.kind, ThemeEventKind::SystemChange);
    assert!(state.is_dark());
    assert!(state.is_high_contrast());

    // Unchanged system observation is a no-op
    assert!(state.observe_system(true, true).is_none());

    // Explicit Light + Standard overrides system
    state
        .apply(ThemePreference {
            theme: ThemeId::Neutral,
            appearance: AppearancePreference::Light,
            contrast: ContrastPreference::Standard,
        })
        .unwrap();
    assert!(!state.is_dark());
    assert!(!state.is_high_contrast());
    // System change while pinned to explicit Light/Standard is a no-op
    assert!(state.observe_system(false, false).is_none());
}

#[test]
fn window_snapshot_tracks_ignored_host_changes_and_is_not_persisted_or_shared() {
    let dir = temp_dir("window-host");
    let path = dir.join("theme-v1");
    let mut a = ThemeState::load(path.clone());
    let b = ThemeState::load(path.clone());
    let pinned = ThemePreference {
        theme: ThemeId::Warm,
        appearance: AppearancePreference::Light,
        contrast: ContrastPreference::Standard,
    };
    a.apply(pinned).unwrap();
    let bytes = fs::read(&path).unwrap();
    let before = a.resolved();
    assert!(a.observe_system(true, true).is_none());
    assert_eq!(a.resolved(), before);
    assert_eq!(fs::read(&path).unwrap(), bytes);

    // A transient System preview adopts the latest host, even if it changed
    // while both axes were pinned. No frame polling or preference write needed.
    let follow = ThemePreference { theme: ThemeId::Tide, ..ThemePreference::default() };
    let preview = a.preview(follow).unwrap();
    assert!(preview.dark && preview.high_contrast);
    let changed = a.observe_system(false, true).unwrap();
    assert!(!changed.dark && changed.high_contrast);
    assert_eq!(changed.generation, preview.generation + 1);
    assert!(a.observe_system(false, true).is_none());
    let restored = a.cancel_preview().unwrap();
    assert!(!restored.dark && !restored.high_contrast);
    assert_eq!(fs::read(&path).unwrap(), bytes);

    // A different window's OS observation remains entirely independent.
    assert!(!b.is_dark() && !b.is_high_contrast());
    assert_eq!(b.generation(), 1);
    fs::remove_dir_all(dir).unwrap();
}
