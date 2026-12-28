//! Store-backed settings preference descriptors and intent outcomes (#191 Phase A).
//!
//! Reuses Nomder's existing domain stores and atomic wire formats. Does not
//! introduce write-behind, redesign Settings UI, move controls, or depend on
//! unfinished #131 document lifecycle contracts. Document/session-adjacent
//! preferences (view modes, autosave) stay outside this pipeline until those
//! contracts land.
//!
//! Pipeline per representative control: Intent → Validate → ApplyEffect →
//! PersistOutcome, stamped by preference domain and a domain revision.

use crate::{appearance, preview_style, theme};

#[cfg(test)]
mod tests;

/// Persistence domain for a preference. Each maps to an existing store file.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum PreferenceDomain {
    Theme,
    Appearance,
    PreviewStyle,
}

impl PreferenceDomain {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Theme => "theme",
            Self::Appearance => "appearance",
            Self::PreviewStyle => "preview_style",
        }
    }

    pub const fn storage_file(self) -> &'static str {
        match self {
            Self::Theme => "theme-v1",
            Self::Appearance => "appearance-v1",
            Self::PreviewStyle => "preview-style-v1",
        }
    }
}

/// Stable preference keys for Settings rows that this Phase A pipeline covers.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum PreferenceKey {
    ThemeVariant,
    AppearanceMode,
    Contrast,
    PreviewStyle,
    EditorFamily,
    EditorSize,
    PreviewFamily,
    PreviewPercent,
}

impl PreferenceKey {
    pub const fn id(self) -> &'static str {
        match self {
            Self::ThemeVariant => "theme_variant",
            Self::AppearanceMode => "appearance_mode",
            Self::Contrast => "contrast",
            Self::PreviewStyle => "preview_style",
            Self::EditorFamily => "editor_family",
            Self::EditorSize => "editor_size",
            Self::PreviewFamily => "preview_family",
            Self::PreviewPercent => "preview_percent",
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

/// Catalog of store-backed preferences covered by Phase A. Navigation, About,
/// File associations, view modes, and session-only toggles are intentionally
/// absent until later batches.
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
];

pub fn descriptor(key: PreferenceKey) -> Option<&'static PreferenceDescriptor> {
    CATALOG.iter().find(|row| row.key == key)
}

/// Proposed change before validation. Values are typed next-states for a domain.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SettingsIntent {
    Theme(theme::ThemePreference),
    Appearance(appearance::Preferences),
    PreviewStyle(preview_style::Style),
}

impl SettingsIntent {
    pub const fn domain(&self) -> PreferenceDomain {
        match self {
            Self::Theme(_) => PreferenceDomain::Theme,
            Self::Appearance(_) => PreferenceDomain::Appearance,
            Self::PreviewStyle(_) => PreferenceDomain::PreviewStyle,
        }
    }
}

/// Validation failure for an intent. Typed theme / preview-style values need
/// no extra checks; typography validates font family names.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ValidationError {
    InvalidFontFamily { which: FontTarget, message: String },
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
    Failed,
}

impl PersistOutcome {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Saved => "saved",
            Self::Unchanged => "unchanged",
            Self::NoStorage => "no_storage",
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
        SettingsIntent::Theme(_) | SettingsIntent::PreviewStyle(_) => Ok(()),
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
