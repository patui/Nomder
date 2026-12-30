//! Narrow-window adaptive layout (#206): explicit Wide/Narrow mode, exclusive
//! Files/Outline drawers, Escape dismissal, and privacy-safe transition logs.
//!
//! Wide-window control positions are unchanged. At narrow widths the permanent
//! Files sidebar and inline Outline column are suppressed; toggles open drawers
//! instead. Document residency, active tab, selection, reading anchor, and Undo
//! are not owned by this module and are left untouched across resizes.

mod machine;

#[cfg(test)]
mod tests;

use crate::state_slots::{Slot, StateSlots};
use crate::workspace::State;
use std::sync::atomic::{AtomicU32, Ordering};
use machine::{
    CloseReason, DrawerKind, LayoutMode, NarrowEffect, NarrowEvent, NarrowLayout, ResizeBucket,
};
use rune::{Color, Cursor, El, Tx, col, el, row, text};
use rune_kit::Kit;

pub(crate) use machine::{ENTER_NARROW, EXIT_WIDE};

use super::{TITLEBAR_HEIGHT, files, outline, theme::Palette};

static NARROW: Slot<NarrowLayout> = Slot::new();

pub(crate) fn register_slots(slots: &mut StateSlots) {
    slots.register(&NARROW, NarrowLayout::default());
}

/// Width observed from the read-only view; flushed into the layout slot on poll/placement.
static NOTED_WIDTH_BITS: AtomicU32 = AtomicU32::new(0);
static HAS_NOTED_WIDTH: AtomicU32 = AtomicU32::new(0);

/// Record the window width seen while building the view (read-only State).
pub(crate) fn note_width(width: f32) {
    let bits = if width.is_finite() && width > 0.0 {
        width.to_bits()
    } else {
        0
    };
    NOTED_WIDTH_BITS.store(bits, Ordering::Relaxed);
    HAS_NOTED_WIDTH.store(1, Ordering::Relaxed);
}

/// Commit any width noted by the view into the layout state machine.
pub(crate) fn flush_noted_width(s: &mut State) -> bool {
    if HAS_NOTED_WIDTH.swap(0, Ordering::Relaxed) == 0 {
        return false;
    }
    let bits = NOTED_WIDTH_BITS.load(Ordering::Relaxed);
    let width = f32::from_bits(bits);
    dispatch(s, NarrowEvent::Measured { width }, None)
}


impl State {
    pub(crate) fn narrow(&self) -> NarrowLayout {
        *self.slots.get(&NARROW)
    }

    fn narrow_mut(&mut self) -> &mut NarrowLayout {
        self.slots.get_mut(&NARROW)
    }
}

fn apply_effects(s: &mut State, effects: &[NarrowEffect], tx: Option<&mut Tx>) {
    let mut focus_return = None;
    for effect in effects {
        match *effect {
            NarrowEffect::ModeCrossed { from, to, bucket } => {
                crate::app_log::app_log!(
                    crate::app_log::Level::Info,
                    "layout",
                    "layout_mode_changed",
                    "from" => crate::app_log::Value::Code(from.as_code()),
                    "to" => crate::app_log::Value::Code(to.as_code()),
                    "bucket" => crate::app_log::Value::Code(bucket.as_code())
                );
            }
            NarrowEffect::DrawerChanged { kind, open, reason } => {
                crate::app_log::app_log!(
                    crate::app_log::Level::Info,
                    "layout",
                    "layout_drawer_changed",
                    "drawer" => crate::app_log::Value::Code(kind.as_code()),
                    "open" => crate::app_log::Value::Flag(open),
                    "reason" => crate::app_log::Value::Code(reason.as_code())
                );
                match (kind, open) {
                    (DrawerKind::Files, true) => s.set_workspace_visible(true),
                    (DrawerKind::Files, false)
                        if !matches!(reason, CloseReason::ModeExit | CloseReason::Exclusive) =>
                    {
                        s.set_workspace_visible(false);
                    }
                    (DrawerKind::Outline, true) => {
                        if outline::available(s) {
                            s.outline = true;
                        }
                    }
                    (DrawerKind::Outline, false)
                        if !matches!(reason, CloseReason::ModeExit | CloseReason::Exclusive) =>
                    {
                        s.outline = false;
                    }
                    _ => {}
                }
            }
            NarrowEffect::FocusReturn(key) => focus_return = Some(key),
        }
    }
    if let (Some(tx), Some(key)) = (tx, focus_return) {
        tx.focus(key, true);
    }
}

fn dispatch(s: &mut State, event: NarrowEvent, tx: Option<&mut Tx>) -> bool {
    let current = s.narrow();
    let (next, effects) = current.step(event);
    if next == current && effects.is_empty() {
        return false;
    }
    *s.narrow_mut() = next;
    apply_effects(s, &effects, tx);
    !effects.is_empty() || next != current
}

/// Observe the current window width and update Wide/Narrow mode.
pub(crate) fn sync_width(s: &mut State, width: f32) {
    dispatch(s, NarrowEvent::Measured { width }, None);
}

pub(crate) fn is_narrow(s: &State) -> bool {
    // The view notes width before poll commits it. Classify from that note so a
    // Files/Outline toggle in the same frame uses the current window width.
    if HAS_NOTED_WIDTH.load(Ordering::Relaxed) != 0 {
        let width = f32::from_bits(NOTED_WIDTH_BITS.load(Ordering::Relaxed));
        return is_narrow_at(s, width);
    }
    s.narrow().is_narrow()
}

/// Predicted Narrow classification for the current frame width (hysteresis-aware).
pub(crate) fn is_narrow_at(s: &State, width: f32) -> bool {
    match s.narrow().mode {
        LayoutMode::Wide => width.is_finite() && width < ENTER_NARROW,
        LayoutMode::Narrow => !(width.is_finite() && width >= EXIT_WIDE),
    }
}

pub(crate) fn files_drawer_open(s: &State) -> bool {
    s.narrow().drawer_open(DrawerKind::Files)
}

pub(crate) fn outline_drawer_open(s: &State) -> bool {
    s.narrow().drawer_open(DrawerKind::Outline)
}

/// Toggle Files: Wide keeps the existing sidebar preference; Narrow opens/closes the drawer.
pub(crate) fn toggle_files(s: &mut State, tx: &mut Tx) {
    flush_noted_width(s);
    if is_narrow(s) {
        dispatch(s, NarrowEvent::Toggle(DrawerKind::Files), Some(tx));
    }
}

/// Mount the overlay host before asking Rune to focus a heading. Open is
/// idempotent and atomically replaces a visible Files drawer.
pub(super) fn open_outline(s: &mut State, tx: &mut Tx) {
    dispatch(s, NarrowEvent::Open(DrawerKind::Outline), Some(tx));
}

pub(super) fn dismiss_outline(s: &mut State, tx: &mut Tx) {
    debug_assert!(outline_drawer_open(s));
    dispatch(s, NarrowEvent::Toggle(DrawerKind::Outline), Some(tx));
}

/// Escape dismisses an open narrow drawer (after menus/modals, before document Escape).
pub(crate) fn escape(s: &mut State, tx: &mut Tx) -> bool {
    flush_noted_width(s);
    if s.narrow().drawer.is_none() {
        return false;
    }
    // Prefer clearing a non-empty Outline filter before dismissing the drawer.
    if outline_drawer_open(s)
        && s.active_doc()
            .is_some_and(|doc| !doc.reading_position.outline_ui.filter.text.is_empty())
        && outline::escape(s, tx)
    {
        return true;
    }
    dispatch(s, NarrowEvent::Escape, Some(tx))
}

pub(crate) fn close_drawer(s: &mut State, tx: &mut Tx, reason: CloseReason) {
    dispatch(s, NarrowEvent::Close { reason }, Some(tx));
}

/// Mount exclusive Files/Outline drawers above the workspace when Narrow.
pub(crate) fn render_drawers(
    s: &State,
    k: &Kit,
    p: &Palette,
    window: [f32; 2],
    overlays: &mut Vec<El>,
) {
    let layout = s.narrow();
    let Some(kind) = layout.drawer else {
        return;
    };
    let width_hint = if window[0].is_finite() && window[0] > 0.0 {
        window[0]
    } else {
        ENTER_NARROW - 1.0
    };
    if !is_narrow_at(s, width_hint) {
        return;
    }
    let width = width_hint;
    let top = TITLEBAR_HEIGHT;
    overlays.push(
        el()
            .key("narrow-drawer-scrim")
            .pin(Some(0.0), Some(top), Some(0.0), Some(0.0))
            .fill(Color::srgb_u8(0, 0, 0).alpha(0.45))
            .cursor(Cursor::Pointer)
            .on_press(|s: &mut State, tx: &mut Tx| {
                close_drawer(s, tx, CloseReason::Outside);
            }),
    );
    let panel_w = match kind {
        DrawerKind::Files => files::width(width),
        DrawerKind::Outline => outline::width(width),
    };
    let mut panel = col()
        .key(match kind {
            DrawerKind::Files => "narrow-files-drawer",
            DrawerKind::Outline => "narrow-outline-drawer",
        })
        .pin(Some(0.0), Some(top), None, Some(0.0))
        .w(panel_w)
        .fill(p.sidebar)
        .border_sides([0.0, 0.0, 0.0, 1.0], p.divider);
    panel = match kind {
        DrawerKind::Files => panel.child(files::pane(s, k, p, overlays)),
        DrawerKind::Outline => {
            if outline::available(s) && s.outline {
                panel.child(outline::pane(s, p, width))
            } else {
                panel.child(
                    row()
                        .w_full()
                        .h(40.0)
                        .px(12.0)
                        .items_center()
                        .child(
                            text("Outline unavailable")
                                .font(k.ty.small)
                                .color(k.c.text_muted),
                        ),
                )
            }
        }
    };
    overlays.push(panel);
}

#[allow(dead_code)]
pub(crate) fn mode_code(s: &State) -> &'static str {
    s.narrow().mode.as_code()
}

#[allow(dead_code)]
pub(crate) fn bucket_for(width: f32) -> ResizeBucket {
    ResizeBucket::from_width(width)
}

#[allow(dead_code)]
pub(crate) fn layout_mode(s: &State) -> LayoutMode {
    s.narrow().mode
}
