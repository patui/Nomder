use crate::workspace::{Document, State};
use rune::{Cursor, El, LiveRegion, TextStyle, TxHandler, col, el, icon, row, text, tok};
use rune_kit::{ControlSize, IconButton, IconButtonVariant, Kit};
use std::{
    collections::HashSet,
    hash::{Hash, Hasher},
    rc::Rc,
};

#[cfg(test)]
thread_local! {
    static FRAME_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn frame_builds() -> usize {
    FRAME_BUILDS.get()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct FrameId(u64, u64, u64, usize, bool);

impl FrameId {
    fn matches(self, d: &Document) -> bool {
        self.0 == d.id && self.1 == d.preview_identity() && self.2 == d.preview_revision
    }
}

#[derive(Default)]
pub(crate) struct Confirmation {
    request: u64,
    copied: Option<(FrameId, f64)>,
}

impl Confirmation {
    pub(crate) fn visible(&self, d: &Document) -> Option<FrameId> {
        self.copied.map(|(id, _)| id).filter(|id| id.matches(d))
    }

    pub(crate) fn poll(&mut self, now: f64) -> bool {
        if self.copied.is_some_and(|(_, due)| now >= due) {
            self.copied = None;
            true
        } else {
            false
        }
    }
}

pub(crate) fn wrap_digest(wrapped: &HashSet<usize>) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let mut keys: Vec<_> = wrapped.iter().copied().collect();
    keys.sort_unstable();
    keys.hash(&mut hasher);
    hasher.finish()
}

pub(super) fn frame(
    card: El,
    k: &Kit,
    dark: bool,
    (doc_id, preview_identity, revision): (u64, u64, u64),
    copied: Option<FrameId>,
    index: usize,
    diff: bool,
    source: &str,
    language: Option<&str>,
    wrapped: bool,
) -> El {
    #[cfg(test)]
    FRAME_BUILDS.set(FRAME_BUILDS.get() + 1);
    let id = FrameId(doc_id, preview_identity, revision, index, diff);
    let source = Rc::<str>::from(source);
    let copied = copied == Some(id);
    let kind = if diff { "diff" } else { "code" };
    let button = if copied {
        IconButton::from_el(icon(k.glyph.check, 14.).color(k.c.success.icon))
    } else {
        IconButton::new(k.glyph.copy)
    };
    let label = if copied { "Copied" } else { "Copy to clipboard" };
    let button = button.on_press(TxHandler::new(move |s: &mut State, tx| {
        let Some(d) = s.active_doc().filter(|d| id.matches(d)) else {
            tx.live_only();
            return;
        };
        let payload = d.code_copy.payload(d.preview_source(), index, diff, &source);
        let request = s.code_copy.request.wrapping_add(1);
        s.code_copy.request = request;
        tx.copy_then(payload, move |s: &mut State, result, tx| {
            if s.code_copy.request != request || !s.active_doc().is_some_and(|d| id.matches(d)) {
                tx.live_only();
                return;
            }
            if result.is_ok() {
                let due = tx.clock() + 1.25;
                s.code_copy.copied = Some((id, due));
                tx.wake_at(due);
                tx.announce("Copied", LiveRegion::Polite);
            } else {
                s.status = "Could not copy to the clipboard.".into();
            }
        });
        tx.live_only();
    }))
    .variant(IconButtonVariant::GhostMuted)
    .press_on_return(true)
    .label(label)
    .help(label)
    .control_size(ControlSize::Small)
    .side(20.)
    .build(k)
    .key(format!("copy-{kind}-{doc_id}-{index}"))
    .keeps_text_selection()
    .group_opacity(if copied { 1. } else { 0. }, 1.)
    .absolute(0., 3.);

    let t = tok::theme(dark);
    let mut chrome = col()
        .key(format!("copy-frame-{kind}-{doc_id}-{index}"))
        .w_full()
        .pl(23.)
        .hover_group()
        .child(card)
        .child(button);

    if let Some(language) = language.filter(|name| !name.is_empty()) {
        chrome = chrome.child(
            text(language.to_owned())
                .key(format!("lang-{kind}-{doc_id}-{index}"))
                .font(TextStyle::new(11., 500.))
                .color(t.text_secondary)
                .a11y_hidden()
                .absolute(28., 4.),
        );
    }

    if !diff {
        let wrap_label = if wrapped {
            "Scroll horizontally"
        } else {
            "Wrap lines"
        };
        chrome = chrome.child(wrap_button(dark, doc_id, index, wrapped, wrap_label).absolute(0., 26.));
    }

    chrome
}

fn wrap_button(dark: bool, doc_id: u64, index: usize, wrapped: bool, label: &str) -> El {
    let t = tok::theme(dark);
    el()
        .key(format!("wrap-code-{doc_id}-{index}"))
        .role("button")
        .label(label)
        .help(label)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .px(4.)
        .py(2.)
        .radius(4.)
        .hover(t.hover)
        .child(text(if wrapped { "Scroll" } else { "Wrap" }).font(TextStyle::new(10., 500.)).color(t.text_secondary))
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            let Some(d) = s.active_doc_mut().filter(|d| d.id == doc_id) else {
                tx.live_only();
                return;
            };
            if !d.wrapped_code.insert(index) {
                d.wrapped_code.remove(&index);
            }
            tx.live_only();
        })
        .keeps_text_selection()
        .group_opacity(if wrapped { 1. } else { 0. }, 1.)
}

pub(super) fn diagram_frame(
    card: El,
    k: &Kit,
    (doc_id, preview_identity, revision): (u64, u64, u64),
    copied: Option<FrameId>,
    index: usize,
    source: &str,
) -> El {
    #[cfg(test)]
    FRAME_BUILDS.set(FRAME_BUILDS.get() + 1);
    let id = FrameId(doc_id, preview_identity, revision, index, false);
    let source = Rc::<str>::from(source);
    let copied_now = copied == Some(id);
    let copy_source = source.clone();
    let copy = if copied_now {
        IconButton::from_el(icon(k.glyph.check, 14.).color(k.c.success.icon))
    } else {
        IconButton::new(k.glyph.copy)
    };
    let copy_label = if copied_now { "Copied" } else { "Copy to clipboard" };
    let copy = copy
        .on_press(TxHandler::new(move |s: &mut State, tx| {
            let Some(d) = s.active_doc().filter(|d| id.matches(d)) else {
                tx.live_only();
                return;
            };
            let _ = d;
            let request = s.code_copy.request.wrapping_add(1);
            s.code_copy.request = request;
            tx.copy_then(copy_source.to_string(), move |s: &mut State, result, tx| {
                if s.code_copy.request != request || !s.active_doc().is_some_and(|d| id.matches(d)) {
                    tx.live_only();
                    return;
                }
                if result.is_ok() {
                    let due = tx.clock() + 1.25;
                    s.code_copy.copied = Some((id, due));
                    tx.wake_at(due);
                    tx.announce("Copied", LiveRegion::Polite);
                } else {
                    s.status = "Could not copy to the clipboard.".into();
                }
            });
            tx.live_only();
        }))
        .variant(IconButtonVariant::GhostMuted)
        .press_on_return(true)
        .label(copy_label)
        .help(copy_label)
        .control_size(ControlSize::Small)
        .side(20.)
        .build(k)
        .key(format!("copy-diagram-{doc_id}-{index}"))
        .keeps_text_selection()
        .group_opacity(if copied_now { 1. } else { 0. }, 1.);

    let enlarge_source = source.clone();
    let enlarge = IconButton::new(k.glyph.search)
        .on_press(TxHandler::new(move |s: &mut State, tx| {
            s.diagram_zoom = rune_kit::ZoomPan::new();
            s.diagram_size = [0., 0.];
            s.viewing_diagram = Some(enlarge_source.to_string());
            s.viewing_image = None;
            tx.live_only();
        }))
        .variant(IconButtonVariant::GhostMuted)
        .press_on_return(true)
        .label("Enlarge diagram")
        .help("Enlarge diagram")
        .control_size(ControlSize::Small)
        .side(20.)
        .build(k)
        .key(format!("zoom-diagram-{doc_id}-{index}"))
        .keeps_text_selection()
        .group_opacity(0., 1.);

    col()
        .key(format!("diagram-frame-{doc_id}-{index}"))
        .w_full()
        .pl(23.)
        .hover_group()
        .child(card)
        .child(
            row()
                .gap(4.)
                .absolute(0., 3.)
                .child(copy)
                .child(enlarge),
        )
}
