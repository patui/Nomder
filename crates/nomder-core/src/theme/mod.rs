//! Unified semantic theme domain model, OKLCH-generated built-in palettes,
//! transient preview state machine, and versioned preference persistence (#227).
//!
//! Pure domain crate module: no GUI or platform rendering dependencies.

pub mod generated;
pub mod material;
pub mod store;
#[cfg(test)]
mod tests;

use std::{cell::Cell, path::PathBuf};
pub use store::{ThemePersistError, ThemeStore};

/// Opaque 8-bit sRGB color.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub const fn to_array(self) -> [u8; 3] {
        [self.r, self.g, self.b]
    }
}

/// Straight-alpha 8-bit sRGB color (for scrims and translucent overlays).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }
}

/// Built-in semantic theme identifiers.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum ThemeId {
    #[default]
    Neutral,
    Warm,
    Matcha,
    Tide,
}

impl ThemeId {
    pub const ALL: [Self; 4] = [Self::Neutral, Self::Warm, Self::Matcha, Self::Tide];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Neutral => "neutral",
            Self::Warm => "warm",
            Self::Matcha => "matcha",
            Self::Tide => "tide",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Neutral => "Neutral",
            Self::Warm => "Warm",
            Self::Matcha => "Matcha",
            Self::Tide => "Tide",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "neutral" => Some(Self::Neutral),
            "warm" => Some(Self::Warm),
            "matcha" => Some(Self::Matcha),
            "tide" => Some(Self::Tide),
            _ => None,
        }
    }
}

/// Light/Dark/System appearance preference.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum AppearancePreference {
    #[default]
    System,
    Light,
    Dark,
}

impl AppearancePreference {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    pub const fn id(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "system" => Some(Self::System),
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            _ => None,
        }
    }

    pub const fn resolve_dark(self, system_dark: bool) -> bool {
        match self {
            Self::System => system_dark,
            Self::Light => false,
            Self::Dark => true,
        }
    }
}

/// Standard/High/System contrast policy preference.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum ContrastPreference {
    #[default]
    System,
    Standard,
    High,
}

impl ContrastPreference {
    pub const ALL: [Self; 3] = [Self::System, Self::Standard, Self::High];

    pub const fn id(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Standard => "standard",
            Self::High => "high",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Standard => "Standard",
            Self::High => "High",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "system" => Some(Self::System),
            "standard" => Some(Self::Standard),
            "high" => Some(Self::High),
            _ => None,
        }
    }

    pub const fn resolve_high_contrast(self, system_high_contrast: bool) -> bool {
        match self {
            Self::System => system_high_contrast,
            Self::Standard => false,
            Self::High => true,
        }
    }
}

/// Persisted user theme preferences (independent from typography and preview presentation style).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub struct ThemePreference {
    pub theme: ThemeId,
    pub appearance: AppearancePreference,
    pub contrast: ContrastPreference,
}

impl ThemePreference {
    pub fn is_default(self) -> bool {
        self == Self::default()
    }

    fn resolve(self, host: HostAppearance, previewing: bool, generation: u64) -> ResolvedTheme {
        let dark = self.appearance.resolve_dark(host.dark);
        let high_contrast = self.contrast.resolve_high_contrast(host.high_contrast);
        ResolvedTheme {
            id: self.theme,
            appearance: self.appearance,
            contrast: self.contrast,
            dark,
            high_contrast,
            previewing,
            generation,
            tokens: generated::lookup(self.theme, dark, high_contrast),
        }
    }
}

/// Complete semantic color token set for one resolved theme variant.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct ThemeTokens {
    // Surfaces
    pub canvas: Rgb,
    pub surface: Rgb,
    pub surface_secondary: Rgb,
    pub surface_hover: Rgb,
    pub surface_pressed: Rgb,
    pub surface_selected: Rgb,
    pub surface_overlay: Rgb,
    // Borders & chrome
    pub divider: Rgb,
    pub border: Rgb,
    pub border_strong: Rgb,
    pub focus_ring: Rgb,
    pub chrome_icon: Rgb,
    pub scrollbar_thumb: Rgb,
    pub scrollbar_thumb_hover: Rgb,
    // Text & accent
    pub text_primary: Rgb,
    pub text_secondary: Rgb,
    pub text_muted: Rgb,
    pub text_inverse: Rgb,
    pub accent: Rgb,
    pub accent_fg: Rgb,
    pub link: Rgb,
    pub selected_bg: Rgb,
    pub selected_fg: Rgb,
    // Editor & gutter
    pub caret: Rgb,
    pub current_line: Rgb,
    pub gutter_bg: Rgb,
    pub gutter_fg: Rgb,
    pub gutter_active_fg: Rgb,
    // Status & diff
    pub added_bg: Rgb,
    pub added_fg: Rgb,
    pub removed_bg: Rgb,
    pub removed_fg: Rgb,
    pub warning_bg: Rgb,
    pub warning_fg: Rgb,
    pub success_fg: Rgb,
    pub error_bg: Rgb,
    pub error_fg: Rgb,
    // Markdown & code
    pub quote_border: Rgb,
    pub quote_text: Rgb,
    pub inline_code_bg: Rgb,
    pub code_block_bg: Rgb,
    pub table_header_bg: Rgb,
    pub table_border: Rgb,
    pub find_match_bg: Rgb,
    pub find_active_bg: Rgb,
    // Syntax highlighting
    pub syntax_keyword: Rgb,
    pub syntax_string: Rgb,
    pub syntax_comment: Rgb,
    pub syntax_number: Rgb,
    pub syntax_function: Rgb,
    pub syntax_type: Rgb,
    pub syntax_operator: Rgb,
    // Translucent overlay scrim
    pub scrim: Rgba,
}

/// Immutable resolved theme snapshot for one window frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct ResolvedTheme {
    pub id: ThemeId,
    pub appearance: AppearancePreference,
    pub contrast: ContrastPreference,
    pub dark: bool,
    pub high_contrast: bool,
    pub previewing: bool,
    pub generation: u64,
    pub tokens: &'static ThemeTokens,
}

/// Privacy-safe diagnostic event emitted on theme transitions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThemeEventKind {
    Preview,
    CancelPreview,
    Apply,
    Reset,
    SystemChange,
    PersistFailed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ThemeEvent {
    pub kind: ThemeEventKind,
    pub theme: ThemeId,
    pub appearance: AppearancePreference,
    pub contrast: ContrastPreference,
    pub dark: bool,
    pub high_contrast: bool,
    pub generation: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct HostAppearance {
    dark: bool,
    high_contrast: bool,
}

/// Per-window theme controller owning committed preference, transient preview,
/// OS accessibility inputs, and monotonic generation counter.
#[derive(Clone, Debug)]
pub struct ThemeState {
    store: ThemeStore,
    transient_preview: Option<ThemePreference>,
    // Rune lends the view immutable state. Only these window-local, non-persisted
    // observations use interior mutability; preference changes still require &mut self.
    host: Cell<HostAppearance>,
    snapshot: Cell<ResolvedTheme>,
}

impl Default for ThemeState {
    fn default() -> Self {
        Self::from_store(ThemeStore::default())
    }
}

impl ThemeState {
    pub fn load_user() -> Self {
        Self::from_store(ThemeStore::load_user())
    }

    pub fn load(path: PathBuf) -> Self {
        Self::from_store(ThemeStore::load(path))
    }

    pub fn from_store(store: ThemeStore) -> Self {
        let host = HostAppearance::default();
        let snapshot = store.current().resolve(host, false, 1);
        Self {
            store,
            transient_preview: None,
            host: Cell::new(host),
            snapshot: Cell::new(snapshot),
        }
    }

    pub fn committed(&self) -> ThemePreference {
        self.store.current()
    }

    pub fn effective_preference(&self) -> ThemePreference {
        self.transient_preview.unwrap_or_else(|| self.store.current())
    }

    pub fn is_previewing(&self) -> bool {
        self.transient_preview.is_some()
    }

    pub fn generation(&self) -> u64 {
        self.resolved().generation
    }

    pub fn is_dark(&self) -> bool {
        self.resolved().dark
    }

    pub fn is_high_contrast(&self) -> bool {
        self.resolved().high_contrast
    }

    /// Return the same immutable snapshot to every consumer until an effective change.
    pub fn resolved(&self) -> ResolvedTheme {
        self.snapshot.get()
    }

    fn advance(&self) {
        self.snapshot.set(self.effective_preference().resolve(
            self.host.get(), self.is_previewing(), self.generation() + 1,
        ));
    }

    /// Observe the host at the window root **before** any UI adapter reads the
    /// snapshot. Never persist OS inputs. Remember changes even when pinned so
    /// returning to System immediately selects the correct variant.
    pub fn observe_system(&self, dark: bool, high_contrast: bool) -> Option<ThemeEvent> {
        let host = HostAppearance { dark, high_contrast };
        if self.host.get() == host {
            return None;
        }
        self.host.set(host);
        let old = self.resolved();
        if old.appearance.resolve_dark(dark) == old.dark
            && old.contrast.resolve_high_contrast(high_contrast) == old.high_contrast
        {
            return None;
        }
        self.advance();
        Some(self.event(ThemeEventKind::SystemChange))
    }

    /// Enter or update an in-memory transient preview (latest-wins). Never touches disk.
    pub fn preview(&mut self, pref: ThemePreference) -> Option<ThemeEvent> {
        let before = self.effective_preference();
        let next = if pref == self.committed() {
            None
        } else {
            Some(pref)
        };
        if self.transient_preview == next && before == pref {
            return None;
        }
        self.transient_preview = next;
        self.advance();
        Some(self.event(if next.is_some() {
            ThemeEventKind::Preview
        } else {
            ThemeEventKind::CancelPreview
        }))
    }

    /// Cancel any active transient preview and restore the committed theme.
    pub fn cancel_preview(&mut self) -> Option<ThemeEvent> {
        self.transient_preview.take()?;
        self.advance();
        Some(self.event(ThemeEventKind::CancelPreview))
    }

    /// Commit and atomically persist a theme preference. Clears any transient preview.
    /// On persistence failure, the last saved preference on disk and in `committed()`
    /// is preserved and an error event + error value are returned.
    pub fn apply(&mut self, pref: ThemePreference) -> Result<Option<ThemeEvent>, (ThemePersistError, ThemeEvent)> {
        let had_preview = self.transient_preview.is_some();
        let prev_effective = self.effective_preference();
        if pref == self.committed() {
            if had_preview {
                self.transient_preview = None;
                self.advance();
                return Ok(Some(self.event(ThemeEventKind::Apply)));
            }
            return Ok(None);
        }
        match self.store.save(pref) {
            Ok(()) => {
                self.transient_preview = None;
                if prev_effective != pref || had_preview {
                    self.advance();
                }
                Ok(Some(self.event(ThemeEventKind::Apply)))
            }
            Err(err) => {
                self.transient_preview = None;
                if prev_effective != self.committed() {
                    self.advance();
                }
                let ev = self.event(ThemeEventKind::PersistFailed);
                Err((err, ev))
            }
        }
    }

    /// Reset theme preferences to defaults and persist.
    pub fn reset_to_default(&mut self) -> Result<Option<ThemeEvent>, (ThemePersistError, ThemeEvent)> {
        match self.apply(ThemePreference::default()) {
            Ok(Some(mut ev)) => {
                ev.kind = ThemeEventKind::Reset;
                Ok(Some(ev))
            }
            other => other,
        }
    }

    /// Non-persisting helper for test harnesses and scenes (sets Light/Dark in memory).
    pub fn set_ephemeral_dark(&mut self, dark: bool) {
        let mut pref = self.committed();
        pref.appearance = if dark {
            AppearancePreference::Dark
        } else {
            AppearancePreference::Light
        };
        self.transient_preview = None;
        self.store.set_in_memory(pref);
        self.advance();
    }

    fn event(&self, kind: ThemeEventKind) -> ThemeEvent {
        let r = self.resolved();
        ThemeEvent {
            kind,
            theme: r.id,
            appearance: r.appearance,
            contrast: r.contrast,
            dark: r.dark,
            high_contrast: r.high_contrast,
            generation: r.generation,
        }
    }
}

/// WCAG 2.1 relative luminance in `[0.0, 1.0]`.
pub fn relative_luminance(c: Rgb) -> f64 {
    fn channel(v: u8) -> f64 {
        let s = f64::from(v) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * channel(c.r) + 0.7152 * channel(c.g) + 0.0722 * channel(c.b)
}

/// WCAG 2.1 contrast ratio in `[1.0, 21.0]`.
pub fn contrast_ratio(a: Rgb, b: Rgb) -> f64 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let hi = la.max(lb);
    let lo = la.min(lb);
    (hi + 0.05) / (lo + 0.05)
}
