//! Native controls for explicit Markdown source insertion.
use crate::workspace::{State, modal::ModalCloseReason};
use nomder_core::formatting::insert::Kind;
use rune::{El, Key, TextEdit, col, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Field, Kit, TextInput};

pub(super) fn dialog(s: &State, k: &Kit, overlays: &mut Vec<El>) {
    let Some(draft) = s.insertion_dialog() else { return };
    let serial = draft.serial;
    let form = &s.formatting.insert;
    let editing=draft.editing_live_image();
    let stale = s.stale_insert_form(serial);
    let (title, label, hint) = if editing{
        ("Edit image", "Alt text (optional)",
         "Changes apply to this image reference only. Existing titles and surrounding Markdown are preserved. No image file is modified.")
    }else{match draft.kind {
        Kind::Link => (
            "Insert link", "Link text",
            "Use an HTTPS address or a relative file path. Nomder does not open local links from the preview.",
        ),
        Kind::Image => (
            "Insert image", "Alt text (optional)",
            "The dialog does not load images. After insertion, the preview may load an HTTPS image if remote images are enabled.",
        ),
    }};
    let field = |key: &str, label: &str, placeholder: &str, edit: &TextEdit,
                 bind: fn(&mut State) -> &mut TextEdit| {
        Field::new().label(label).control(
            TextInput::new(edit).width(None).label(label).placeholder(placeholder).on_edit(bind)
                .on_key_preview(move |s: &mut State, event, tx| {
                    if event.key == Key::Enter && !s.stale_insert_form(serial)
                        && !s.formatting.insert.label.is_composing()
                        && !s.formatting.insert.destination.is_composing()
                    {
                        s.submit_insert(serial, tx);
                        true
                    } else { false }
                }).build(k).key(key.to_owned()),
        ).build(k)
    };
    let mut body = col().w_full().gap(8.)
        .child(field("format-insert-label", label, "", &form.label, |s| &mut s.formatting.insert.label))
        .child(field("format-insert-destination", "Destination", "https://… or assets/file",
            &form.destination, |s| &mut s.formatting.insert.destination))
        .child(text(hint).key("format-insert-hint").font(k.ty.small).color(k.c.text_muted).w_full().wrap());
    if stale{
        let msg = if editing {
            "The document changed. Copy your draft if needed, cancel, then reopen the image."
        } else {
            "The document changed. Copy your draft if needed, cancel, then reopen the dialog."
        };
        body=body.child(text(msg)
            .key("format-insert-stale").role("status").font(k.ty.small).color(k.c.danger.fg).w_full().wrap());
    }else if editing{
        body=body.child(text("Use an HTTPS address or an existing image path relative to this document.")
            .font(k.ty.small).color(k.c.text_muted).w_full().wrap());
    }else if draft.has_directory() {
        body = body.child(row().w_full().child(
            Button::new("Choose local file…").variant(ButtonVariant::Outline).control_size(ControlSize::Regular)
                .disabled(s.file_picker_is_open()||stale).on_press(move |s: &mut State, tx: &mut rune::Tx| s.browse_insert_file(serial, tx))
                .build(k).key("format-insert-browse"),
        ));
    } else {
        body = body.child(text("Save this document to insert a local file.")
            .font(k.ty.small).color(k.c.text_muted).w_full().wrap());
    }
    if let Some(error) = form.error.as_deref() {
        body = body.child(text(error).key("format-insert-error").role("status")
            .font(k.ty.small).color(k.c.danger.fg).w_full().wrap());
    }
    crate::ui::overlay::dialog("format-insert", title, crate::ui::overlay::DialogSize::Normal).body_padded(true).body_scrollable(true)
        .click_outside(false).open(true).focus_return("input")
        .on_close_tx(move |s: &mut State, tx: &mut rune::Tx| s.cancel_insert_with_reason(serial, ModalCloseReason::Escape, tx))
        .child(body)
        .footer(row().gap(6.)
            .child(Button::new("Cancel").variant(ButtonVariant::Outline).control_size(ControlSize::Large)
                .on_press(move |s: &mut State, tx: &mut rune::Tx| s.cancel_insert(serial, tx)).build(k)
                .key("format-insert-cancel").min_w(76.))
            .child(Button::new(if editing{"Apply changes"}else{"Insert"}).variant(ButtonVariant::Submit).control_size(ControlSize::Large)
                .disabled(s.file_picker_is_open()||stale).on_press(move |s: &mut State, tx: &mut rune::Tx| s.submit_insert(serial, tx))
                .build(k).key("format-insert-submit").min_w(76.)))
        .build(k, overlays);
}
