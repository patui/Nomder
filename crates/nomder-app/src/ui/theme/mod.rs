//! Unified semantic native theme snapshot and Rune Kit/tok adapters (#227).
//!
//! One immutable `WindowTheme` snapshot is resolved per window frame from
//! `State::theme` and Rune's live OS appearance/contrast signals. UI surfaces
//! consume semantic roles rather than theme IDs or ad-hoc color pairs.

pub(crate) mod settings;
pub(crate) mod material;
#[cfg(test)]
mod tests;

use crate::workspace::State;
use nomder_core::settings_pref;
use nomder_core::theme::{
    AppearancePreference, ContrastPreference, ResolvedTheme, Rgb, Rgba, ThemeEvent,
    ThemeEventKind, ThemeId, ThemePreference, ThemeTokens,
};
use rune::{Color, Cx, SystemContrast, tok};
use std::cell::Cell;
use rune_kit::{Kit, StateColors};

thread_local! {
    static FRAME_THEME: Cell<Option<ResolvedTheme>> = const { Cell::new(None) };
}

pub(super) fn is_neutral_standard(resolved: ResolvedTheme) -> bool {
    resolved.id == ThemeId::Neutral && !resolved.high_contrast
}

/// Marks kits whose generic controls follow an adapted (non-default) theme.
#[derive(Clone, Copy)]
struct AdaptedControlTheme(ResolvedTheme);

/// Controls that previously used Rune's light/dark tokens retain those exact
/// pixels under default Neutral and follow semantic tokens in every other theme.
pub(super) fn control_tok(resolved: ResolvedTheme) -> tok::Theme {
    if is_neutral_standard(resolved) {
        tok::theme(resolved.dark)
    } else {
        build_tok_theme(resolved.tokens, resolved.dark)
    }
}

pub(super) fn kit_control_tok(k: &Kit) -> tok::Theme {
    if k.forced.is_some() {
        return tok::Theme {
            bg: k.c.bg_base,
            card: k.c.surface_raised,
            text: k.c.text_base,
            hover: k.c.layer_02,
            press: k.c.layer_03,
            ..tok::theme(k.dark)
        };
    }
    k.ext_override::<AdaptedControlTheme>()
        .map(|t| control_tok(t.0))
        .unwrap_or_else(|| tok::theme(k.dark))
}

pub(super) fn outline_active_colors(resolved: ResolvedTheme) -> (Color, Color) {
    if is_neutral_standard(resolved) {
        if resolved.dark {
            (rgb(174, 198, 246), rgb(46, 56, 72))
        } else {
            (rgb(43, 83, 155), rgb(230, 236, 248))
        }
    } else {
        (color(resolved.tokens.selected_fg), color(resolved.tokens.selected_bg))
    }
}

pub(super) const THEME_PERSIST_FAILED: &str =
    "Could not save theme preferences. Keeping the last saved theme.";

pub(super) fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::srgb_u8(r, g, b)
}

pub(super) fn color(c: Rgb) -> Color {
    Color::srgb_u8(c.r, c.g, c.b)
}

pub(super) fn color_alpha(c: Rgba) -> Color {
    Color::srgb_u8(c.r, c.g, c.b).alpha(f32::from(c.a) / 255.0)
}

/// Semantic workspace chrome palette resolved from the active `ThemeTokens`.
#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub reading: Color,
    pub top: Color,
    pub sidebar: Color,
    pub divider: Color,
    pub chrome: Color,
    pub resolved: ResolvedTheme,
}

impl Palette {
    pub(super) fn from_resolved(resolved: ResolvedTheme) -> Self {
        let t = resolved.tokens;
        Self {
            reading: color(t.canvas),
            top: color(t.surface),
            sidebar: color(t.surface),
            divider: color(t.divider),
            chrome: color(t.chrome_icon),
            resolved,
        }
    }

    pub(super) fn of(s: &State) -> Self {
        Self::from_resolved(s.theme.resolved())
    }

    pub(super) fn tokens(&self) -> &'static ThemeTokens {
        self.resolved.tokens
    }
}

/// One resolved immutable theme snapshot per window frame.
pub(super) struct WindowTheme {
    pub resolved: ResolvedTheme,
    pub kit: Kit,
    pub tok: tok::Theme,
    pub palette: Palette,
}

impl WindowTheme {
    pub(super) fn for_window(s: &State, cx: &Cx<State>) -> Self {
        let sys_dark = cx.system_dark();
        let forced = cx.system_contrast();
        let sys_hc = cx.system_increased_contrast() || forced.is_some();
        // Install the host inputs before building any view. Chrome, Preview,
        // Settings and deferred commands now all read this window's same snapshot.
        if let Some(event) = s.theme.observe_system(sys_dark, sys_hc) {
            log_theme_event(event);
        }
        let resolved = s.theme.resolved();
        let apply_forced = forced.filter(|_| resolved.contrast == ContrastPreference::System);
        Self::from_resolved_with_motion(resolved, apply_forced, cx.system_reduced_motion())
    }

    pub(super) fn from_resolved(resolved: ResolvedTheme, forced: Option<SystemContrast>) -> Self {
        Self::from_resolved_with_motion(
            resolved,
            forced,
            crate::animated_images::reduced_motion(),
        )
    }

    pub(super) fn from_resolved_with_motion(
        resolved: ResolvedTheme,
        forced: Option<SystemContrast>,
        reduced_motion: bool,
    ) -> Self {
        FRAME_THEME.with(|cell| cell.set(Some(resolved)));
        let mut kit = build_kit(resolved.tokens, resolved.dark, resolved.high_contrast, forced);
        if !is_neutral_standard(resolved) {
            kit.set_ext(AdaptedControlTheme(resolved));
        }
        crate::ui::motion::MotionPolicy::for_reduced(reduced_motion).apply_to_kit(&mut kit);
        let tok = build_tok_theme(resolved.tokens, resolved.dark);
        let mut palette = Palette::from_resolved(resolved);
        if let Some(sc) = forced {
            palette.reading = sc.window;
            palette.top = sc.window;
            palette.sidebar = sc.window;
            palette.divider = sc.text;
            palette.chrome = sc.text;
        }
        Self {
            resolved,
            kit,
            tok,
            palette,
        }
    }
}

/// Build a `rune_kit::Kit` from resolved semantic tokens, keeping Rune's neutral
/// typography, radii, elevation, and motion while mapping all color roles atomically.
pub(super) fn build_kit(
    t: &ThemeTokens,
    dark: bool,
    high_contrast: bool,
    forced: Option<SystemContrast>,
) -> Kit {
    let mut k = Kit::neutral(dark);
    if let Some(sc) = forced {
        k.forced = Some(sc.highlight);
        k.c.page = sc.window;
        k.c.bg_base = sc.window;
        k.c.bg_deep = sc.window;
        k.c.layer_01 = sc.window;
        k.c.layer_02 = sc.button;
        k.c.layer_03 = sc.button;
        k.c.layer_04 = sc.highlight;
        k.c.bg_button_neutral = sc.button;
        k.c.bg_accent = sc.highlight;
        k.c.text_base = sc.text;
        k.c.text_muted = sc.text;
        k.c.text_faint = sc.disabled;
        k.c.text_accent = sc.link;
        k.c.text_strong = sc.text;
        k.c.text_weak = sc.text;
        k.c.icon_base = sc.text;
        k.c.icon_muted = sc.text;
        k.c.icon_accent = sc.highlight;
        k.c.border_muted = sc.text;
        k.c.border_base = sc.text;
        k.c.border_strong = sc.text;
        k.c.border_focus = sc.highlight;
        k.c.border_active = sc.highlight;
        k.c.surface_base = sc.button;
        k.c.surface_weak = sc.window;
        k.c.surface_raised = sc.button;
        k.c.surface_raised_base = sc.button;
        k.c.std_border = sc.text;
        k.c.std_text = sc.text;
        k.c.std_icon = sc.text;
        k.c.std_icon_strong = sc.text;
        return k;
    }

    let canvas = color(t.canvas);
    let surface = color(t.surface);
    let secondary = color(t.surface_secondary);
    let hover = color(t.surface_hover);
    let pressed = color(t.surface_pressed);
    let text_primary = color(t.text_primary);
    let text_secondary = color(t.text_secondary);
    let text_muted = color(t.text_muted);
    let text_inverse = color(t.text_inverse);
    let accent = color(t.accent);
    let accent_fg = color(t.accent_fg);
    let border = color(t.border);
    let border_strong = color(t.border_strong);
    let divider = color(t.divider);
    let focus = color(t.focus_ring);
    let chrome = color(t.chrome_icon);

    k.c.page = surface;
    k.c.bg_base = canvas;
    k.c.bg_deep = surface;
    k.c.layer_01 = surface;
    k.c.layer_02 = secondary;
    k.c.layer_03 = hover;
    k.c.layer_04 = pressed;
    k.c.bg_inverse = text_primary;
    k.c.bg_contrast = text_primary;
    k.c.bg_button_neutral = secondary;
    k.c.bg_icon_button_contrast = text_primary;
    k.c.bg_accent = accent;
    k.c.submit_fg = accent_fg;
    k.c.submit_icon = accent_fg;

    k.c.text_base = text_primary;
    k.c.text_muted = text_muted;
    k.c.text_faint = text_secondary;
    k.c.text_inverse = text_inverse;
    k.c.text_contrast = text_inverse;
    k.c.text_accent = color(t.link);

    k.c.icon_base = text_primary;
    k.c.icon_muted = chrome;
    k.c.icon_faint = text_muted;
    k.c.icon_inverse = text_inverse;
    k.c.icon_contrast = text_inverse;
    k.c.icon_accent = accent;

    k.c.border_muted = divider;
    k.c.border_base = if high_contrast { border_strong } else { border };
    k.c.border_strong = border_strong;
    k.c.border_focus = focus;

    k.c.hover = hover;
    k.c.pressed = pressed;
    k.c.scrim = color_alpha(t.scrim);

    k.c.success = StateColors {
        bg: color(t.added_bg),
        fg: color(t.added_fg),
        border: color(t.added_fg),
        icon: color(t.success_fg),
    };
    k.c.warning = StateColors {
        bg: color(t.warning_bg),
        fg: color(t.warning_fg),
        border: color(t.warning_fg),
        icon: color(t.warning_fg),
    };
    k.c.danger = StateColors {
        bg: color(t.error_bg),
        fg: color(t.error_fg),
        border: color(t.error_fg),
        icon: color(t.error_fg),
    };
    k.c.info = StateColors {
        bg: color(t.selected_bg),
        fg: color(t.selected_fg),
        border: accent,
        icon: accent,
    };

    k.c.surface_base = secondary;
    k.c.surface_weak = surface;
    k.c.surface_hover = hover;
    k.c.surface_raised = color(t.surface_overlay);
    k.c.surface_raised_base = color(t.surface_overlay);
    k.c.surface_raised_hover = hover;
    k.c.surface_float = text_primary;
    k.c.surface_disabled = secondary;
    k.c.border_weak = divider;
    k.c.border_hover = border_strong;
    k.c.border_active = focus;
    k.c.border_disabled = divider;
    k.c.text_strong = text_primary;
    k.c.text_weak = text_secondary;
    k.c.text_invert_strong = text_inverse;
    k.c.icon_weaker = text_muted;
    k.c.std_border = if high_contrast { border_strong } else { border };
    k.c.std_icon = chrome;
    k.c.std_icon_invert = text_inverse;
    k.c.std_icon_strong = text_primary;
    k.c.std_text = text_primary;

    k.roles.meta = Some(text_muted);
    k.roles.link = Some(color(t.link));
    k.roles.code = Some(text_primary);
    k.roles.added = Some(color(t.added_fg));
    k.roles.removed = Some(color(t.removed_fg));
    k.roles.error = Some(color(t.error_fg));
    k
}

/// Build a `rune::tok::Theme` adapted from resolved semantic tokens.
pub(super) fn build_tok_theme(t: &ThemeTokens, dark: bool) -> tok::Theme {
    let base = tok::theme(dark);
    tok::Theme {
        bg: color(t.surface),
        card: color(t.surface_overlay),
        card_border: color(t.border),
        text: color(t.text_primary),
        text_secondary: color(t.text_secondary),
        separator: color(t.divider),
        control_track: color(t.surface_secondary),
        control_off: color(t.border),
        indicator: color(t.accent),
        hover: color(t.surface_hover),
        press: color(t.surface_pressed),
        ..base
    }
}

/// Returns the active frame's semantic `tok::Theme` when its polarity matches `dark`,
/// falling back to Rune's neutral theme only outside a rendered window frame.
pub(super) fn current_tok(dark: bool) -> tok::Theme {
    FRAME_THEME
        .with(Cell::get)
        .filter(|r| r.dark == dark)
        .map(control_tok)
        .unwrap_or_else(|| tok::theme(dark))
}

/// Convenience helper for sub-views that do not receive `WindowTheme` directly.
pub(super) fn tok_for(s: &State) -> tok::Theme {
    let r = s.theme.resolved();
    build_tok_theme(r.tokens, r.dark)
}

/// Convenience helper for sub-views that need a `Kit` outside `view()`.
pub(super) fn kit_for(s: &State) -> Kit {
    let r = s.theme.resolved();
    build_kit(r.tokens, r.dark, r.high_contrast, None)
}

pub(super) fn swatch_colors(id: ThemeId, dark: bool, high_contrast: bool) -> (Color, Color, Color) {
    let t = nomder_core::theme::generated::lookup(id, dark, high_contrast);
    (color(t.canvas), color(t.surface), color(t.accent))
}

fn log_theme_event(ev: ThemeEvent) {
    let (level, event) = match ev.kind {
        ThemeEventKind::Preview => (crate::app_log::Level::Info, "theme_preview"),
        ThemeEventKind::CancelPreview => (crate::app_log::Level::Info, "theme_cancel_preview"),
        ThemeEventKind::Apply => (crate::app_log::Level::Info, "theme_apply"),
        ThemeEventKind::Reset => (crate::app_log::Level::Info, "theme_reset"),
        ThemeEventKind::SystemChange => (crate::app_log::Level::Info, "theme_system_change"),
        ThemeEventKind::PersistFailed => (crate::app_log::Level::Warn, "theme_persist_failed"),
    };
    crate::app_log::app_log!(
        level,
        "theme",
        event,
        "theme" => crate::app_log::Value::Code(ev.theme.id()),
        "appearance" => crate::app_log::Value::Code(ev.appearance.id()),
        "contrast" => crate::app_log::Value::Code(ev.contrast.id()),
        "dark" => crate::app_log::Value::Flag(ev.dark),
        "high_contrast" => crate::app_log::Value::Flag(ev.high_contrast),
        "generation" => crate::app_log::Value::Count(ev.generation),
    );
    // Shared #191 Phase A persist vocabulary alongside theme-specific events.
    if let Some(result) = settings_pref::theme_command_result(&ev) {
        crate::app_log::app_log!(
            level,
            "settings_pref",
            "persist",
            "domain" => crate::app_log::Value::Code(result.domain.id()),
            "outcome" => crate::app_log::Value::Code(result.outcome.code()),
            "version" => crate::app_log::Value::Count(result.domain_version),
        );
    }
}

impl State {
    pub(crate) fn is_dark(&self) -> bool {
        self.theme.is_dark()
    }

    pub(crate) fn set_dark(&mut self, dark: bool) {
        self.theme.set_ephemeral_dark(dark);
    }

    pub(crate) fn theme_tokens(&self) -> &'static ThemeTokens {
        self.theme.resolved().tokens
    }

    pub(crate) fn preview_theme(&mut self, pref: ThemePreference) {
        if let Some(ev) = self.theme.preview(pref) {
            log_theme_event(ev);
        }
    }

    pub(crate) fn cancel_theme_preview(&mut self) {
        if let Some(ev) = self.theme.cancel_preview() {
            log_theme_event(ev);
        }
    }

    pub(crate) fn apply_theme(&mut self, pref: ThemePreference) {
        match self.theme.apply(pref) {
            Ok(Some(ev)) => {
                if self.status == THEME_PERSIST_FAILED {
                    self.status.clear();
                }
                log_theme_event(ev);
            }
            Ok(None) => {}
            Err((_, ev)) => {
                self.status = THEME_PERSIST_FAILED.into();
                log_theme_event(ev);
            }
        }
    }

    pub(crate) fn apply_appearance(&mut self, appearance: AppearancePreference) {
        let mut pref = self.theme.committed();
        pref.appearance = appearance;
        self.apply_theme(pref);
    }

    pub(crate) fn apply_contrast(&mut self, contrast: ContrastPreference) {
        let mut pref = self.theme.committed();
        pref.contrast = contrast;
        self.apply_theme(pref);
    }

    pub(crate) fn apply_theme_id(&mut self, id: ThemeId) {
        let mut pref = self.theme.committed();
        pref.theme = id;
        self.apply_theme(pref);
    }

    pub(crate) fn reset_theme(&mut self) {
        match self.theme.reset_to_default() {
            Ok(Some(ev)) => {
                if self.status == THEME_PERSIST_FAILED {
                    self.status.clear();
                }
                log_theme_event(ev);
            }
            Ok(None) => {}
            Err((_, ev)) => {
                self.status = THEME_PERSIST_FAILED.into();
                log_theme_event(ev);
            }
        }
    }
}
