//! Unified native UI motion tokens, reduced-motion policy, and Rune helpers (#190).
//!
//! Reuses pinned Rune (`Spring`, `Anim`, `Curve`, `Easing`, `Transition`, `Tx::motion`,
//! `Tx::color_motion`) and Rune Kit (`Kit::motion`) primitives directly instead of building
//! a parallel animation engine. All tokens are restrained, zero-bounce, interruptible
//! (latest-wins), immediately responsive to input, and snap to zero duration under OS
//! reduced motion.

pub(crate) mod tracker;

#[cfg(test)]
mod tests;

use crate::workspace::State;
use rune::{Anim, Curve, Easing, El, Spring, Transition, Tx};
use rune_kit::Kit;

pub(crate) use tracker::{TransitionKind, register_slots};

/// Controls, tab selection indicators, and micro state changes (160 ms, zero bounce).
pub(crate) const CONTROL_DURATION_SECS: f32 = 0.16;
/// Nonmodal popovers, toasts, and modal dialogs (150 ms, zero bounce).
pub(crate) const OVERLAY_DURATION_SECS: f32 = 0.15;
/// Files and Outline sidebar collapse/expand disclosures (200 ms, zero bounce).
pub(crate) const DISCLOSURE_DURATION_SECS: f32 = 0.20;
/// Transient semantic theme color cross-fade (220 ms, zero bounce).
pub(crate) const THEME_DURATION_SECS: f32 = 0.22;
/// Pointer hover exit fade (instant enter, 100 ms ease-out exit).
pub(crate) const HOVER_EXIT_SECS: f32 = 0.10;
/// Pointer press release curve (instant down, 120 ms ease-out release).
pub(crate) const PRESS_UP_SECS: f32 = 0.12;
/// Tooltip fade-in / fade-out durations and subtle entry scale.
pub(crate) const TOOLTIP_ENTER_SECS: f64 = 0.11;
pub(crate) const TOOLTIP_EXIT_SECS: f64 = 0.08;
pub(crate) const TOOLTIP_SCALE: f32 = 0.98;

/// Resolved per-frame motion tokens honoring the active reduced-motion preference.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MotionPolicy {
    pub(crate) reduced: bool,
    pub(crate) control: Spring,
    pub(crate) overlay: Spring,
    pub(crate) disclosure: Spring,
    pub(crate) theme: Spring,
    pub(crate) hover: (Anim, Anim),
    pub(crate) press: (Anim, Anim),
}

impl MotionPolicy {
    /// Resolves the shared restrained motion tokens for `reduced`.
    pub(crate) fn for_reduced(reduced: bool) -> Self {
        if reduced {
            Self {
                reduced: true,
                control: Spring::NONE,
                overlay: Spring::NONE,
                disclosure: Spring::NONE,
                theme: Spring::NONE,
                hover: (Anim::INSTANT, Anim::INSTANT),
                press: (Anim::INSTANT, Anim::INSTANT),
            }
        } else {
            Self {
                reduced: false,
                control: Spring::new(CONTROL_DURATION_SECS, 0.0),
                overlay: Spring::new(OVERLAY_DURATION_SECS, 0.0),
                disclosure: Spring::new(DISCLOSURE_DURATION_SECS, 0.0),
                theme: Spring::new(THEME_DURATION_SECS, 0.0),
                hover: (Anim::INSTANT, Curve::tween(HOVER_EXIT_SECS, Easing::EASE_OUT).into()),
                press: (Anim::INSTANT, Curve::tween(PRESS_UP_SECS, Easing::EASE_OUT).into()),
            }
        }
    }

    /// Resolves the current window policy from the mirrored OS reduced-motion preference.
    pub(crate) fn current() -> Self {
        Self::for_reduced(crate::animated_images::reduced_motion())
    }

    /// Applies the unified motion tokens to a `rune_kit::Kit` so every Rune Kit dialog,
    /// menu, popover, split pane, and control shares the exact same restrained springs.
    pub(crate) fn apply_to_kit(self, kit: &mut Kit) {
        kit.motion.control = self.control;
        kit.motion.overlay = self.overlay;
        kit.motion.disclosure = self.disclosure;
        kit.motion = kit
            .motion
            .hover_motion(self.hover.0, self.hover.1)
            .press_motion(self.press.0, self.press.1);
    }

    /// Applies the unified hover motion curve to a window root so custom buttons, tabs,
    /// and chrome icons inherit consistent hover timing without per-element boilerplate.
    pub(crate) fn apply_root(self, el: El) -> El {
        el.hover_motion_within(self.hover.0, self.hover.1)
    }

    /// Attaches unified pointer press feedback to a button or interactive chrome control.
    pub(crate) fn press_feedback(self, el: El) -> El {
        el.press_motion(self.press.0, self.press.1)
    }

    /// Subtle presence transition for Files and Outline sidebars (immediate under reduced motion).
    pub(crate) fn sidebar_transition(self) -> Transition {
        if self.reduced {
            Transition::none()
        } else {
            Transition::opacity()
        }
    }

    /// Gentle entry/exit transition for non-blocking toast notifications.
    pub(crate) fn toast_transition(self) -> Transition {
        if self.reduced {
            Transition::none()
        } else {
            Transition::opacity().combined(Transition::offset(0.0, 6.0))
        }
    }

    /// Subtle opacity transition for nonmodal inline banners (Find, Rename, Snapshot, Pending Close).
    pub(crate) fn panel_transition(self) -> Transition {
        if self.reduced {
            Transition::none()
        } else {
            Transition::opacity()
        }
    }

    /// Tooltip `HelpLook::fade` parameters `(enter_secs, exit_secs, scale)`.
    pub(crate) fn help_look_fade(self) -> (f64, f64, f32) {
        if self.reduced {
            (0.0, 0.0, 1.0)
        } else {
            (TOOLTIP_ENTER_SECS, TOOLTIP_EXIT_SECS, TOOLTIP_SCALE)
        }
    }

    /// Nominal duration in milliseconds for a given transition kind.
    pub(crate) fn duration_ms(self, kind: TransitionKind) -> u64 {
        if self.reduced {
            return 0;
        }
        let secs = match kind {
            TransitionKind::FilesSidebar | TransitionKind::OutlineSidebar => self.disclosure.duration,
            TransitionKind::TabSwitch => self.control.duration,
            TransitionKind::ThemeSwitch => self.theme.duration,
            TransitionKind::OverlayToast
            | TransitionKind::OverlayModal
            | TransitionKind::OverlayPopover => self.overlay.duration,
        };
        if secs.is_finite() && secs > 0.0 {
            (secs * 1000.0).round() as u64
        } else {
            0
        }
    }
}

/// Attaches the unified press feedback curve for the current reduced-motion policy.
pub(crate) fn press_feedback(el: El) -> El {
    MotionPolicy::current().press_feedback(el)
}

/// Starts an interruptible sidebar disclosure transition on `tx` and logs privacy-safe telemetry.
pub(crate) fn begin_sidebar_transition(s: &mut State, tx: &mut Tx, kind: TransitionKind) {
    let policy = MotionPolicy::current();
    if !policy.reduced {
        tx.motion(policy.disclosure);
    }
    let duration_ms = policy.duration_ms(kind);
    let now = tx.clock();
    s.motion_tracker_mut()
        .begin(kind, duration_ms, policy.reduced, now);
}

/// Starts a restrained tab-switch color transition on `tx` and logs privacy-safe telemetry.
pub(crate) fn begin_tab_transition(s: &mut State, tx: &mut Tx) {
    let policy = MotionPolicy::current();
    if !policy.reduced {
        tx.color_motion(policy.control);
    }
    let duration_ms = policy.duration_ms(TransitionKind::TabSwitch);
    let now = tx.clock();
    s.motion_tracker_mut()
        .begin(TransitionKind::TabSwitch, duration_ms, policy.reduced, now);
}

/// Starts a native Rune GPU color cross-fade on `tx` for semantic theme switching (latest-wins,
/// zero editor remount, zero input blocking, immediate under reduced motion).
pub(crate) fn begin_theme_transition(s: &mut State, tx: &mut Tx) {
    let policy = MotionPolicy::current();
    if !policy.reduced {
        tx.color_motion(policy.theme);
    }
    let duration_ms = policy.duration_ms(TransitionKind::ThemeSwitch);
    let now = tx.clock();
    s.motion_tracker_mut()
        .begin(TransitionKind::ThemeSwitch, duration_ms, policy.reduced, now);
}

/// Records an overlay transition (toast, modal, or popover) without delaying input or focus.
pub(crate) fn record_overlay_transition(s: &mut State, kind: TransitionKind, now: f64) {
    let policy = MotionPolicy::current();
    let duration_ms = policy.duration_ms(kind);
    s.motion_tracker_mut()
        .begin(kind, duration_ms, policy.reduced, now);
}
