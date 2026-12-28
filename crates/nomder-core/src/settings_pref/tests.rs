use super::*;
use crate::{appearance::Preferences, preview_style::Style, theme::ThemeEventKind};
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
    assert_eq!(CATALOG.len(), 8);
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
