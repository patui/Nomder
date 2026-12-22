//! Outline routing and navigation. The panel and every request are bound to
//! the active document; Rune provides focus traversal for the virtual rows.
use super::theme::Palette;
use crate::workspace::{Document, Mode, State, continuous_viewport::scroll_key};
use nomder_core::{outline::Heading, semantic_windows::{HeadingRef, Outline}};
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
    s.active_doc().is_some_and(|doc| rows(doc).epoch().is_some() || !doc.literal_page())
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
    if rows(doc).len() == 0 {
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
    let preview_scope = rows(doc).epoch().map_or_else(|| format!("scroll-{id}"), |epoch| scroll_key(id, epoch));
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
        _ => tx.focus(preview_scope, true),
    }
    true
}

pub(super) fn pane(s: &State, p: &Palette, window_width: f32) -> El {
    let theme = tok::theme(s.dark);
    let doc = s.active_doc().expect("outline requires an active tab");
    let id = doc.id;
    let source = rows(doc);
    let count = source.len();
    let epoch = source.epoch();
    let title = if doc.large.is_some() && epoch.is_none() {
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
                    let current = rows(doc);
                    if current.epoch() != epoch || i >= current.len() {
                        return el();
                    }
                    col().w_full().child(heading(doc, current, i, s.dark))
                },
            )
            .virtual_rows_version((epoch, doc.preview_revision))
    } else if count > 0 {
        group.children((0..count).map(|i| heading(doc, source, i, s.dark)))
    } else {
        group.child(row_without_headings(
            no_headings(id),
            source.empty_label(),
            theme.text_secondary,
        ))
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

#[derive(Clone, Copy)]
enum Rows<'a> {
    Page(&'a [Heading]),
    Whole { epoch: u64, headings: Option<&'a [HeadingRef]> },
}

impl Rows<'_> {
    fn len(self) -> usize {
        match self {
            Self::Page(headings) => headings.len(),
            Self::Whole { headings, .. } => headings.map_or(0, <[HeadingRef]>::len),
        }
    }

    fn epoch(self) -> Option<u64> {
        match self {
            Self::Page(_) => None,
            Self::Whole { epoch, .. } => Some(epoch),
        }
    }

    fn empty_label(self) -> &'static str {
        match self {
            Self::Whole { headings: None, .. } => "Document outline is unavailable for this file. Paged preview still has a page outline.",
            _ => "No headings",
        }
    }
}

fn rows(doc: &Document) -> Rows<'_> {
    let reading = doc.large.as_ref().and_then(|r| r.continuous.as_ref());
    if let Some(reading) = reading.filter(|r| r.engine.screen.is_some()) {
        let headings = match &reading.outline {
            Some(Outline::Complete(headings)) => Some(headings.as_slice()),
            _ => None,
        };
        return Rows::Whole { epoch: reading.epoch, headings };
    }
    Rows::Page(&doc.outline)
}

fn row_without_headings(key: String, label: &'static str, color: Color) -> El {
    el().key(key)
        .role("group")
        .label(label)
        .focusable(true)
        .tab_always(true)
        .child(text(label).font(tok::type_::LABEL).color(color))
}

fn heading(doc: &Document, source: Rows<'_>, index: usize, dark: bool) -> El {
    let theme = tok::theme(dark);
    let (title, level, seek) = match source {
        Rows::Page(headings) => (&*headings[index].title, headings[index].level, None),
        Rows::Whole { epoch, headings: Some(headings) } => {
            let h = &headings[index];
            (&*h.title, h.level, Some((epoch, h.byte)))
        }
        Rows::Whole { headings: None, .. } => unreachable!("empty outline has no rows"),
    };
    let id = doc.id;
    let revision = doc.preview_revision;
    el().w_full()
        .px(8. + (level.saturating_sub(1).min(4) as f32) * 10.)
        .py(6.)
        .radius(5.)
        .hover(theme.hover)
        .cursor(rune::Cursor::Pointer)
        .role("button")
        .label(title.to_owned())
        .focusable(true)
        .tab_always(true)
        .press_on_return()
        .key(format!("toc-{id}-{index}"))
        .child(
            text(title.to_owned())
                .font(tok::type_::LABEL)
                .color(theme.text),
        )
        .on_press(move |s: &mut State, tx: &mut Tx| {
            if let Some((epoch, byte)) = seek {
                s.activate_continuous_heading(id, epoch, byte, tx);
            } else if let Some(d) = s.active_doc_mut().filter(|d|
                d.id == id && d.preview_revision == revision && rows(d).epoch().is_none()
            ) {
                d.reading_position.cancel_continuous();
                tx.scroll_into_view_in(format!("scroll-{id}"), format!("heading-{id}-{index}"));
            }
        })
}
