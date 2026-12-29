//! Nomder owns the titlebar paint, while Rune owns native move/resize and window actions.
use std::{cell::Cell, time::{Duration, Instant}};

use super::theme::{Palette, rgb};
use crate::workspace::State;
use crate::app_log::{self, Level, Value};
use rune::{Color, Cursor, Cx, El, Icon, Tx, icon, row};

pub(crate) const HEIGHT: f32 = 34.;

/// Cooldown after a maximize/restore button click during which another click on that button is
/// ignored, so rapid clicks cannot maximize and immediately restore the window.
pub(crate) const MAXIMIZE_BUTTON_COOLDOWN: Duration = Duration::from_millis(300);

thread_local! {
    /// When the maximize/restore button last toggled the window (monotonic).
    static LAST_MAXIMIZE_CLICK: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Pure debounce decision: `Err(elapsed)` when `now` is within [`MAXIMIZE_BUTTON_COOLDOWN`]
/// after the last accepted click `last`.
pub(crate) fn maximize_click_allowed(last: Option<Instant>, now: Instant) -> Result<(), Duration> {
    match last {
        Some(last) => {
            let elapsed = now.saturating_duration_since(last);
            if elapsed < MAXIMIZE_BUTTON_COOLDOWN { Err(elapsed) } else { Ok(()) }
        }
        None => Ok(()),
    }
}

/// Maximize/restore button press: toggles the window unless the previous accepted click was
/// less than 300 ms ago. A suppressed click is logged once per click, with no private data.
fn maximize_button_pressed(_: &mut State, tx: &mut Tx) {
    let now = Instant::now();
    let decision = LAST_MAXIMIZE_CLICK.with(|last| {
        let decision = maximize_click_allowed(last.get(), now);
        if decision.is_ok() {
            last.set(Some(now));
        }
        decision
    });
    match decision {
        Ok(()) => tx.toggle_maximized(),
        Err(elapsed) => app_log::log(
            Level::Info,
            "window",
            "titlebar_maximize_suppressed",
            &[
                ("reason", Value::Code("cooldown")),
                ("elapsed_ms", Value::Count(elapsed.as_millis() as u64)),
            ],
        ),
    }
}
static WORKSPACE: Icon = Icon {
    name: "nomder-workspace", view: 24.,
    body: r#"<rect x="3" y="4" width="18" height="16" rx="2" fill="none" stroke="currentColor" stroke-width="1.5"/><path d="M9 4v16" fill="none" stroke="currentColor" stroke-width="1.5"/>"#,
};
static MINIMIZE: Icon = Icon {
    name: "nomder-window-minimize",
    view: 16.,
    body: r#"<path d="M3 8h10" stroke="currentColor"/>"#,
};
static MAXIMIZE: Icon = Icon {
    name: "nomder-window-maximize",
    view: 16.,
    body: r#"<path d="M3.5 3.5h9v9h-9z" fill="none" stroke="currentColor"/>"#,
};
static RESTORE: Icon = Icon {
    name: "nomder-window-restore",
    view: 16.,
    body: r#"<path d="M6.5 5.5v-2h6v6h-2m-7-4h7v7h-7z" fill="none" stroke="currentColor"/>"#,
};
static CLOSE: Icon = Icon {
    name: "nomder-window-close",
    view: 16.,
    body: r#"<path d="m3.5 3.5 9 9m0-9-9 9" stroke="currentColor"/>"#,
};

fn control(
    label: &str,
    key: &str,
    symbol: &'static Icon,
    p: &Palette,
    destructive: bool,
    dark: bool,
    perform: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let t = super::theme::build_tok_theme(p.tokens(), dark);
    let neutral_std = super::theme::is_neutral_standard(p.resolved);
    let glyph_color = if dark {
        if neutral_std {
            Color::WHITE
        } else {
            super::theme::color(p.tokens().text_primary)
        }
    } else {
        p.chrome
    };
    row()
        .key(key)
        .role("button")
        .label(label)
        .help(label)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .w(46.)
        .h_full()
        .items_center()
        .justify_center()
        .hover(if destructive {
            if neutral_std {
                if dark {
                    rgb(160, 42, 53)
                } else {
                    rgb(255, 207, 210)
                }
            } else {
                super::theme::color(p.tokens().error_bg)
            }
        } else {
            t.hover
        })
        .press(t.press)
        .child(icon(symbol, 15.).color(glyph_color))
        .on_press(perform)
        .press_motion(super::motion::MotionPolicy::current().press.0, super::motion::MotionPolicy::current().press.1)
}

pub(super) fn titlebar(s: &State, cx: &Cx<State>, p: &Palette) -> El {
    if cx.is_full_screen() {
        return row().h(0.);
    }
    let maximized = cx.is_maximized();
    let actions = cx.window_actions();
    let mut bar = row()
        .key("custom-titlebar")
        .w_full()
        .h(HEIGHT)
        .fill(p.top);
    if !s.settings.is_open() {
        let visible = s.workspace_visible() && !s.history.workbench.open();
        let label = if visible { "Hide Files workspace" } else { "Show Files workspace" };
        bar = bar.child(row().key("workspace-toggle").role("button").label(label).help(label)
            .w(35.).h_full().items_center().justify_center().focusable(true).tab_always(true)
            .press_on_return().expanded(visible).cursor(Cursor::Pointer)
            .hover(super::theme::tok_for(s).hover).press(super::theme::tok_for(s).press)
            .disabled(s.pending_close.is_some() || s.file_picker_is_open())
            .child(icon(&WORKSPACE, 16.).color(p.chrome))
            .on_press(toggle_workspace));
    }
    bar = bar.child(row().key("window-drag-region").grow(1.).min_w(0.).h_full().window_drag());
    if actions.minimize != Some(false) {
        bar = bar.child(control(
            "Minimize window",
            "window-minimize",
            &MINIMIZE,
            p,
            false,
            s.is_dark(),
            |_, tx| tx.minimize(),
        ));
    }
    if actions.maximize != Some(false) {
        bar = bar.child(control(
            if maximized {
                "Restore window"
            } else {
                "Maximize window"
            },
            "window-maximize",
            if maximized { &RESTORE } else { &MAXIMIZE },
            p,
            false,
            s.is_dark(),
            maximize_button_pressed,
        ));
    }
    if actions.close != Some(false) {
        bar = bar.child(control(
            "Close window",
            "window-close",
            &CLOSE,
            p,
            true,
            s.is_dark(),
            State::request_exit,
        ));
    }
    bar
}

pub(super) fn toggle_workspace(s: &mut State, tx: &mut Tx) {
    if s.pending_close.is_some() || s.file_picker_is_open() { return; }
    s.folders.menu_open=false;
    s.folders.context=None;
    if s.history.workbench.open() {
        s.back_from_history(tx);
        s.set_workspace_visible(true);
        return;
    }
    // #206: Narrow uses an exclusive Files drawer instead of the permanent sidebar.
    if super::narrow::is_narrow(s) {
        super::narrow::toggle_files(s, tx);
        super::motion::begin_sidebar_transition(s, tx, super::motion::TransitionKind::FilesSidebar);
        return;
    }
    s.set_workspace_visible(!s.workspace_visible());
    super::motion::begin_sidebar_transition(s, tx, super::motion::TransitionKind::FilesSidebar);
}

#[cfg(test)]
mod maximize_button_debounce_tests {
    use super::*;

    #[test]
    fn first_click_allowed_click_within_300ms_suppressed_click_after_300ms_allowed() {
        assert_eq!(MAXIMIZE_BUTTON_COOLDOWN, Duration::from_millis(300));
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);

        assert_eq!(maximize_click_allowed(None, t0), Ok(()), "first click is allowed");
        let last = Some(t0);
        assert_eq!(maximize_click_allowed(last, at(1)), Err(Duration::from_millis(1)));
        assert_eq!(maximize_click_allowed(last, at(150)), Err(Duration::from_millis(150)));
        assert_eq!(maximize_click_allowed(last, at(299)), Err(Duration::from_millis(299)));
        assert_eq!(maximize_click_allowed(last, at(300)), Ok(()), "click exactly at 300 ms is allowed");
        assert_eq!(maximize_click_allowed(last, at(1_000)), Ok(()));
    }

    #[test]
    fn suppressed_clicks_do_not_extend_the_cooldown() {
        // The stored time only moves on accepted clicks, so a burst cannot lock the button.
        let t0 = Instant::now();
        let mut last = None;
        let mut accepted = Vec::new();
        for ms in [0, 40, 80, 120, 299, 300, 320, 600] {
            let now = t0 + Duration::from_millis(ms);
            if maximize_click_allowed(last, now).is_ok() {
                last = Some(now);
                accepted.push(ms);
            }
        }
        assert_eq!(accepted, vec![0, 300, 600]);
    }
}
