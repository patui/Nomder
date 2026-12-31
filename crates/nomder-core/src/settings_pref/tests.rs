use super::*;
use crate::{appearance::Preferences, preview_style::Style, theme::ThemeEventKind, view_modes};
use std::{
    env, fs,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Temp(std::path::PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = env::temp_dir().join(format!(
            "nomder-settings-pref-{}-{}-{}",
            tag,
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn catalog_covers_phase_a_keys_and_storage_files() {
    assert_eq!(CATALOG.len(), 17);
    let mut seen = std::collections::BTreeSet::new();
    for row in CATALOG {
        assert!(seen.insert(row.key.id()), "duplicate key {}", row.key.id());
        assert!(!row.restart_required);
        assert!(!row.label.is_empty());
        assert!(!row.domain.storage_file().is_empty());
        assert_eq!(descriptor(row.key).map(|d| d.key), Some(row.key));
    }
    assert_eq!(PreferenceDomain::Theme.storage_file(), "theme-v1");
    assert_eq!(PreferenceDomain::Appearance.storage_file(), "appearance-v1");
    assert_eq!(
        PreferenceDomain::PreviewStyle.storage_file(),
        "preview-style-v1"
    );
}

#[test]
fn validate_rejects_invalid_font_families_only() {
    validate(&SettingsIntent::PreviewStyle(Style::GitHub)).unwrap();
    validate(&SettingsIntent::Appearance(Preferences::default())).unwrap();
    let bad = Preferences {
        editor_family: "Bad, serif".into(),
        ..Preferences::default()
    };
    match validate(&SettingsIntent::Appearance(bad)).unwrap_err() {
        ValidationError::InvalidFontFamily { which, .. } => {
            assert_eq!(which, FontTarget::Editor);
        }
        other => panic!("unexpected validation error {other:?}"),
    }
}

#[test]
fn appearance_intent_persists_and_reports_unchanged() {
    let tmp = Temp::new("appearance");
    let path = tmp.0.join("appearance-v1");
    let mut store = appearance::Store::load(path);
    assert!(store.has_storage());

    let next = Preferences {
        editor_family: "DejaVu Serif".into(),
        editor_size: 17,
        preview_family: String::new(),
        preview_percent: 125,
    };
    let report = apply_appearance(&mut store, next.clone()).unwrap();
    assert_eq!(report.result.outcome, PersistOutcome::Saved);
    assert_eq!(report.result.domain, PreferenceDomain::Appearance);
    assert!(report.result.domain_version > 0);
    assert!(report.persist_error.is_none());
    assert_eq!(store.current(), &next);

    let again = apply_appearance(&mut store, next).unwrap();
    assert_eq!(again.result.outcome, PersistOutcome::Unchanged);
}

#[test]
fn appearance_without_storage_reports_no_storage() {
    let mut store = appearance::Store::default();
    assert!(!store.has_storage());
    let report = apply_appearance(
        &mut store,
        Preferences {
            editor_size: 15,
            ..Preferences::default()
        },
    )
    .unwrap();
    assert_eq!(report.result.outcome, PersistOutcome::NoStorage);
    assert_eq!(store.current().editor_size, 15);
}

#[test]
fn preview_style_intent_persists_through_existing_store() {
    let tmp = Temp::new("preview");
    let path = tmp.0.join("preview-style-v1");
    let mut store = preview_style::Store::load(path);
    assert_eq!(store.selected(), Style::Nomder);
    let report = apply_preview_style(&mut store, Style::GitHub);
    assert_eq!(report.result.outcome, PersistOutcome::Saved);
    assert_eq!(store.selected(), Style::GitHub);
    let retry = apply_preview_style(&mut store, Style::GitHub);
    assert_eq!(retry.result.outcome, PersistOutcome::Saved);
}

#[test]
fn theme_events_map_to_shared_persist_outcomes() {
    assert_eq!(
        outcome_from_theme_event(ThemeEventKind::Apply),
        Some(PersistOutcome::Saved)
    );
    assert_eq!(
        outcome_from_theme_event(ThemeEventKind::Reset),
        Some(PersistOutcome::Saved)
    );
    assert_eq!(
        outcome_from_theme_event(ThemeEventKind::PersistFailed),
        Some(PersistOutcome::Failed)
    );
    assert_eq!(outcome_from_theme_event(ThemeEventKind::Preview), None);
    assert_eq!(
        outcome_from_theme_event(ThemeEventKind::CancelPreview),
        None
    );
    assert_eq!(
        outcome_from_theme_event(ThemeEventKind::SystemChange),
        None
    );
}

fn applied(result: ViewModeApply) -> ApplyReport {
    match result {
        ViewModeApply::Applied(report) => report,
        ViewModeApply::Rejected(error) => panic!("unexpected rejection {error:?}"),
    }
}

#[test]
fn catalog_covers_every_persisted_settings_preference() {
    use view_modes::ViewMode;
    for mode in view_modes::ALL {
        let row = descriptor(view_mode_key(mode)).expect("view mode row");
        assert_eq!(row.domain, PreferenceDomain::ViewModes);
        assert_eq!(row.label, mode.label());
    }
    for setting in [RemoteImageSetting::CacheOnDisk, RemoteImageSetting::Offline] {
        let row = descriptor(setting.key()).expect("remote image row");
        assert_eq!(row.domain, PreferenceDomain::RemoteImages);
    }
    assert_eq!(PreferenceDomain::ViewModes.storage_file(), "view-modes-v1");
    assert_eq!(
        PreferenceDomain::RemoteImages.storage_file(),
        "image-cache-settings-v1"
    );
    assert_eq!(
        SettingsIntent::ViewMode {
            mode: ViewMode::Live,
            on: false
        }
        .domain(),
        PreferenceDomain::ViewModes
    );
    assert_eq!(
        SettingsIntent::RemoteImage(RemoteImageSetting::Offline).domain(),
        PreferenceDomain::RemoteImages
    );
    assert_eq!(PersistOutcome::Queued.code(), "queued");
}

#[test]
fn view_mode_intent_persists_in_existing_wire_format_and_reports_unchanged() {
    use view_modes::ViewMode;
    let tmp = Temp::new("view-modes");
    let path = tmp.0.join("view-modes-v1");
    let mut store = view_modes::Store::load(path.clone());
    let report = applied(apply_view_mode(&mut store, ViewMode::Source, false));
    assert_eq!(report.result.outcome, PersistOutcome::Saved);
    assert_eq!(report.result.domain, PreferenceDomain::ViewModes);
    assert!(!store.current().enabled(ViewMode::Source));
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "nomder-view-modes-v1 source=0 live=1 split=1 preview=1\n"
    );
    assert_eq!(
        view_modes::Store::load(path.clone()).current(),
        store.current()
    );
    let again = applied(apply_view_mode(&mut store, ViewMode::Source, false));
    assert_eq!(again.result.outcome, PersistOutcome::Unchanged);
    let shown = applied(apply_view_mode(&mut store, ViewMode::Source, true));
    assert_eq!(shown.result.outcome, PersistOutcome::Saved);
    assert!(store.current().enabled(ViewMode::Source));
}

#[test]
fn view_mode_intent_rejects_hiding_the_last_mode_without_writing() {
    use view_modes::ViewMode;
    let tmp = Temp::new("view-modes-last");
    let path = tmp.0.join("view-modes-v1");
    let mut store = view_modes::Store::load(path.clone());
    for mode in [ViewMode::Source, ViewMode::Live, ViewMode::Split] {
        applied(apply_view_mode(&mut store, mode, false));
    }
    let before = fs::read(&path).unwrap();
    assert_eq!(
        apply_view_mode(&mut store, ViewMode::Preview, false),
        ViewModeApply::Rejected(ValidationError::LastViewMode {
            mode: ViewMode::Preview
        })
    );
    assert!(store.current().is_last(ViewMode::Preview));
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn view_mode_without_storage_reports_no_storage() {
    let mut store = view_modes::Store::default();
    assert!(!store.has_storage());
    let report = applied(apply_view_mode(
        &mut store,
        view_modes::ViewMode::Split,
        false,
    ));
    assert_eq!(report.result.outcome, PersistOutcome::NoStorage);
    assert!(!store.current().enabled(view_modes::ViewMode::Split));
}

#[test]
fn view_mode_failed_write_keeps_choice_and_retry_saves_it() {
    use view_modes::ViewMode;
    let tmp = Temp::new("view-modes-fail");
    // The settings "directory" is a regular file, so the atomic write cannot succeed.
    let blocker = tmp.0.join("blocked");
    fs::write(&blocker, b"x").unwrap();
    let path = blocker.join("view-modes-v1");
    let mut store = view_modes::Store::load(path.clone());
    let report = applied(apply_view_mode(&mut store, ViewMode::Live, false));
    assert_eq!(report.result.outcome, PersistOutcome::Failed);
    assert!(report.persist_error.is_some());
    // Store contract: the choice still applies for this run.
    assert!(!store.current().enabled(ViewMode::Live));
    assert!(!path.exists());
    fs::remove_file(&blocker).unwrap();
    let retry = applied(apply_view_mode(&mut store, ViewMode::Live, false));
    assert_eq!(retry.result.outcome, PersistOutcome::Unchanged);
    assert!(!view_modes::Store::load(path).current().enabled(ViewMode::Live));
}

#[test]
fn remote_image_toggles_report_queued_background_persistence() {
    let cached = remote_image_toggle_result(0, true, 3).unwrap();
    assert_eq!(cached.domain, PreferenceDomain::RemoteImages);
    assert_eq!(cached.outcome, PersistOutcome::Queued);
    assert_eq!(cached.domain_version, 3);
    let offline = remote_image_toggle_result(1, true, 4).unwrap();
    assert_eq!(offline.outcome, PersistOutcome::Queued);
    assert_eq!(
        remote_image_toggle_result(1, false, 0).unwrap().outcome,
        PersistOutcome::NoStorage
    );
    assert_eq!(
        remote_image_toggle_result(2, true, 5),
        Err(ValidationError::UnknownRemoteImageSetting { index: 2 })
    );
    assert_eq!(
        RemoteImageSetting::from_index(0).map(RemoteImageSetting::key),
        Some(PreferenceKey::RemoteImageCache)
    );
    assert_eq!(
        RemoteImageSetting::from_index(1).map(RemoteImageSetting::key),
        Some(PreferenceKey::RemoteImageOffline)
    );
}

#[test]
fn window_material_uses_independent_catalog_and_durable_result() {
    let tmp = Temp::new("window-material");
    let path = tmp.0.join("window-material-v1");
    for key in [PreferenceKey::BackgroundMaterial, PreferenceKey::SidebarOpacity, PreferenceKey::EditorOpacity] {
        let d = descriptor(key).expect("material preference");
        assert_eq!(d.domain, PreferenceDomain::WindowMaterial);
        assert_eq!(d.domain.storage_file(), "window-material-v1");
    }
    let p = material::MaterialPreference { choice: material::MaterialChoice::System, sidebar: 65, editor: 95 };
    assert_eq!(SettingsIntent::WindowMaterial(p).domain(), PreferenceDomain::WindowMaterial);
    assert!(validate(&SettingsIntent::WindowMaterial(p)).is_ok());
    let mut store = material::MaterialStore::load(path.clone());
    let report = apply_window_material(&mut store, p);
    assert_eq!(report.result.outcome, PersistOutcome::Saved);
    assert_eq!(report.result.domain_version, 1);
    assert_eq!(material::MaterialStore::load(path).current(),p);
    assert_eq!(apply_window_material(&mut store,p).result.outcome,PersistOutcome::Unchanged);
    let blocked = tmp.0.join("blocked");
    fs::create_dir(&blocked).unwrap();
    let mut store = material::MaterialStore::load(blocked);
    let report = apply_window_material(&mut store,p);
    assert_eq!(report.result.outcome, PersistOutcome::Failed);
    assert_eq!(report.result.domain_version,0);
    assert!(report.persist_error.is_some());
    assert_eq!(store.current(),material::MaterialPreference::default());
    let mut store = material::MaterialStore::default();
    assert_eq!(apply_window_material(&mut store,p).result.outcome,PersistOutcome::NoStorage);
}
