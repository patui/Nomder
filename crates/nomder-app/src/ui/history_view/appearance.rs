//! Paint every History label explicitly; Rune's generic text defaults to white.
//! Consumes the resolved semantic `Kit` tokens so History follows the active theme.
use rune::{Color, TextStyle};
use rune_kit::Kit;

#[derive(Clone, Copy)]
pub(super) struct Ink {
    pub text: Color, pub secondary: Color, pub caption: Color, pub accent: Color,
    pub surface: Color, pub subtle: Color, pub line: Color, pub selected: Color,
    pub saved: Color, pub removed: Color,
}

impl Ink {
    pub(super) fn of(k: &Kit) -> Self {
        if let Some(high) = k.forced {
            return Self {
                text: k.c.text_base, secondary: k.c.text_base, caption: k.c.text_base,
                accent: high, surface: k.c.bg_base, subtle: k.c.bg_base, line: k.c.text_base,
                selected: k.c.bg_base, saved: k.c.text_base, removed: k.c.text_base,
            };
        }
        Self {
            text: k.c.text_base,
            secondary: k.c.text_faint,
            caption: k.c.text_muted,
            accent: k.c.text_accent,
            surface: k.c.bg_base,
            subtle: k.c.layer_01,
            line: k.c.border_muted,
            selected: k.c.info.bg,
            saved: k.c.success.fg,
            removed: k.c.danger.fg,
        }
    }
}

/// Respect Rune's UI text scaling and system sans font.
pub(super) fn face(k: &Kit, size: f32, weight: f32, height: f32) -> TextStyle {
    TextStyle::new(k.text_size(size), weight).lh(k.text_size(height))
}
