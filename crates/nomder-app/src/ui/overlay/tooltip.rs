//! Shared tooltip and help-look policy (#200).
//!
//! Configures Rune's native `HelpLook` consistently across workspace, history, and settings
//! views, and formats concise link/shortcut hints for toolbar buttons and code-block actions.

use crate::workspace::State;
use rune::{Cx, HelpLook};

/// Maximum tooltip width in window points (matches Nomder's reading-measure ergonomics).
pub(crate) const MAX_TOOLTIP_WIDTH: f32 = 720.0;

/// Configures window-level tooltip appearance for light/dark themes.
pub(crate) fn configure_help_look(cx: &mut Cx<State>, dark: bool) {
    cx.help_look(
        HelpLook::system(dark)
            .max_width(Some(MAX_TOOLTIP_WIDTH))
            .padding(10.0, 6.0),
    );
}

/// Formats a concise tooltip combining a label and optional keyboard shortcut.
#[allow(dead_code)]
pub(crate) fn format_hint(label: &str, shortcut: Option<&str>) -> String {
    match shortcut.filter(|s| !s.trim().is_empty()) {
        Some(sc) => format!("{label} ({sc})"),
        None => label.to_owned(),
    }
}
