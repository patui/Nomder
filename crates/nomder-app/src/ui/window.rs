//! Nomder owns the titlebar paint, while Rune owns native move/resize and window actions.
use super::theme::{Palette, rgb};
use crate::workspace::State;
use rune::{Color, Cursor, Cx, El, Icon, Tx, icon, row};

pub(crate) const HEIGHT: f32 = 34.;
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
            if dark {
                rgb(160, 42, 53)
            } else {
                rgb(255, 207, 210)
            }
        } else {
            rune::tok::theme(dark).hover
        })
        .press(rune::tok::theme(dark).press)
        .child(icon(symbol, 15.).color(if dark { Color::WHITE } else { p.chrome }))
        .on_press(perform)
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
            .hover(rune::tok::theme(s.dark).hover).press(rune::tok::theme(s.dark).press)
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
            s.dark,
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
            s.dark,
            |_, tx| tx.toggle_maximized(),
        ));
    }
    if actions.close != Some(false) {
        bar = bar.child(control(
            "Close window",
            "window-close",
            &CLOSE,
            p,
            true,
            s.dark,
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
    } else {
        s.set_workspace_visible(!s.workspace_visible());
    }
}
