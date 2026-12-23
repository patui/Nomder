//! A native document toolbar. It never owns a document buffer, caret or undo stack.
mod icons;
mod insert;
#[cfg(feature = "table-structure-edit")]
mod table;
use super::Palette;
use crate::workspace::State;
use nomder_core::formatting::Action;
use rune::{Cursor, El, Icon, Key, KeyEvent, Tx, el, icon, row, text, tok};
use rune_kit::{Kit, Menu, MenuItem, Placement};

const HEADING: [(&str, &str, Action); 7] = [
    ("paragraph", "Paragraph", Action::Heading(0)),
    ("h1", "Heading 1", Action::Heading(1)),
    ("h2", "Heading 2", Action::Heading(2)),
    ("h3", "Heading 3", Action::Heading(3)),
    ("h4", "Heading 4", Action::Heading(4)),
    ("h5", "Heading 5", Action::Heading(5)),
    ("h6", "Heading 6", Action::Heading(6)),
];
const ACTIONS: [(&str, &str, &str, Action); 8] = [
    ("bold", "B", "Bold", Action::Bold),
    ("italic", "I", "Italic", Action::Italic),
    ("strike", "S̶", "Strikethrough", Action::Strike),
    ("code", "‹/›", "Inline code", Action::Code),
    ("bullet", "• List", "Bulleted list", Action::Bullet),
    ("number", "1. List", "Numbered list", Action::Number),
    ("task", "Task", "Task", Action::Task),
    ("quote", "Quote", "Quote", Action::Quote),
];

pub(super) fn source_key(s: &mut State, id: u64, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.can_format_source() || s.active_id() != Some(id) { return false; }
    if ev.key == Key::Function(6) && !ev.mods.shift && !ev.mods.alt && !ev.mods.ctrl && !ev.mods.cmd {
        tx.focus(if s.formatting.hidden { "format-visibility" } else { "format-menu-trigger" }, true);
        return true;
    }
    #[cfg(feature = "table-structure-edit")]
    if table::source_key(s, id, ev, tx) { return true; }
    let action = match ev.edit_command() {
        Some('b') => Action::Bold,
        Some('i') => Action::Italic,
        _ => return false,
    };
    if s.active_doc().is_some_and(|d| d.editor().is_composing()) { return false; }
    s.format_source(id, action, tx);
    true
}

pub(super) fn toolbar(s: &State, k: &Kit, p: &Palette, width: f32, overlays: &mut Vec<El>) -> El {
    let id = s.active_id().expect("toolbar only for a document");
    let enabled = s.format_target().is_some();
    let scale = k.text_scale().max(1.);
    let usable = width / scale;
    let wide = if cfg!(feature = "table-structure-edit") { 680. } else { 620. };
    let display_count = if usable >= wide { ACTIONS.len() } else if usable >= 380. { 2 } else { 0 };
    let visible = !s.formatting.hidden;
    let mut body = row().key("markdown-format-toolbar").role("toolbar").label("Markdown formatting")
        .w_full().min_w(0.).min_h(if visible { 41. } else { 32. }).px(8.).gap(6.).items_center()
        .fill(k.c.layer_01).border_sides([0., 0., 1., 0.], p.divider)
        .on_key(|_: &mut State, ev, tx| {
            if ev.key == Key::Escape || (ev.key == Key::Function(6) && ev.mods.shift) {
                tx.focus("input", true);
                true
            } else { false }
        });
    if visible {
        let trigger = control(k, "format-menu-trigger", "Format ▾", "Formatting commands", enabled, |s, _| {
            s.menu = false;
            s.formatting.menu = if s.formatting.menu.is_some() { None } else { s.format_target() };
        }).preserve_focus_on_press(true);
        let target = s.formatting.menu.filter(|t| Some(*t) == s.format_target());
        let mut menu = Menu::new("markdown-format-menu").trigger(trigger).label("Formatting commands")
            .placement(Placement::BottomStart).gutter(4.).min_width(168.).open(target.is_some())
            .on_close(|s: &mut State| s.formatting.menu = None);
        for (key, label, action) in HEADING {
            menu = menu.item(item(target, key, label, action));
        }
        if display_count < ACTIONS.len() {
            menu = menu.separator();
            for (key, _, label, action) in ACTIONS.into_iter().skip(display_count) {
                menu = menu.item(item(target, key, label, action));
            }
        }
        menu = insert::append(menu.separator(), target);
        body = body.child(menu.build(k, overlays));
        for (index, (key, caption, label, action)) in ACTIONS.into_iter().take(display_count).enumerate() {
            if index == 4 {
                body = body.child(el().w(1.).h(22.).fill(p.divider));
            }
            body = body.child(control(k, format!("format-{key}"), caption, label, enabled,
                move |s, tx| s.format_source(id, action, tx)).preserve_focus_on_press(true));
        }
    }
    #[cfg(feature = "table-structure-edit")]
    {
        if visible || s.table_menu().is_some() {
            body = body.child(table::menu(s, k, id, overlays));
        }
        table::confirm(s, k, overlays);
    }
    insert::dialog(s, k, overlays);
    let caption = if visible { "Hide" } else { "Show formatting toolbar" };
    let label = if visible { "Hide formatting toolbar" } else { caption };
    body = body.child(el().grow(1.).min_w(0.)).child(
        control(k, "format-visibility", caption, label, true, |s, tx| {
            s.dismiss_source_insert();
            #[cfg(feature = "table-structure-edit")]
            s.dismiss_table_edit();
            s.formatting.hidden = !s.formatting.hidden;
            s.formatting.menu = None;
            tx.focus("format-visibility", false);
        }),
    );
    if let Some((_, notice)) = s.formatting.notice.filter(|(owner, _)| *owner == id) {
        return rune::col().w_full().shrink_by(0.).child(body).child(
            text(notice).key("format-notice").label(notice).font(k.ty.small)
                .color(k.c.text_muted).truncate().w_full().px(8.),
        );
    }
    body
}

fn item(target: Option<crate::workspace::formatting::Target>, key: &str, label: &str, action: Action) -> MenuItem {
    MenuItem::new(label).key(format!("format-menu-{key}")).on_select_tx(move |s: &mut State, tx| {
        if let Some(target) = target { s.format_from_menu(target, action, tx); }
    })
}

fn control(k: &Kit, key: impl Into<String>, caption: &str, label: &str, enabled: bool,
    press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let t = tok::theme(k.dark);
    let ink = if enabled { k.c.text_base } else { k.c.text_muted };
    let glyph: Option<&'static Icon> = match label {
        "Bold" => Some(&icons::BOLD), "Italic" => Some(&icons::ITALIC),
        "Strikethrough" => Some(&icons::STRIKE), "Inline code" => Some(&icons::CODE),
        "Bulleted list" => Some(&icons::BULLET), "Numbered list" => Some(&icons::NUMBER),
        "Task" => Some(&icons::TASK), "Quote" => Some(&icons::QUOTE), _ => None,
    };
    let mut button = el().key(key.into()).min_w(30.).min_h(28.).px(7.).py(3.)
        .items_center().justify_center().radius(5.).role("button").label(label)
        .help(label).focusable(enabled).disabled(!enabled)
        .child(match glyph {
            Some(glyph) => icon(glyph, 17.).color(ink).a11y_hidden(),
            None => text(caption).font(k.ty.small).color(ink),
        });
    if enabled {
        button = k.focus_ring(button.cursor(Cursor::Pointer).hover(t.hover).press(t.press)
            .press_on_return().on_press(press), 1., -1.);
    }
    button
}
