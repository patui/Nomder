//! Standardized `DialogSize` presets and viewport-clamped dialog construction (#200).
//!
//! Enforced by `scripts/architecture_guardrails.py` (`dialog-size` rule): production UI
//! code should pick a `DialogSize` preset rather than hardcoding raw `>= 380` dialog widths.

use rune_kit::Dialog;

/// Minimum outer margin kept between a dialog panel and the window edge.
pub(crate) const LAYER_MARGIN: f32 = 16.0;
/// Floor width when clamping to ultra-narrow viewports so dialog headers remain usable.
const MIN_CLAMPED_WIDTH: f32 = 240.0;
/// Floor height for fixed-height presets on very short viewports.
const MIN_CLAMPED_HEIGHT: f32 = 200.0;

/// Canonical Nomder dialog dimensions inspired by OpenCode's `DialogSize` presets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum DialogSize {
    /// Progress or minimal confirmation dialogs (380px, fit height).
    Compact,
    /// Short form and confirmation dialogs: create, import, trash, delete (420px, fit height).
    Small,
    /// Standard form dialogs: InsertLink, InsertImage, EditImage (480px, fit or 368px).
    Normal,
    /// Tall list/picker dialogs (480×600).
    Tall,
    /// Multi-line rich draft dialogs: MathDraft (520px, fit height).
    Medium,
    /// Wide rich draft dialogs: MermaidDraft (600px, fit height).
    Wide,
    /// Large multi-pane or rich preview dialogs (680×600).
    Large,
    /// Extra-large dialogs (880×680).
    XLarge,
    /// Full-viewport dialogs inset by `LAYER_MARGIN`.
    Fullscreen,
}

impl DialogSize {
    /// Nominal width in window points before viewport clamping.
    pub(crate) const fn nominal_width(self) -> f32 {
        match self {
            Self::Compact => 380.0,
            Self::Small => 420.0,
            Self::Normal | Self::Tall => 480.0,
            Self::Medium => 520.0,
            Self::Wide => 600.0,
            Self::Large => 680.0,
            Self::XLarge => 880.0,
            Self::Fullscreen => 1200.0,
        }
    }

    /// Optional nominal fixed height in window points; `None` means content-fit height.
    pub(crate) const fn nominal_height(self) -> Option<f32> {
        match self {
            Self::Compact | Self::Small | Self::Normal | Self::Medium | Self::Wide => None,
            Self::Tall | Self::Large => Some(600.0),
            Self::XLarge => Some(680.0),
            Self::Fullscreen => Some(800.0),
        }
    }

    /// Clamps this preset's dimensions to `viewport = [width, height]` while preserving
    /// `LAYER_MARGIN` on every side and never returning non-finite or negative values.
    pub(crate) fn clamped(self, viewport: [f32; 2]) -> (f32, Option<f32>) {
        let vw = if viewport[0].is_finite() && viewport[0] > 0.0 {
            viewport[0]
        } else {
            self.nominal_width() + LAYER_MARGIN * 2.0
        };
        let vh = if viewport[1].is_finite() && viewport[1] > 0.0 {
            viewport[1]
        } else {
            self.nominal_height().unwrap_or(600.0) + LAYER_MARGIN * 2.0
        };
        let avail_w = (vw - LAYER_MARGIN * 2.0).max(1.0);
        let avail_h = (vh - LAYER_MARGIN * 2.0).max(1.0);
        let width = match self {
            Self::Fullscreen => avail_w,
            _ => self.nominal_width().min(avail_w.max(MIN_CLAMPED_WIDTH.min(avail_w))),
        };
        let height = match self {
            Self::Fullscreen => Some(avail_h),
            _ => self
                .nominal_height()
                .map(|h| h.min(avail_h.max(MIN_CLAMPED_HEIGHT.min(avail_h)))),
        };
        (width, height)
    }

    /// Applies this preset's width, height/fit policy, and `LAYER_MARGIN` to a `Dialog`.
    pub(crate) fn apply(self, dialog: Dialog, viewport: Option<[f32; 2]>) -> Dialog {
        let (w, h) = match viewport {
            Some(vp) => self.clamped(vp),
            None => (self.nominal_width(), self.nominal_height()),
        };
        let dialog = dialog.width(w).layer_margin(LAYER_MARGIN);
        match h {
            Some(fixed) => dialog.height(fixed),
            None => dialog.fit(),
        }
    }
}

/// Constructs a `rune_kit::Dialog` pre-configured with a standardized `DialogSize` preset.
pub(crate) fn dialog(
    key: impl Into<String>,
    title: impl Into<String>,
    size: DialogSize,
) -> Dialog {
    size.apply(Dialog::new(key, title), None)
}
