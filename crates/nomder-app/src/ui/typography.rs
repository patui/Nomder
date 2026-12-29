//! Scoped typography. Document sizing never changes the window's UI/DPI scale.
use super::{
    controls::button, reading_position, settings, settings_font_picker, settings_layout as form,
};
use crate::workspace::{EditorReflow, Mode, State};
use nomder_core::appearance::{
    EDITOR_DEFAULT, EDITOR_MAX, EDITOR_MIN, PREVIEW_DEFAULT, PREVIEW_MAX, PREVIEW_MIN, Preferences,
    family_name,
};
use nomder_core::settings_pref::{self, PersistOutcome, ValidationError};
use rune::{El, KeyEvent, MagnifyEvent, TextStyle, Tx, WheelEvent, row, text, tok::Family};
use rune_kit::Kit;

pub(super) fn font(name: &str, fallback: Family) -> Family {
    if name.is_empty() {
        return fallback;
    }
    // Rune resolves installed families lazily and continues using its normal per-script
    // fallback. An absent editor face must fall back to monospace, not the sans slot.
    let generic = if fallback == Family::Mono {
        "ui-monospace"
    } else {
        "ui-sans-serif"
    };
    Family::try_intern(&format!("\"{name}\", {generic}")).unwrap_or(fallback)
}

pub(super) fn editor_style(p: &Preferences) -> TextStyle {
    let size = f32::from(p.editor_size);
    TextStyle::new(size, 400.)
        .family(font(&p.editor_family, Family::Mono))
        .lh(size * (19. / 13.))
}

pub(super) fn literal_style(p: &Preferences) -> TextStyle {
    let zoom = f32::from(p.preview_percent) / 100.;
    TextStyle::new(12. * zoom, 400.)
        .lh(17. * zoom)
        .family(font(&p.preview_family, Family::Mono))
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Target {
    Editor,
    Preview,
}
#[derive(Clone, Copy)]
enum Step {
    Smaller,
    Larger,
    Reset,
}

fn apply(s: &mut State, next: Preferences) {
    let previous = s.appearance.current();
    let editor_changed =
        previous.editor_size != next.editor_size || previous.editor_family != next.editor_family;
    let preview_changed = previous.preview_percent != next.preview_percent
        || previous.preview_family != next.preview_family;
    if !editor_changed && !preview_changed && s.status.is_empty() {
        return;
    }
    // Capture editor source coordinates before Rune re-wraps with new glyph widths.
    if editor_changed {
        for d in &mut s.docs {
            if d.mode.editor() && d.mode != Mode::Live && d.scroll_sync.editor_reflow.is_none() {
                let pos = d.scroll_sync.positions[0];
                if pos.offset[1] > 0.5 {
                    let anchor = if d.mode == Mode::Split || d.editor().text.len() <= 256 * 1024 {
                        d.scroll_sync.source.read_anchor_at(pos.offset[1])
                    } else {
                        None
                    };
                    d.scroll_sync.editor_reflow = Some(EditorReflow {
                        anchor,
                        fraction: pos.offset[1] / pos.max[1].max(1.),
                    });
                }
            }
        }
    }
    if preview_changed {
        for d in &mut s.docs {
            reading_position::prepare_reflow(d);
        }
    }
    s.status = match settings_pref::apply_appearance(&mut s.appearance, next) {
        Ok(report) => {
            log_typography_result(&report.result);
            match report.result.outcome {
                PersistOutcome::Failed => format!(
                    "Typography could not be saved: {}",
                    report.persist_error.as_deref().unwrap_or("write failed")
                ),
                PersistOutcome::Unchanged
                | PersistOutcome::Saved
                | PersistOutcome::NoStorage
                | PersistOutcome::Queued => {
                    String::new()
                }
            }
        }
        Err(ValidationError::InvalidFontFamily { message, .. }) => message,
        // Appearance intents only validate font families.
        Err(_) => String::new(),
    };
}

fn log_typography_result(result: &settings_pref::CommandResult) {
    crate::app_log::app_log!(
        match result.outcome {
            PersistOutcome::Failed => crate::app_log::Level::Warn,
            _ => crate::app_log::Level::Info,
        },
        "settings_pref",
        "persist",
        "domain" => crate::app_log::Value::Code(result.domain.id()),
        "outcome" => crate::app_log::Value::Code(result.outcome.code()),
        "version" => crate::app_log::Value::Count(result.domain_version),
    );
}

pub(super) fn set_family(s: &mut State, target: Target, name: &str) {
    let mut next = s.appearance.current().clone();
    let value = match family_name(name) {
        Ok(value) => value.to_owned(),
        Err(error) => {
            s.status = error;
            return;
        }
    };
    match target {
        Target::Editor => next.editor_family = value,
        Target::Preview => next.preview_family = value,
    }
    apply(s, next);
}

fn step(s: &mut State, target: Target, step: Step) {
    let mut next = s.appearance.current().clone();
    match target {
        Target::Editor => {
            next.editor_size = match step {
                Step::Smaller => next.editor_size.saturating_sub(1).max(EDITOR_MIN),
                Step::Larger => next.editor_size.saturating_add(1).min(EDITOR_MAX),
                Step::Reset => EDITOR_DEFAULT,
            };
        }
        Target::Preview => {
            next.preview_percent = match step {
                Step::Smaller => next.preview_percent.saturating_sub(10).max(PREVIEW_MIN),
                Step::Larger => next.preview_percent.saturating_add(10).min(PREVIEW_MAX),
                Step::Reset => PREVIEW_DEFAULT,
            };
        }
    }
    apply(s, next);
}

pub(crate) fn keyboard(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.settings.is_open()
        || s.menu.is_open()
        || s.tab_context.is_some()
        || s.tab_rename.is_some()
        || s.pending_close.is_some()
        || s.viewing_image.is_some()
        || s.viewing_diagram.is_some()
        || s.find_open && s.query.focused
        || ev.mods.alt
    {
        return false;
    }
    let Some(target) = keyboard_target(s) else {
        return false;
    };
    use crate::keymap::{Bind, matches};
    let step_ = if matches(Bind::ZoomIn, ev, None) {
        Step::Larger
    } else if matches(Bind::ZoomOut, ev, None) {
        Step::Smaller
    } else if matches(Bind::ZoomReset, ev, None) {
        Step::Reset
    } else {
        return false;
    };
    step(s, target, step_);
    show_indicator(s, target, tx);
    true
}

/// Wheel, trackpad and pinch zoom, browser style, plus the transient zoom-level pill.
const INDICATOR_SECS: f64 = 1.5;
/// Pointer travel (points) of a precise Ctrl+scroll / pinch that counts as one zoom step.
const PRECISE_STEP_POINTS: f32 = 50.;
/// Points one notch of a non-precise wheel moves when the event carries no tick count.
const NOTCH_POINTS: f32 = if cfg!(target_os = "linux") { 120. } else { 40. };
/// Trackpad pinch magnification (scale - 1) that counts as one zoom step.
const PINCH_STEP: f32 = 0.1;
/// Never apply more than this many steps for one event (coalesced multi-notch wheels).
const MAX_STEPS_PER_EVENT: u32 = 5;
/// Leftover fractions from an earlier gesture are forgotten after this idle gap (seconds).
const GESTURE_GAP_SECS: f64 = 0.5;

#[derive(Default)]
pub(crate) struct Zoom {
    /// Pane and deadline (seconds on `Tx::clock`) of the visible zoom pill.
    indicator: Option<(Target, f64)>,
    /// Accumulated wheel/pinch travel in steps, keeping the fractional remainder.
    travel: f32,
    last_event: Option<f64>,
}

/// Same guards as the zoom shortcuts, plus the modal dialogs the app-level keyboard
/// handler keeps away from `keyboard`.
fn blocked(s: &State) -> bool {
    s.settings.is_open()
        || s.menu.is_open()
        || s.tab_context.is_some()
        || s.tab_rename.is_some()
        || s.pending_close.is_some()
        || s.viewing_image.is_some()
        || s.viewing_diagram.is_some()
        || s.find_open && s.query.focused
        || s.history.workbench.open()
        || s.insertion_dialog().is_some()
        || s.folders.create_dialog_open()
        || s.folders.trash.is_some()
}

/// The pane `Ctrl++` / `Ctrl+-` / `Ctrl+0` would resize. Live Edit renders with the preview
/// typography (`preview_percent` / `preview_family`), so it zooms like the preview.
fn keyboard_target(s: &State) -> Option<Target> {
    let d = s.active_doc()?;
    if d.mode == Mode::Live {
        return Some(Target::Preview);
    }
    Some(if d.mode.editor() && (d.editor().focused || !d.mode.preview()) {
        Target::Editor
    } else {
        Target::Preview
    })
}

fn show_indicator(s: &mut State, target: Target, tx: &mut Tx) {
    let due = tx.clock() + INDICATOR_SECS;
    s.zoom.indicator = Some((target, due));
    tx.wake_at(due);
}

pub(crate) fn indicator_visible(s: &State) -> bool {
    s.zoom.indicator.is_some()
}

/// Hides the zoom pill once its idle timeout has passed.
pub(crate) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let Some((_, due)) = s.zoom.indicator else {
        return false;
    };
    if tx.clock() >= due {
        s.zoom.indicator = None;
        true
    } else {
        tx.wake_at(due);
        false
    }
}

/// Adds `travel` (in steps, positive zooms in) and applies every whole step.
fn travel(s: &mut State, target: Target, amount: f32, time: Option<f64>, tx: &mut Tx) {
    if !amount.is_finite() || amount == 0. {
        return;
    }
    let stale = match (time, s.zoom.last_event) {
        (Some(now), Some(last)) => now - last > GESTURE_GAP_SECS,
        _ => false,
    };
    if stale || s.zoom.travel * amount < 0. {
        s.zoom.travel = 0.;
    }
    if let Some(now) = time {
        s.zoom.last_event = Some(now);
    }
    s.zoom.travel += amount;
    let whole = s.zoom.travel.trunc();
    s.zoom.travel -= whole;
    let steps = (whole.abs() as u32).min(MAX_STEPS_PER_EVENT);
    let direction = if whole > 0. { Step::Larger } else { Step::Smaller };
    for _ in 0..steps {
        step(s, target, direction);
    }
    // Browsers show the current level even when the zoom is already at its limit.
    show_indicator(s, target, tx);
}

/// Ctrl+wheel (and Ctrl+trackpad scroll) over the document. `pane` is the pane under the
/// pointer when the event reached a pane handler; `None` uses the shortcut's target.
fn wheel(s: &mut State, pane: Option<Target>, ev: &WheelEvent, tx: &mut Tx) -> bool {
    // Ctrl without Alt/Option, as browsers and Rune's own Ctrl+wheel pinch detection.
    if !ev.mods.ctrl || ev.mods.alt || ev.touch {
        return false;
    }
    if blocked(s) {
        return false;
    }
    let Some(target) = pane.or_else(|| keyboard_target(s)) else {
        return false;
    };
    // Consume even momentum or empty deltas so Ctrl+wheel never scrolls the document.
    if !ev.momentum && ev.dy != 0. {
        // Positive dy / ticks is the wheel turned away from the user, which zooms in,
        // as in browsers.
        let amount = match ev.ticks.filter(|t| t.is_finite() && !ev.precise) {
            Some(ticks) => ticks,
            None if ev.precise => ev.dy / PRECISE_STEP_POINTS,
            None => ev.dy / NOTCH_POINTS,
        };
        travel(s, target, amount, ev.time, tx);
    }
    true
}

/// Trackpad pinch (native on macOS and Wayland).
fn magnify(s: &mut State, pane: Option<Target>, ev: &MagnifyEvent, tx: &mut Tx) -> bool {
    if blocked(s) {
        return false;
    }
    let Some(target) = pane.or_else(|| keyboard_target(s)) else {
        return false;
    };
    if !ev.cancelled && ev.delta != 0. {
        let amount = match ev.ticks.filter(|t| t.is_finite()) {
            Some(ticks) => ticks,
            None if ev.wheel => ev.delta * (200. / PRECISE_STEP_POINTS),
            None => ev.delta / PINCH_STEP,
        };
        travel(s, target, amount, None, tx);
    }
    true
}

fn pane_handlers(el: El, pane: Option<Target>) -> El {
    el.on_wheel(move |s: &mut State, ev, tx| wheel(s, pane, &ev, tx))
        .on_magnify(move |s: &mut State, ev, tx| magnify(s, pane, &ev, tx))
}

/// Zoom handler for the window root: areas outside either pane use the shortcut target.
pub(super) fn root(el: El) -> El {
    pane_handlers(el, None)
}
/// Zoom handler for the Markdown source editor pane.
pub(super) fn editor_pane(el: El) -> El {
    pane_handlers(el, Some(Target::Editor))
}
/// Zoom handler for the rendered Markdown preview (and continuous reading) pane.
pub(super) fn preview_pane(el: El) -> El {
    pane_handlers(el, Some(Target::Preview))
}
/// Zoom handler for Live Edit, which is rendered and resized with the preview zoom.
pub(super) fn live_pane(el: El) -> El {
    pane_handlers(el, Some(Target::Preview))
}

/// Browser-style zoom pill in the top-right corner of the window. It is inert, so the
/// pointer, wheel and keyboard pass straight through it.
pub(super) fn indicator(s: &State, k: &Kit, window: [f32; 2], overlays: &mut Vec<El>) {
    let Some((target, _)) = s.zoom.indicator else {
        return;
    };
    if s.settings.is_open() || s.history.workbench.open() {
        return;
    }
    let p = s.appearance.current();
    let label = match target {
        Target::Editor => format!("{} pt", p.editor_size),
        Target::Preview => format!("{}%", p.preview_percent),
    };
    overlays.push(
        row()
            .key("zoom-indicator-layer")
            .absolute(0., 0.)
            .w(window[0])
            .justify_end()
            .pt(84.)
            .pr(24.)
            .inert()
            .child(
                row()
                    .key("zoom-indicator")
                    .px(12.)
                    .py(6.)
                    .radius(14.)
                    .fill(k.c.layer_01)
                    .border(1., k.c.border_base)
                    .child(text(label).key("zoom-indicator-label").font(k.ty.ui_medium).color(k.c.text_base)),
            ),
    );
}

pub(super) fn options(
    mut body: El,
    s: &State,
    k: &Kit,
    stacked: bool,
    overlays: &mut Vec<El>,
) -> El {
    let p = s.appearance.current();
    for (id, target, title, value) in [
        (
            "editor",
            Target::Editor,
            "Editor",
            format!("{} pt", p.editor_size),
        ),
        (
            "preview",
            Target::Preview,
            "Markdown preview",
            format!("{}%", p.preview_percent),
        ),
    ] {
        let label = if target == Target::Editor {
            "Editor font size"
        } else {
            "Preview zoom"
        };
        let action = |suffix: &str, title: &str, direction: Step| {
            button(
                format!("settings-{id}-{suffix}"),
                title,
                s.is_dark(),
                move |s, _| step(s, target, direction),
            )
        };
        let fonts = row()
            .key(format!("settings-{id}-font-row"))
            .grow(1.)
            .min_w(0.)
            .max_w(375.)
            .items_center()
            .child(settings_font_picker::field(s, k, target, overlays));
        let stepper = row()
            .items_center()
            .border(1., k.c.border_base)
            .radius(5.)
            .child(
                action("smaller", "−", Step::Smaller)
                    .label(format!("{label}: decrease size"))
                    .py(5.),
            )
            .child(
                row().w(54.).justify_center().child(
                    text(value)
                        .key(format!("settings-{id}-value"))
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base),
                ),
            )
            .child(
                action("larger", "+", Step::Larger)
                    .label(format!("{label}: increase size"))
                    .py(5.),
            );
        let sizes = row()
            .key(format!("settings-{id}-zoom-row"))
            .items_center()
            .gap(6.)
            .child(stepper)
            .child(action("reset", "Reset size", Step::Reset).py(5.));
        body = body
            .child(form::group(k, title))
            .child(form::field(k, "Font family", fonts, stacked))
            .child(form::field(
                k,
                if target == Target::Editor {
                    "Font size"
                } else {
                    "Zoom"
                },
                sizes,
                stacked,
            ))
            .child(match target {
                Target::Editor => super::settings_font_sample::editor(s, k),
                Target::Preview => super::settings_font_sample::preview(s, k),
            });
    }
    let modifier = if cfg!(target_os = "macos") {
        "Cmd"
    } else {
        "Ctrl"
    };
    body.child(settings::hint(
        k,
        "Search installed fonts or choose the default for each pane.",
    ))
    .child(settings::hint(
        k,
        &format!("{modifier} + Plus, Minus, 0, or {modifier} + mouse wheel (scroll up to enlarge) resizes the pane you are using."),
    ))
}
