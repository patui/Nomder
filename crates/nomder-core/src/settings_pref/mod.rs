//! Store-backed settings preference descriptors and intent outcomes (#191).
//!
//! Reuses Nomder's existing domain stores and atomic wire formats. Does not
//! introduce write-behind, redesign Settings UI, or move controls. The
//! persisted Settings preferences (theme, window material, appearance/typography,
//! preview style, available view modes, remote image cache/offline) report their
//! durable result through this shared vocabulary. Session-only status
//! (autosave, draft recovery), platform actions (file associations) and
//! diagnostic actions are not preferences and have no store.
//!
//! Pipeline per representative control: Intent → Validate → ApplyEffect →
//! PersistOutcome, stamped by preference domain and a domain revision.

use crate::{appearance, preview_style, theme, theme::material, view_modes};

#[cfg(test)]
mod tests;

/// Persistence domain for a preference. Each maps to an existing store file.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum PreferenceDomain {
    Theme,
    WindowMaterial,
    Appearance,
    PreviewStyle,
    ViewModes,
    RemoteImages,
}

impl PreferenceDomain {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Theme => "theme",
            Self::WindowMaterial => "window_material",
            Self::Appearance => "appearance",
            Self::PreviewStyle => "preview_style",
            Self::ViewModes => "view_modes",
            Self::RemoteImages => "remote_images",
        }
    }

    pub const fn storage_file(self) -> &'static str {
        match self {
            Self::Theme => "theme-v1",
            Self::WindowMaterial => "window-material-v1",
            Self::Appearance => "appearance-v1",
            Self::PreviewStyle => "preview-style-v1",
            Self::ViewModes => "view-modes-v1",
            Self::RemoteImages => "image-cache-settings-v1",
        }
    }
}

/// Stable preference keys for Settings rows that this Phase A pipeline covers.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum PreferenceKey {
    ThemeVariant,
    AppearanceMode,
    Contrast,
    BackgroundMaterial,
    SidebarOpacity,
    EditorOpacity,
    PreviewStyle,
    EditorFamily,
    EditorSize,
    PreviewFamily,
    PreviewPercent,
    ViewModeSource,
    ViewModeLive,
    ViewModeSplit,
    ViewModePreview,
    RemoteImageCache,
    RemoteImageOffline,
}

impl PreferenceKey {
    pub const fn id(self) -> &'static str {
        match self {
            Self::ThemeVariant => "theme_variant",
            Self::AppearanceMode => "appearance_mode",
            Self::Contrast => "contrast",
            Self::BackgroundMaterial => "background_material",
            Self::SidebarOpacity => "sidebar_opacity",
            Self::EditorOpacity => "editor_opacity",
            Self::PreviewStyle => "preview_style",
            Self::EditorFamily => "editor_family",
            Self::EditorSize => "editor_size",
            Self::PreviewFamily => "preview_family",
            Self::PreviewPercent => "preview_percent",
            Self::ViewModeSource => "view_mode_source",
            Self::ViewModeLive => "view_mode_live",
            Self::ViewModeSplit => "view_mode_split",
            Self::ViewModePreview => "view_mode_preview",
            Self::RemoteImageCache => "remote_image_cache",
            Self::RemoteImageOffline => "remote_image_offline",
        }
    }
}

/// Static description of a preference. UI layout and wording stay with the app.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PreferenceDescriptor {
    pub key: PreferenceKey,
    pub domain: PreferenceDomain,
    pub label: &'static str,
    pub restart_required: bool,
}

/// Catalog of every persisted Settings preference. Navigation, About, File
/// associations (platform registration), diagnostics actions, and the
/// session-only Editing status are intentionally absent: none of them stores a
/// preference.
pub const CATALOG: &[PreferenceDescriptor] = &[
    PreferenceDescriptor {
        key: PreferenceKey::ThemeVariant,
        domain: PreferenceDomain::Theme,
        label: "Theme",
        restart_required: false,
    },
    PreferenceDescriptor {
        key: PreferenceKey::AppearanceMode,
        domain: PreferenceDomain::Theme,
        label: "Appearance",
        restart_required: false,
    },
    PreferenceDescriptor {
        key: PreferenceKey::Contrast,
        domain: PreferenceDomain::Theme,
        label: "Contrast",
        restart_required: false,
    },
    PreferenceDescriptor {
        key: PreferenceKey::BackgroundMaterial,
        domain: PreferenceDomain::WindowMaterial,
        label: "Background Material",
        restart_required: false,
    },
    PreferenceDescriptor {
        key: PreferenceKey::SidebarOpacity,
        domain: PreferenceDomain::WindowMaterial,
        label: "Sidebar Opacity",
        restart_required: false,
    },
    PreferenceDescriptor {
        key: PreferenceKey::EditorOpacity,
        domain: PreferenceDomain::WindowMaterial,
        label: "Editor Opacity",
        restart_required: false,
    },
    PreferenceDescriptor {
        key: PreferenceKey::PreviewStyle,
        domain: PreferenceDomain::PreviewStyle,
        label: "Preview style",
        restart_required: false,
    },
    PreferenceDescriptor {
        key: PreferenceKey::EditorFamily,
        domain: PreferenceDomain::Appearance,
        label: "Editor font",
        restart_required: false,
    },
    PreferenceDescriptor {
        key: PreferenceKey::EditorSize,
        domain: PreferenceDomain::Appearance,
        label: "Editor size",
        restart_required: false,
    },
    PreferenceDescriptor {
        key: PreferenceKey::PreviewFamily,
        domain: PreferenceDomain::Appearance,
        label: "Preview font",
        restart_required: false,
    },
    PreferenceDescriptor {
        key: PreferenceKey::PreviewPercent,
        domain: PreferenceDomain::Appearance,
        label: "Preview zoom",
        restart_required: false,
    },
    PreferenceDescriptor {
        key: PreferenceKey::ViewModeSource,
        domain: PreferenceDomain::ViewModes,
        label: "Source Editor",
        restart_required: false,
    },
    PreferenceDescriptor {
        key: PreferenceKey::ViewModeLive,
        domain: PreferenceDomain::ViewModes,
        label: "Live Edit",
        restart_required: false,
    },
    PreferenceDescriptor {
        key: PreferenceKey::ViewModeSplit,
        domain: PreferenceDomain::ViewModes,
        label: "Split View",
        restart_required: false,
    },
    PreferenceDescriptor {
        key: PreferenceKey::ViewModePreview,
        domain: PreferenceDomain::ViewModes,
        label: "Preview",
        restart_required: false,
    },
    PreferenceDescriptor {
        key: PreferenceKey::RemoteImageCache,
        domain: PreferenceDomain::RemoteImages,
        label: "Cache images on disk",
        restart_required: false,
    },
    PreferenceDescriptor {
        key: PreferenceKey::RemoteImageOffline,
        domain: PreferenceDomain::RemoteImages,
        label: "Offline mode",
        restart_required: false,
    },
];

/// Preference key of one Available View Modes row.
pub const fn view_mode_key(mode: view_modes::ViewMode) -> PreferenceKey {
    match mode {
        view_modes::ViewMode::Source => PreferenceKey::ViewModeSource,
        view_modes::ViewMode::Live => PreferenceKey::ViewModeLive,
        view_modes::ViewMode::Split => PreferenceKey::ViewModeSplit,
        view_modes::ViewMode::Preview => PreferenceKey::ViewModePreview,
    }
}

pub fn descriptor(key: PreferenceKey) -> Option<&'static PreferenceDescriptor> {
    CATALOG.iter().find(|row| row.key == key)
}

/// Proposed change before validation. Values are typed next-states for a domain.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SettingsIntent {
    Theme(theme::ThemePreference),
    WindowMaterial(material::MaterialPreference),
    Appearance(appearance::Preferences),
    PreviewStyle(preview_style::Style),
    /// Show or hide one ordinary view mode.
    ViewMode { mode: view_modes::ViewMode, on: bool },
    /// Toggle one remote image setting (cache on disk or offline mode).
    RemoteImage(RemoteImageSetting),
}

/// The two persisted remote image preferences.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum RemoteImageSetting {
    CacheOnDisk,
    Offline,
}

impl RemoteImageSetting {
    /// Settings checkbox index used by the remote image service.
    pub const fn from_index(which: u8) -> Option<Self> {
        match which {
            0 => Some(Self::CacheOnDisk),
            1 => Some(Self::Offline),
            _ => None,
        }
    }
    pub const fn key(self) -> PreferenceKey {
        match self {
            Self::CacheOnDisk => PreferenceKey::RemoteImageCache,
            Self::Offline => PreferenceKey::RemoteImageOffline,
        }
    }
}

impl SettingsIntent {
    pub const fn domain(&self) -> PreferenceDomain {
        match self {
            Self::Theme(_) => PreferenceDomain::Theme,
            Self::WindowMaterial(_) => PreferenceDomain::WindowMaterial,
            Self::Appearance(_) => PreferenceDomain::Appearance,
            Self::PreviewStyle(_) => PreferenceDomain::PreviewStyle,
            Self::ViewMode { .. } => PreferenceDomain::ViewModes,
            Self::RemoteImage(_) => PreferenceDomain::RemoteImages,
        }
    }
}

/// Validation failure for an intent. Typed theme / preview-style values need
/// no extra checks; typography validates font family names.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ValidationError {
    InvalidFontFamily { which: FontTarget, message: String },
    /// Hiding this mode would leave no ordinary view mode available.
    LastViewMode { mode: view_modes::ViewMode },
    /// Not a remote image preference index (for example the cache purge action).
    UnknownRemoteImageSetting { index: u8 },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum FontTarget {
    Editor,
    Preview,
}

impl FontTarget {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Editor => "editor",
            Self::Preview => "preview",
        }
    }
}

/// Durable result after an apply attempt. Privacy-safe: no paths or values.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum PersistOutcome {
    Saved,
    Unchanged,
    NoStorage,
    /// Accepted and handed to the store's background writer; the durable
    /// result is not known synchronously.
    Queued,
    Failed,
}

impl PersistOutcome {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Saved => "saved",
            Self::Unchanged => "unchanged",
            Self::NoStorage => "no_storage",
            Self::Queued => "queued",
            Self::Failed => "failed",
        }
    }
}

/// Stamped command result for diagnostics and UI status.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct CommandResult {
    pub domain: PreferenceDomain,
    pub outcome: PersistOutcome,
    /// Domain revision stamp (theme generation or appearance revision sum).
    /// Not a document/#131 source stamp.
    pub domain_version: u64,
}

/// Report returned after a successful validation + apply attempt.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplyReport {
    pub result: CommandResult,
    /// Present only when `outcome == Failed`; never includes paths.
    pub persist_error: Option<String>,
}

/// Validate an intent without mutating stores.
pub fn validate(intent: &SettingsIntent) -> Result<(), ValidationError> {
    match intent {
        SettingsIntent::Theme(_)
        | SettingsIntent::WindowMaterial(_)
        | SettingsIntent::PreviewStyle(_)
        | SettingsIntent::ViewMode { .. }
        | SettingsIntent::RemoteImage(_) => Ok(()),
        SettingsIntent::Appearance(prefs) => {
            if let Err(message) = appearance::family_name(&prefs.editor_family) {
                return Err(ValidationError::InvalidFontFamily {
                    which: FontTarget::Editor,
                    message,
                });
            }
            if let Err(message) = appearance::family_name(&prefs.preview_family) {
                return Err(ValidationError::InvalidFontFamily {
                    which: FontTarget::Preview,
                    message,
                });
            }
            Ok(())
        }
    }
}

fn normalize_appearance(next: appearance::Preferences) -> appearance::Preferences {
    let mut normalized = next;
    normalized.editor_family = appearance::family_name(&normalized.editor_family)
        .expect("validated")
        .to_owned();
    normalized.preview_family = appearance::family_name(&normalized.preview_family)
        .expect("validated")
        .to_owned();
    normalized.editor_size = normalized
        .editor_size
        .clamp(appearance::EDITOR_MIN, appearance::EDITOR_MAX);
    normalized.preview_percent = normalized
        .preview_percent
        .clamp(appearance::PREVIEW_MIN, appearance::PREVIEW_MAX);
    normalized
}

fn appearance_version(store: &appearance::Store) -> u64 {
    store
        .editor_revision()
        .wrapping_add(store.preview_revision())
}

/// Apply + persist typography through the existing appearance store. Caller is
/// responsible for any editor/preview reflow side effects around this call.
pub fn apply_appearance(
    store: &mut appearance::Store,
    next: appearance::Preferences,
) -> Result<ApplyReport, ValidationError> {
    validate(&SettingsIntent::Appearance(next.clone()))?;
    let before = store.current().clone();
    let normalized = normalize_appearance(next);
    let unchanged = before == normalized;
    let has_storage = store.has_storage();
    // Always delegate to the store so an unchanged value can retry a prior failed write.
    match store.apply(normalized) {
        Ok(()) => Ok(ApplyReport {
            result: CommandResult {
                domain: PreferenceDomain::Appearance,
                outcome: if unchanged {
                    PersistOutcome::Unchanged
                } else if has_storage {
                    PersistOutcome::Saved
                } else {
                    PersistOutcome::NoStorage
                },
                domain_version: appearance_version(store),
            },
            persist_error: None,
        }),
        Err(message) => Ok(ApplyReport {
            result: CommandResult {
                domain: PreferenceDomain::Appearance,
                outcome: PersistOutcome::Failed,
                domain_version: appearance_version(store),
            },
            persist_error: Some(message),
        }),
    }
}

/// Persist a material preference without touching editor or typography revisions.
/// The UI/native host separately handles requests and observes acceptance;
/// this durable result does not claim that the compositor activated a material.
pub fn apply_window_material(
    store: &mut material::MaterialStore,
    next: material::MaterialPreference,
) -> ApplyReport {
    let (outcome, persist_error) = match store.apply(next) {
        Ok(material::MaterialPersist::Saved) => (PersistOutcome::Saved, None),
        Ok(material::MaterialPersist::Unchanged) => (PersistOutcome::Unchanged, None),
        Ok(material::MaterialPersist::InMemory) => (PersistOutcome::NoStorage, None),
        Err(_) => (PersistOutcome::Failed, Some("Could not save background material preferences.".into())),
    };
    ApplyReport {
        result: CommandResult {
            domain: PreferenceDomain::WindowMaterial,
            outcome,
            domain_version: store.revision(),
        },
        persist_error,
    }
}

/// Apply + persist preview style through the existing store. Re-selecting the
/// same style still retries a prior failed save (store contract).
pub fn apply_preview_style(
    store: &mut preview_style::Store,
    style: preview_style::Style,
) -> ApplyReport {
    let has_storage = store.has_storage();
    let version = match style {
        preview_style::Style::Nomder => 1,
        preview_style::Style::GitHub => 2,
    };
    match store.choose(style) {
        Ok(()) => ApplyReport {
            result: CommandResult {
                domain: PreferenceDomain::PreviewStyle,
                outcome: if has_storage {
                    PersistOutcome::Saved
                } else {
                    PersistOutcome::NoStorage
                },
                domain_version: version,
            },
            persist_error: None,
        },
        Err(message) => ApplyReport {
            result: CommandResult {
                domain: PreferenceDomain::PreviewStyle,
                outcome: PersistOutcome::Failed,
                domain_version: version,
            },
            persist_error: Some(message),
        },
    }
}

/// Map a theme apply/reset event into the shared persist outcome vocabulary.
/// ThemeState remains the authority for preview/apply/system transitions.
pub fn outcome_from_theme_event(kind: theme::ThemeEventKind) -> Option<PersistOutcome> {
    match kind {
        theme::ThemeEventKind::Apply | theme::ThemeEventKind::Reset => Some(PersistOutcome::Saved),
        theme::ThemeEventKind::PersistFailed => Some(PersistOutcome::Failed),
        theme::ThemeEventKind::Preview
        | theme::ThemeEventKind::CancelPreview
        | theme::ThemeEventKind::SystemChange => None,
    }
}

pub fn theme_command_result(ev: &theme::ThemeEvent) -> Option<CommandResult> {
    outcome_from_theme_event(ev.kind).map(|outcome| CommandResult {
        domain: PreferenceDomain::Theme,
        outcome,
        domain_version: ev.generation,
    })
}

fn view_modes_version(available: view_modes::Available) -> u64 {
    view_modes::ALL.iter().fold(0u64, |mask, mode| {
        mask | (u64::from(available.enabled(*mode)) << mode.index())
    })
}

/// Result of an Available View Modes intent.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ViewModeApply {
    /// Validation refused the intent; nothing changed and nothing was written.
    Rejected(ValidationError),
    Applied(ApplyReport),
}

/// Intent, Validate, ApplyEffect, PersistOutcome for one Available View Modes
/// row, through the existing view-modes-v1 store. The store applies the choice
/// in memory even when the write fails; the caller still runs the existing
/// document mode fallback afterwards, exactly as before.
pub fn apply_view_mode(
    store: &mut view_modes::Store,
    mode: view_modes::ViewMode,
    on: bool,
) -> ViewModeApply {
    let before = store.current();
    let Some(next) = before.with(mode, on) else {
        return ViewModeApply::Rejected(ValidationError::LastViewMode { mode });
    };
    let unchanged = before == next;
    let has_storage = store.has_storage();
    // Always delegate to the store so re-selecting the current value retries a prior failed write.
    match store.set(next) {
        Ok(()) => ViewModeApply::Applied(ApplyReport {
            result: CommandResult {
                domain: PreferenceDomain::ViewModes,
                outcome: if unchanged {
                    PersistOutcome::Unchanged
                } else if has_storage {
                    PersistOutcome::Saved
                } else {
                    PersistOutcome::NoStorage
                },
                domain_version: view_modes_version(store.current()),
            },
            persist_error: None,
        }),
        Err(message) => ViewModeApply::Applied(ApplyReport {
            result: CommandResult {
                domain: PreferenceDomain::ViewModes,
                outcome: PersistOutcome::Failed,
                domain_version: view_modes_version(store.current()),
            },
            persist_error: Some(message),
        }),
    }
}

/// Classify a remote image settings toggle. The remote image service flips the
/// value immediately and persists image-cache-settings-v1 on its background
/// writer, so an accepted change is Queued, not Saved. generation is the
/// service settings generation observed after the toggle (0 without a service).
pub fn remote_image_toggle_result(
    index: u8,
    has_service: bool,
    generation: u64,
) -> Result<CommandResult, ValidationError> {
    let Some(_setting) = RemoteImageSetting::from_index(index) else {
        return Err(ValidationError::UnknownRemoteImageSetting { index });
    };
    Ok(CommandResult {
        domain: PreferenceDomain::RemoteImages,
        outcome: if has_service {
            PersistOutcome::Queued
        } else {
            PersistOutcome::NoStorage
        },
        domain_version: generation,
    })
}
