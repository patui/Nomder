//! Outline routing and navigation. The panel and every request are bound to
//! the active document; Rune provides focus traversal for the virtual rows.
use super::theme::Palette;
use crate::workspace::{Mode, State};
use rune::{Chord, ChordKey, ChordMod, Color, El, ScrollSpec, Tx, col, el, text, tok};
use std::borrow::Cow;

pub(crate) const OPEN: Chord = Chord::new(ChordKey::Char('o')).with(ChordMod::Primary);
pub(crate) const FOCUS: Chord = OPEN.with(ChordMod::Shift);

#[derive(Debug, Clone, Copy)]
enum Origin {
    Source,
    Find,
    Preview,
}

#[derive(Default)]
pub(crate) struct Navigation {
    within: Option<u64>,
    origin: Option<(u64, Origin)>,
}

pub(super) fn shortcut_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌘⇧O"
    } else {
        "Ctrl+Shift+O"
    }
}

pub(super) fn available(s: &State) -> bool {
    s.active_doc().is_some_and(|doc| !doc.literal_page())
}

pub(super) fn shown(s: &State) -> bool {
    s.outline && available(s) && s.active_doc().is_some_and(|doc| doc.mode.preview())
}

fn blocked(s: &State) -> bool {
    s.settings.is_open()
        || s.file_picker_is_open()
        || s.pending_close.is_some()
        || s.tab_rename.is_some()
        || s.viewing_image.is_some()
        || s.viewing_diagram.is_some()
        || s.tab_picker.is_open()
        || s.recent_menu
        || s.tab_context.is_some()
}

fn scope(id: u64) -> String {
    format!("outline-nav-{id}")
}

fn no_headings(id: u64) -> String {
    format!("outline-empty-{id}")
}

pub(crate) fn focus(s: &mut State, tx: &mut Tx) {
    if super::continuous::active(s) {
        s.status = "Switch to paged preview to use the page outline.".into();
        return;
    }
    if blocked(s) || !available(s) {
        return;
    }
    let Some(doc) = s.active_doc() else { return };
    let id = doc.id;
    let editor_only = !doc.mode.preview();
    if s.outline_nav.within == Some(id) && shown(s) {
        return;
    }
    let origin = if s.find_open && s.query.focused {
        Origin::Find
    } else if doc.mode.editor() && (doc.editor().focused || !doc.mode.preview()) {
        Origin::Source
    } else {
        Origin::Preview
    };
    s.outline_nav.origin = Some((id, origin));
    s.outline = true;
    s.menu = false;
    if editor_only {
        s.set_mode(Mode::Split, tx);
    }
    let Some(doc) = s.active_doc() else { return };
    if doc.outline.is_empty() {
        tx.focus(no_headings(id), true);
    } else {
        // Ask Rune for the next stop in this group after it mounts. This
        // also finds focusable virtual rows without guessing render offsets.
        tx.focus_next_in(scope(id), true);
    }
}

pub(super) fn toggle(s: &mut State, tx: &mut Tx) {
    if blocked(s) {
        return;
    }
    if shown(s) {
        return_to_document(s, tx);
        s.outline = false;
    } else {
        focus(s, tx);
    }
}

pub(crate) fn leave_focus(s: &mut State, tx: &mut Tx) -> bool {
    !blocked(s) && shown(s) && return_to_document(s, tx)
}

fn return_to_document(s: &mut State, tx: &mut Tx) -> bool {
    let Some(doc) = s.active_doc() else {
        return false;
    };
    let id = doc.id;
    let source_visible = doc.mode.editor();
    if s.outline_nav.within != Some(id) {
        return false;
    }
    let origin = s
        .outline_nav
        .origin
        .take()
        .filter(|(document, _)| *document == id)
        .map_or(Origin::Preview, |(_, origin)| origin);
    match origin {
        Origin::Find if s.find_open => tx.focus("find", true),
        Origin::Source if source_visible => tx.focus("input", true),
        _ => tx.focus(format!("scroll-{id}"), true),
    }
    true
}

pub(super) fn pane(s: &State, p: &Palette, window_width: f32) -> El {
    let theme = tok::theme(s.dark);
    let doc = s.active_doc().expect("outline requires an active tab");
    let id = doc.id;
    let count = doc.outline.len();
    let title = if doc.large.is_some() {
        "ON THIS PAGE"
    } else {
        "CONTENTS"
    };

    let group = col()
        .key(scope(id))
        .role("list")
        .label("Document outline")
        .focus_group()
        .w_full();
    let group = if count > 256 {
        group
            .growth(rune::GrowthSpec::default())
            .virtual_rows(
                count,
                32.,
                |_: &State, i| Cow::Owned(format!("outline-row-{i}")),
                move |s: &State, i| {
                    let Some(doc) = s.active_doc().filter(|doc| doc.id == id) else {
                        return el();
                    };
                    if i >= doc.outline.len() {
                        return el();
                    }
                    col().w_full().child(heading(doc, i, s.dark))
                },
            )
            .virtual_rows_version(doc.preview_revision)
    } else if count > 0 {
        group.children((0..count).map(|i| heading(doc, i, s.dark)))
    } else {
        group.child(row_without_headings(no_headings(id), theme.text_secondary))
    };

    let width = if window_width.is_finite() {
        (0.28 * window_width).clamp(140., 238.)
    } else {
        238.
    };
    col()
        .key(format!("outline-panel-{id}"))
        .w(width)
        .h_full()
        .fill(p.sidebar)
        .padding(12.)
        .gap(8.)
        .on_focus_within_change(move |s: &mut State, inside, tx| {
            if inside && s.active_id() == Some(id) {
                s.outline_nav.within = Some(id);
            } else if !inside && s.outline_nav.within == Some(id) {
                s.outline_nav.within = None;
            }
            tx.live_only();
        })
        .child(
            text(title)
                .font(tok::type_::LABEL)
                .color(theme.text_secondary),
        )
        .child(
            col()
                .key(format!("outline-scroll-{id}"))
                .w_full()
                .grow(1.)
                .min_h(0.)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(group),
        )
}

fn row_without_headings(key: String, color: Color) -> El {
    el().key(key)
        .role("group")
        .label("No headings")
        .focusable(true)
        .tab_always(true)
        .child(text("No headings").font(tok::type_::LABEL).color(color))
}

fn heading(doc: &crate::workspace::Document, index: usize, dark: bool) -> El {
    let theme = tok::theme(dark);
    let record = &doc.outline[index];
    let id = doc.id;
    el().w_full()
        .px(8. + (record.level.saturating_sub(1).min(4) as f32) * 10.)
        .py(6.)
        .radius(5.)
        .hover(theme.hover)
        .cursor(rune::Cursor::Pointer)
        .role("button")
        .label(record.title.clone())
        .focusable(true)
        .tab_always(true)
        .press_on_return()
        .key(format!("toc-{id}-{index}"))
        .child(
            text(record.title.clone())
                .font(tok::type_::LABEL)
                .color(theme.text),
        )
        .on_press(move |s: &mut State, tx: &mut Tx| {
            if s.active_id() == Some(id) {
                tx.scroll_into_view_in(format!("scroll-{id}"), format!("heading-{id}-{index}"));
            }
        })
}
