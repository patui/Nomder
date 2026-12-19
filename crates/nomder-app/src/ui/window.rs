//! Nomder owns the titlebar paint, while Rune owns native move/resize and window actions.
use super::theme::{Palette, rgb};
use crate::workspace::State;
use rune::{Color, Cursor, Cx, El, Icon, TextStyle, Tx, icon, row, text};

pub(crate) const HEIGHT: f32 = 34.;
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
        .fill(p.top)
        .child(
            row()
                .key("window-drag-region")
                .grow(1.)
                .min_w(0.)
                .h_full()
                .pl(12.)
                .items_center()
                .window_drag()
                .child(
                    text("Nomder")
                        .font(TextStyle::new(12.5, 600.))
                        .color(p.chrome),
                ),
        );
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
