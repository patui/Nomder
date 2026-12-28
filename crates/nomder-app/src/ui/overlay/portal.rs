//! Named same-window overlay portal hosts (`MODALS`, `POPOVERS`, `TOOLTIPS`) bound to
//! Rune's `EscapeBand` dismissal precedence (#200).
//!
//! Each host layer is a transparent, role-less, click-through full-window pinned container
//! mounted above base content so inline `.portal(...)` overlays escape scroll/overflow clips
//! while keeping their logical owner context, modal membership, and `EscapeBand` order:
//! `TOOLTIP (300) > POPOVER (200) > MODAL (100)`.

use rune::{El, EscapeBand, OverlayTarget, el};
use std::sync::atomic::{AtomicU64, Ordering};

/// Host layer for modal dialogs and full-window viewer overlays (`EscapeBand::MODAL`).
pub(crate) const MODALS: OverlayTarget = OverlayTarget::new("nomder-modals");
/// Host layer for popovers, dropdown menus, and comboboxes (`EscapeBand::POPOVER`).
pub(crate) const POPOVERS: OverlayTarget = OverlayTarget::new("nomder-popovers");
/// Host layer for tooltips and transient non-blocking toasts (`EscapeBand::TOOLTIP`).
pub(crate) const TOOLTIPS: OverlayTarget = OverlayTarget::new("nomder-tooltips");

static PORTAL_MOUNTS: AtomicU64 = AtomicU64::new(0);

/// Privacy-safe bounded diagnostic counters for overlay portal mounts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PortalCounters {
    pub(crate) host_mounts: u64,
}

#[allow(dead_code)]
pub(crate) fn counters() -> PortalCounters {
    PortalCounters {
        host_mounts: PORTAL_MOUNTS.load(Ordering::Relaxed),
    }
}

fn host_layer(key: &'static str, target: OverlayTarget, band: EscapeBand) -> El {
    el().key(key)
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .overlay_target(target)
        .escape_band(band)
}

/// Builds the three transparent, role-less, click-through portal host layers in stacking
/// order (`MODALS` -> `POPOVERS` -> `TOOLTIPS`).
pub(crate) fn host_layers() -> [El; 3] {
    PORTAL_MOUNTS.fetch_add(1, Ordering::Relaxed);
    [
        host_layer("overlay-host-modals", MODALS, EscapeBand::MODAL),
        host_layer("overlay-host-popovers", POPOVERS, EscapeBand::POPOVER),
        host_layer("overlay-host-tooltips", TOOLTIPS, EscapeBand::TOOLTIP),
    ]
}

/// Mounts `base` with explicit `overlays` followed by the standardized portal host layers.
pub(crate) fn mount_root(base: El, mut overlays: Vec<El>) -> El {
    overlays.extend(host_layers());
    rune_kit::root(base, overlays)
}
