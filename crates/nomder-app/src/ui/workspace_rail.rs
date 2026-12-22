//! The same activity rail hosts the editor and local-history routes.
use super::{Palette, outline, panels, settings};
use crate::workspace::State;
use rune::{Cursor, El, Icon, Tx, col, el, icon, text, tok};
use rune_kit::{Kit, glyphs};

pub(super) fn width(window_width: f32) -> f32 { if window_width < 640. { 44. } else { 54. } }

pub(super) fn render(s: &State, k: &Kit, p: &Palette, width: f32, history: bool) -> El {
    let disabled = s.pending_close.is_some() || s.file_picker_is_open();
    let file_panel = s.folders.shown && !history;
    let outline_open = outline::shown(s) && !history;
    let find_open = s.find_open && !history;
    let mut rail = col().key(if history { "history-activity-rail" } else { "workspace-activity-rail" })
        .w(width).h_full().items_center().gap(6.).py(10.).fill(p.sidebar);
    if history {
        rail = rail.child(control(k, width, "rail-editor", "Editor", "Back to editor",
            Some(&glyphs::CHEVRON_LEFT), false, !disabled, State::back_from_history).label("Back to editor"));
    }
    rail.child(control(k, width, "rail-files", "Files", "Browse a local folder",
            Some(&glyphs::FOLDER), file_panel, !disabled, |s, tx| {
                if s.history.workbench.open() {
                    s.back_from_history(tx);
                    s.folders.shown = true;
                } else {
                    s.folders.shown = !s.folders.shown;
                }
                if s.folders.shown {
                    tx.focus(if s.folders.tree.is_empty() { "files-open-folder" } else { "workspace-files-tree" }, true);
                }
            }))
        .child(control(k, width, "rail-outline", "Outline", "Document outline",
            Some(&glyphs::FILE_TEXT), outline_open, !disabled && outline::available(s), |s, tx| {
                if s.history.workbench.open() {
                    s.back_from_history(tx);
                    outline::focus(s, tx);
                } else {
                    outline::toggle(s, tx);
                }
            }))
        .child(control(k, width, "rail-find", "Find", "Find in this document",
            Some(k.glyph.search), find_open, !disabled && s.active_doc().is_some(), |s, tx| {
                if s.history.workbench.open() { s.back_from_history(tx); }
                panels::reveal_find(s, tx);
            }))
        .child(control(k, width, "rail-history", "History", "Local history",
            Some(&glyphs::CLOCK), history, !disabled && s.history.enabled()
                && s.active_doc().is_some_and(|d| d.path.is_some()), |s, tx| {
                    if !s.history.workbench.open() && let Some(id) = s.active_id() {
                        s.open_local_history(id, tx);
                    }
            }))
        .child(el().grow(1.))
        .child(control(k, width, "rail-settings", "Settings", "Settings", None, false, !disabled, |s, tx| {
            if s.history.workbench.open() { s.back_from_history(tx); }
            settings::open(s, tx);
        }))
}

fn control(
    k: &Kit, width: f32, key: &'static str, title: &'static str, help: &'static str,
    glyph: Option<&'static Icon>, current: bool, enabled: bool,
    click: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let dark = k.dark;
    let t = tok::theme(dark);
    let selected = if dark { super::theme::rgb(44, 61, 91) } else { super::theme::rgb(223, 234, 255) };
    let ink = if current { k.c.icon_accent } else { k.c.icon_muted };
    let mut btn = col().key(key).role("button").label(title).help(help)
        .w(width - 6.).h(40.).radius(6.).items_center().justify_center()
        .focusable(enabled).disabled(!enabled).a11y_selected(current)
        .child(match glyph {
            Some(glyph) => icon(glyph, 16.).color(ink).a11y_hidden(),
            None => text("⚙").font(k.ty.body_medium).color(ink).a11y_hidden(),
        })
        // Keep the accent on the icon; readable high-contrast text identifies the active route.
        .child(text(title).font(k.ty.small).color(if current { k.c.text_base } else { k.c.text_muted }).a11y_hidden());
    if current { btn = btn.fill(selected); }
    if enabled {
        btn = k.focus_ring(btn.cursor(Cursor::Pointer).hover(t.hover).press(t.press)
            .press_on_return().on_press(click), 1., -1.);
    }
    btn
}
