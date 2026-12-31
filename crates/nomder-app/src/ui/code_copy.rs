use super::code_fold::Display;
use crate::workspace::{Document, State};
use rune::{El, LiveRegion, Tx, TxHandler, col, icon, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Kit, headless::Disclosure};
use std::{cell::Cell, rc::Rc};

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

    /// True while a copy confirmation timer is armed (content-free).
    pub(crate) fn copied_active(&self) -> bool {
        self.copied.is_some()
    }
}

/// Pilot slot for the code-copy confirmation (#199): polled every tick, so it is a
/// split slot whose steady-state polls do not bump its tracked version.
static CODE_COPY: crate::state_slots::Slot<Confirmation> =
    crate::state_slots::Slot::new_untracked_mut();

pub(crate) fn initial_slots() -> crate::state_slots::StateSlots {
    let mut slots = crate::state_slots::StateSlots::new();
    slots.register(&CODE_COPY, Confirmation::default());
    super::overlay::register_toast_slots(&mut slots);
    super::narrow::register_slots(&mut slots);
    super::motion::register_slots(&mut slots);
    super::theme::material::register_slots(&mut slots);
    crate::workspace::search_index::register_slots(&mut slots);
    crate::workspace::residency::register_slots(&mut slots);
    crate::workspace::incremental_md::register_slots(&mut slots);
    crate::startup::register_slots(&mut slots);
    crate::workspace::multi_caret::register_slots(&mut slots);
    crate::poll_cadence::register_slots(&mut slots);
    crate::diag_bundle::job::register_slots(&mut slots);
    slots
}

impl State {
    /// Tracked read of the window's code-copy confirmation.
    pub(crate) fn code_copy(&self) -> &Confirmation {
        self.slots.get(&CODE_COPY)
    }

    /// Tracked write of the code-copy confirmation.
    pub(crate) fn code_copy_mut(&mut self) -> &mut Confirmation {
        self.slots.get_mut(&CODE_COPY)
    }

    /// Per-tick expiry poll. Polling does not bump the slot version; only an actual
    /// expiry marks the slot changed.
    pub(crate) fn poll_code_copy(&mut self, now: f64) -> bool {
        let changed = self.slots.poll_mut(&CODE_COPY).poll(now);
        if changed {
            self.slots.touch(&CODE_COPY);
        }
        changed
    }
}

pub(super) fn frame(
    card: El,
    k: &Kit,
    (doc_id, preview_identity, revision): (u64, u64, u64),
    copied: Option<FrameId>,
    index: usize,
    diff: bool,
    source: &str,
    language: Option<&str>,
    fold: Display,
    wrapped: Option<bool>,
) -> El {
    #[cfg(test)]
    FRAME_BUILDS.set(FRAME_BUILDS.get() + 1);
    let id = FrameId(doc_id, preview_identity, revision, index, diff);
    let source = Rc::<str>::from(source);
    let for_fold = Rc::clone(&source);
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
        let request = s.code_copy_mut().request.wrapping_add(1);
        s.code_copy_mut().request = request;
        tx.copy_then(payload, move |s: &mut State, result, tx| {
            if s.code_copy().request != request || !s.active_doc().is_some_and(|d| id.matches(d)) {
                tx.live_only();
                return;
            }
            if result.is_ok() {
                let due = tx.clock() + 1.25;
                s.code_copy_mut().copied = Some((id, due));
                tx.wake_at(due);
                tx.announce("Copied", LiveRegion::Polite);
            } else {
                crate::state_slots::AppFeedback::show_status(s, "Could not copy to the clipboard.".into());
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
    .group_opacity(if copied || fold == Display::Folded { 1. } else { 0. }, 1.)
    .absolute(0., 3.);

    let expanded = fold != Display::Folded;
    let title = match language.filter(|lang| !lang.is_empty()) {
        Some(lang) => lang.chars().filter(|ch| !ch.is_control()).take(48).collect::<String>(),
        None => "Code".into(),
    };
    let help = match fold {
        Display::Expanded => "Collapse code block",
        Display::Folded => "Expand code block",
        Display::RevealedByFind => "Code block expanded to show a search result",
    };
    let fold_key = format!("fold-{kind}-{doc_id}-{index}");
    let at = fold_key.clone();
    let glyph = if expanded { k.glyph.chevron_down } else { k.glyph.caret_right };
    let trigger = k.focus_ring(row().w_full().min_w(0.).h(26.).center_y()
        .gap(6.).px(6.).radius(4.).hover_fill(k.c.bg_base)
        .keeps_text_selection().help(help)
        .child(icon(glyph, 12.).color(k.c.icon_weaker).a11y_hidden())
        .child(text(title).font(rune::tok::type_::LABEL).color(k.c.icon_muted)
            .truncate().selectable(false).a11y_hidden()), 1., -1.);
    let (trigger, content) = Disclosure::new(fold_key.clone(), expanded)
        .trigger_key(fold_key)
        .label(help)
        .disabled(fold == Display::RevealedByFind)
        .trigger(trigger)
        .content_with(|| col().w_full().min_w(0.).child(card))
        .on_toggle_tx(move |s: &mut State, tx| toggle(s, tx, id, &for_fold, &at))
        .build_parts();
    let header = if let Some(wrapped) = wrapped {
        let action = if wrapped { "Scroll" } else { "Wrap" };
        let help = if wrapped { "Scroll code horizontally" } else { "Wrap long code lines" };
        let anchor = format!("fold-{kind}-{doc_id}-{index}");
        let wrap = Button::new(action).variant(ButtonVariant::GhostMuted)
            .control_size(ControlSize::Small).help(help).press_on_return(true)
            .on_press(TxHandler::new(move |s: &mut State, tx| {
                if let Some(d) = s.active_doc_mut().filter(|d| id.matches(d)) {
                    if d.code_blocks.toggle_wrap(id.2, id.3) {
                        keep_frame_anchor(tx, id, &anchor);
                    } else {
                        s.status = "Too many wrapped code blocks. Restore horizontal scrolling on one to continue.".into();
                    }
                } else { tx.live_only(); }
            }))
            .build(k).key(format!("wrap-{kind}-{doc_id}-{index}"))
            .keeps_text_selection();
        row().w_full().min_w(0.).h(26.).center_y().child(trigger.w(0.).grow(1.)).child(wrap)
    } else { trigger };
    let mut frame = col()
        .key(format!("copy-frame-{kind}-{doc_id}-{index}"))
        .w_full()
        .min_w(0.)
        .pl(23.)
        .hover_group()
        .child(header);
    if let Some(content) = content {
        frame = frame.child(content);
    }
    frame.child(button)
}

fn toggle(s: &mut State, tx: &mut Tx, id: FrameId, shown: &str, trigger_key: &str) {
    let Some(d) = s.active_doc_mut().filter(|d| id.matches(d)) else {
        tx.live_only();
        return;
    };
    let source = d.code_copy.verified_body_range(d.preview_source(), id.3, id.4, shown);
    if !d.code_blocks.toggle(id.2, (id.3, id.4), source) {
        s.status = "Too many collapsed code blocks. Expand one to continue.".into();
        return;
    }
    keep_frame_anchor(tx, id, trigger_key);
}

fn keep_frame_anchor(tx: &mut Tx, id: FrameId, trigger_key: &str) {
    // Keep the clicked header in place while its internal body height changes.
    // This is a keyed presentation anchor, not an edit or session update.
    let viewport_y = Rc::new(Cell::new(None));
    let capture = Rc::clone(&viewport_y);
    tx.read_layout(format!("scroll-{}", id.0), move |_: &mut State, rect, _| {
        capture.set(rect.map(|r| r[1]));
    });
    let anchor = trigger_key.to_owned();
    tx.read_layout(anchor.clone(), move |s: &mut State, rect, tx| {
        if s.active_doc().is_some_and(|d| id.matches(d))
            && let (Some(rect), Some(y)) = (rect, viewport_y.get())
        {
            tx.scroll_key_to(anchor, (rect[1] - y).max(0.));
        }
    });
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
            let request = s.code_copy_mut().request.wrapping_add(1);
            s.code_copy_mut().request = request;
            tx.copy_then(copy_source.to_string(), move |s: &mut State, result, tx| {
                if s.code_copy().request != request || !s.active_doc().is_some_and(|d| id.matches(d)) {
                    tx.live_only();
                    return;
                }
                if result.is_ok() {
                    let due = tx.clock() + 1.25;
                    s.code_copy_mut().copied = Some((id, due));
                    tx.wake_at(due);
                    tx.announce("Copied", LiveRegion::Polite);
                } else {
                    crate::state_slots::AppFeedback::show_status(s, "Could not copy to the clipboard.".into());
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
    let trigger_key = format!("zoom-diagram-{doc_id}-{index}");
    let trigger_key_cb = trigger_key.clone();
    let enlarge = IconButton::new(k.glyph.search)
        .on_press(TxHandler::new(move |s: &mut State, tx| {
            s.open_diagram_viewer(enlarge_source.to_string(), trigger_key_cb.clone(), tx);
        }))
        .variant(IconButtonVariant::GhostMuted)
        .press_on_return(true)
        .label("Enlarge diagram")
        .help("Enlarge diagram")
        .control_size(ControlSize::Small)
        .side(20.)
        .build(k)
        .key(trigger_key)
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
