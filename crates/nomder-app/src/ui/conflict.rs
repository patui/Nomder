use super::controls::button;
use crate::workspace::State;
use rune::{
    El, col, el, row, text,
    tok::{self, type_},
};

pub(super) fn banner(s: &State, width: f32) -> Option<El> {
    let d = s.active_doc()?;
    if s.pending_close.is_some() {
        return None;
    }
    // The first IME preedit is not a dirty canonical document. Surface an
    // external replacement without moving focus or presenting destructive
    // actions while this transient edit is still owned by the native field.
    if d.disk_changed && d.mode == crate::workspace::Mode::Live && d.live_guarded() {
        let composing = d.live.as_ref().is_some_and(|l| l.field.is_composing());
        let note = if composing && (!s.autosave || s.drafts.is_none()) {
            "File changed on disk. Local recovery is unavailable. Finish composing to copy your input, or cancel to load the newer file."
        } else if composing && d.dirty() {
            "File changed on disk. Finish composing to keep your local input, or cancel composition to review your earlier edits."
        } else if composing {
            "File changed on disk. Finish composing to keep your local input, or cancel to load the newer file."
        } else {
            "File changed on disk. Copy or discard the unapplied input before resolving the change."
        };
        let t = super::theme::tok_for(s);
        return Some(
            col()
                .key("external-conflict")
                .w_full()
                .px(12.)
                .py(6.)
                .fill(t.card)
                .child(
                    text(note)
                        .key("live-conflict-guard")
                        .font(type_::LABEL)
                        .color(t.text)
                        .wrap(),
                ),
        );
    }
    if !d.has_disk_conflict() {
        return None;
    }
    let t = super::theme::tok_for(s);
    let shell = col()
        .key("external-conflict")
        .w_full()
        .fill(t.card)
        .child(el().w_full().h(1.).fill(t.card_border));
    let controls = || row().gap(6.).items_center();
    let options = || {
        controls()
            .child(
                button(
                    "conflict-save-as",
                    "Save As…",
                    s.is_dark(),
                    State::begin_conflict_copy,
                )
                .fill(t.hover),
            )
            .child(button(
                "conflict-reload",
                "Reload Disk Version…",
                s.is_dark(),
                State::begin_conflict_reload,
            ))
    };
    if let Some(ticket) = s.conflict_actions.reload().cloned() {
        let confirmation =
            "Reload from disk? Your edits will be kept as a separate recovery draft.";
        let actions = controls()
            .child(
                button("conflict-keep-editing", "Keep Editing", s.is_dark(), |s, tx| {
                    s.cancel_conflict_reload(tx);
                })
                .fill(t.hover),
            )
            .child(button(
                "conflict-confirm-reload",
                "Reload Disk Version",
                s.is_dark(),
                move |s, tx| {
                    s.confirm_conflict_reload(&ticket, tx);
                },
            ));
        let label = text(confirmation).font(type_::LABEL).color(t.text);
        return Some(
            shell.child(
                col()
                    .key("conflict-reload-confirmation")
                    .w_full()
                    .px(12.)
                    .py(6.)
                    .gap(4.)
                    .child(label.w_full().wrap())
                    .child(row().w_full().child(el().grow(1.)).child(actions)),
            ),
        );
    }
    let message = text("File changed on disk. Your edits are still here.")
        .font(type_::LABEL)
        .color(t.text);
    let content = if width < 590. {
        col()
            .w_full()
            .px(12.)
            .py(4.)
            .gap(4.)
            .child(message.w_full().wrap())
            .child(row().w_full().child(el().grow(1.)).child(options()))
    } else {
        row()
            .w_full()
            .px(12.)
            .py(4.)
            .gap(8.)
            .items_center()
            .child(message.grow(1.).min_w(0.).truncate())
            .child(options())
    };
    Some(shell.child(content))
}
