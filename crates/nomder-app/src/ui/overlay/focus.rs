//! Pointer vs keyboard focus-ring hygiene (#200).
//!
//! Rune paints focus rings only while `focus_visible` is active (keyboard navigation such as
//! Tab / arrow keys), suppressing spurious focus rings after pointer clicks. This module
//! centralizes Nomder's window-level and control-level focus-ring tokens using `rune_kit::Kit`.

use crate::workspace::State;
use rune::{Cx, El};
use rune_kit::Kit;

/// Standard keyboard focus ring stroke width in window points.
pub(crate) const RING_WIDTH: f32 = 2.0;
/// Standard keyboard focus ring outward offset in window points.
pub(crate) const RING_OFFSET: f32 = 1.0;

/// Configures the window's default keyboard-only (`:focus-visible`) focus ring from `Kit`.
pub(crate) fn configure_window(cx: &mut Cx<State>, k: &Kit) {
    cx.focus_ring(RING_WIDTH, RING_OFFSET, k.c.border_focus);
}

/// Applies the standardized keyboard-only focus ring to an interactive control.
pub(crate) fn apply_ring(el: El, k: &Kit) -> El {
    k.focus_ring(el, RING_WIDTH, RING_OFFSET)
}
