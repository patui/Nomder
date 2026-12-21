//! Application settings are a temporary view of the native window, never an editor tab.
use super::{
    controls::button,
    settings_route::{Focus, KeyAction, ReturnTarget, Section, key_action},
    theme::Palette,
    window,
};
use crate::workspace::State;
use nomder_core::preview_style::Style;
use rune::{Cx, El, Key, KeyEvent, ScrollSpec, Tx, col, el, row, text};
use rune_kit::Kit;

pub(crate) fn open(s: &mut State, tx: &mut Tx) {
    if s.pending_close.is_some()
        || has_child(s)
        || s.viewing_image.is_some()
        || s.viewing_diagram.is_some()
    {
        return;
    }
    let d = s.active_doc();
    let origin = ReturnTarget {
        doc: d.map(|d| d.id),
        focus: if s.find_open && s.query.focused {
            Focus::Find
        } else if d.is_some_and(|d| d.edit.focused || d.mode == crate::workspace::Mode::Editor) {
            Focus::Source
        } else {
            Focus::Workspace
        },
        editor_offset: d
            .filter(|d| d.mode.editor())
            .map(|d| d.scroll_sync.positions[0].offset),
    };
    if !s.settings.open(origin) {
        return;
    }
    super::typography::open_inputs(s);
    s.menu = false;
    s.tab_context = None;
    s.recent_menu = false;
    tx.focus("settings-back", false);
}

fn back(s: &mut State, tx: &mut Tx) {
    let current = s.active_doc().map(|d| d.id);
    match s.settings.leave(current) {
        Some(Focus::Find) if s.find_open => tx.focus("find", false),
        // CodeEditor assigns the focusable field the key "input"; "source-{id}"
        // is its outer, non-focusable view. Navigation has matched the document.
        Some(Focus::Source) => tx.focus("input", false),
        _ => tx.focus("more", false),
    };
}

fn has_child(s: &State) -> bool {
    #[cfg(any(target_os = "windows", test))]
    if s.association_panel.is_some() {
        return true;
    }
    s.settings.confirm_clear
}

pub(crate) fn open_files(s: &mut State, files: &[std::path::PathBuf], tx: &mut Tx) {
    if s.settings.is_open() {
        s.settings.leave(None);
        #[cfg(any(target_os = "windows", test))]
        {
            s.association_panel = None;
        }
    }
    s.open(files);
    s.reveal_active_tab(tx);
}

// None routes to workspace commands. Some(false) lets Rune handle a settings widget
// (Tab/Space/Enter, etc.) without falling through to document commands.
pub(crate) fn keyboard(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> Option<bool> {
    let blocked =
        s.pending_close.is_some() || s.viewing_image.is_some() || s.viewing_diagram.is_some();
    match key_action(
        s.settings.is_open(),
        has_child(s),
        blocked,
        ev.is_command(','),
        ev.key == Key::Escape || ev.is_command('w'),
    ) {
        KeyAction::Document => None,
        KeyAction::Open => {
            open(s, tx);
            Some(true)
        }
        KeyAction::Back => {
            back(s, tx);
            Some(true)
        }
        KeyAction::DismissChild => {
            #[cfg(any(target_os = "windows", test))]
            if s.association_panel.take().is_some() {
                tx.focus("settings-associations", false);
                return Some(true);
            }
            s.settings.confirm_clear = false;
            tx.focus("settings-clear", false);
            Some(true)
        }
        KeyAction::Settings if ev.is_command('q') => {
            s.request_exit(tx);
            Some(true)
        }
        KeyAction::Settings => Some(
            ev.is_command(',')
                || ev.is_command('n')
                || ev.is_command('o')
                || ev.is_command('f')
                || ev.is_command('r')
                || ev.is_command('s')
                || ev.is_command('z')
                || ev.is_command('e')
                || (ev.key == Key::Tab && ev.mods.ctrl),
        ),
    }
}

pub(super) fn choose_style(s: &mut State, style: Style) {
    if let Err(error) = s.preview_style.choose(style) {
        s.status = format!("Could not save preview style: {error}");
    }
}
pub(super) fn diagnostics(s: &mut State, tx: &mut Tx) {
    if crate::diagnostics::folder().is_none_or(|dir| tx.open_path(dir).is_err()) {
        s.status = "Diagnostics folder unavailable.".into();
    }
}

fn choice(
    key: &'static str,
    label: &'static str,
    selected: bool,
    s: &State,
    k: &Kit,
    f: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let mut b = button(key, label, s.dark, f).label(label);
    if selected {
        b = b.fill(k.c.border_base).description_static("Selected");
    }
    b
}
pub(super) fn heading(k: &Kit, text_: &str) -> El {
    text(text_.to_owned())
        .font(k.ty.ui_medium)
        .color(k.c.text_base)
}
pub(super) fn hint(k: &Kit, text_: &str) -> El {
    text(text_.to_owned())
        .font(k.ty.small)
        .color(k.c.text_muted)
        .wrap()
        .w_full()
}

pub(super) fn page(s: &State, cx: &mut Cx<State>, k: &Kit, p: &Palette) -> El {
    let compact = cx.window_size().0 < 650.;
    let section = s.settings.section;
    let mut nav = col()
        .key("settings-navigation")
        .w(if compact { 110. } else { 181. })
        .h_full()
        .px(8.)
        .pt(18.)
        .gap(5.)
        .fill(p.sidebar);
    for (id, title, short, group) in [
        (
            "settings-appearance",
            "Appearance & preview",
            "Appearance",
            Section::Appearance,
        ),
        (
            "settings-editing",
            "Editing & recovery",
            "Recovery",
            Section::Editing,
        ),
        (
            "settings-images",
            "Images & privacy",
            "Images",
            Section::Images,
        ),
        (
            "settings-system",
            "System & diagnostics",
            "System",
            Section::System,
        ),
    ] {
        nav = nav.child(choice(
            id,
            if compact { short } else { title },
            group == section,
            s,
            k,
            move |s, _| s.settings.select(group),
        ));
    }
    let mut body = col()
        .key("settings-content")
        .grow(1.)
        .min_w(0.)
        .h_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .px(if compact { 14. } else { 24. })
        .py(16.)
        .gap(9.);
    body = match section {
        Section::Appearance => appearance(body, s, k),
        Section::Editing => editing(body, s, k),
        Section::Images => images(body, s, k),
        Section::System => system(body, s, k),
    };
    if !s.status.is_empty() {
        body = body.child(hint(k, &s.status));
    }
    let root = col()
        .key("settings-view")
        .w_full()
        .h_full()
        .fill(p.reading)
        .child(window::titlebar(s, cx, p))
        .child(
            row()
                .w_full()
                .h(46.)
                .px(12.)
                .items_center()
                .gap(12.)
                .fill(p.top)
                .child(button("settings-back", "Back", s.dark, back).label("Back to document"))
                .child(heading(k, "Settings")),
        )
        .child(el().w_full().h(1.).fill(p.divider))
        .child(
            row()
                .w_full()
                .grow(1.)
                .min_h(0.)
                .child(nav)
                .child(el().w(1.).h_full().fill(p.divider))
                .child(body),
        );
    #[allow(unused_mut)]
    let mut overlays = Vec::new();
    #[cfg(any(target_os = "windows", test))]
    super::file_associations::dialog(s, k, &mut overlays);
    let root = root.on_drop_files(|s: &mut State, files, tx| open_files(s, files, tx));
    rune_kit::root(root, overlays)
}

fn appearance(body: El, s: &State, k: &Kit) -> El {
    let theme = row()
        .gap(6.)
        .child(choice("settings-light", "Light", !s.dark, s, k, |s, _| {
            s.dark = false
        }))
        .child(choice("settings-dark", "Dark", s.dark, s, k, |s, _| {
            s.dark = true
        }));
    let style = s.preview_style.selected();
    let previews = row()
        .gap(6.)
        .child(choice(
            "settings-nomder",
            "Nomder",
            style == Style::Nomder,
            s,
            k,
            |s, _| choose_style(s, Style::Nomder),
        ))
        .child(choice(
            "settings-github",
            "GitHub",
            style == Style::GitHub,
            s,
            k,
            |s, _| choose_style(s, Style::GitHub),
        ));
    let body = body.child(heading(k, "Interface theme"))
        .child(theme)
        .child(heading(k, "Markdown preview"))
        .child(hint(
            k,
            "Changes typography, not the editor or the page alignment.",
        ))
        .child(previews);
    super::typography::options(body, s, k)
}
fn editing(body: El, s: &State, k: &Kit) -> El {
    let saving = if s.autosave {
        "Enabled for this session. Named files save automatically when there is no conflict."
    } else {
        "Disabled for this session."
    };
    let recovery = if s.drafts.is_some() {
        "A local recovery store is available for this session."
    } else {
        "No local recovery store is active."
    };
    body.child(heading(k, "Automatic saving"))
        .child(hint(k, saving))
        .child(heading(k, "Draft recovery"))
        .child(hint(k, recovery))
}
fn images(body: El, s: &State, k: &Kit) -> El {
    let state = |value| if value { "On" } else { "Off" };
    let cache = state(s.remote_images.borrow().enabled(false));
    let offline = state(s.remote_images.borrow().enabled(true));
    let body = body
        .child(heading(k, "Remote images"))
        .child(button(
            "settings-cache",
            format!("Cache on disk: {cache}"),
            s.dark,
            |s, _| s.remote_images.borrow_mut().setting(0),
        ))
        .child(button(
            "settings-offline",
            format!("Offline mode: {offline}"),
            s.dark,
            |s, _| s.remote_images.borrow_mut().setting(1),
        ));
    if !s.settings.confirm_clear {
        return body.child(button(
            "settings-clear",
            "Clear cached images…",
            s.dark,
            |s, tx| {
                s.settings.confirm_clear = true;
                tx.focus("settings-keep", false);
            },
        ));
    }
    let buttons = row()
        .gap(5.)
        .child(button("settings-keep", "Cancel", s.dark, |s, tx| {
            s.settings.confirm_clear = false;
            tx.focus("settings-clear", false);
        }))
        .child(button(
            "settings-confirm-clear",
            "Clear cache",
            s.dark,
            |s, tx| {
                s.remote_images.borrow_mut().setting(2);
                s.settings.confirm_clear = false;
                tx.focus("settings-clear", false);
            },
        ));
    body.child(hint(k, "Clear saved image cache entries?"))
        .child(buttons)
}
fn system(body: El, s: &State, k: &Kit) -> El {
    #[cfg(any(target_os = "windows", test))]
    let body = body.child(heading(k, "Windows integration")).child(button(
        "settings-associations",
        "File associations…",
        s.dark,
        super::file_associations::open,
    ));
    body.child(heading(k, "Diagnostics")).child(button(
        "settings-diagnostics",
        "Open diagnostics folder…",
        s.dark,
        diagnostics,
    ))
}
