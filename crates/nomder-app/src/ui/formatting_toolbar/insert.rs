//! Native controls for explicit Markdown source insertion.
use crate::workspace::{State, formatting::Target};
use nomder_core::formatting::insert::Kind;
use rune::{El, Key, TextEdit, col, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Dialog, Field, Kit, Menu, MenuItem, TextInput};

pub(super) fn append(menu: Menu, target: Option<Target>) -> Menu {
    menu.item(MenuItem::new("Insert link…").key("format-menu-insert-link").close_on_select(false)
        .on_select_tx(move |s: &mut State, tx| {
            if let Some(target) = target { s.begin_insert(target, Kind::Link, tx); }
        }))
        .item(MenuItem::new("Insert image…").key("format-menu-insert-image").close_on_select(false)
            .on_select_tx(move |s: &mut State, tx| {
                if let Some(target) = target { s.begin_insert(target, Kind::Image, tx); }
            }))
        .item(MenuItem::new("Insert horizontal rule").key("format-menu-insert-rule").close_on_select(false)
            .on_select_tx(move |s: &mut State, tx| {
                if let Some(target) = target { s.insert_rule(target, tx); }
            }))
}

pub(super) fn dialog(s: &State, k: &Kit, overlays: &mut Vec<El>) {
    let Some(draft) = s.insertion_dialog() else { return };
    let serial = draft.serial;
    let form = &s.formatting.insert;
    let (title, label, hint) = match draft.kind {
        Kind::Link => (
            "Insert link", "Link text",
            "Use an HTTPS address or a relative file path. Nomder does not open local links from the preview.",
        ),
        Kind::Image => (
            "Insert image", "Alt text (optional)",
            "The dialog does not load images. After insertion, the preview may load an HTTPS image if remote images are enabled.",
        ),
    };
    let field = |key: &str, label: &str, placeholder: &str, edit: &TextEdit,
                 bind: fn(&mut State) -> &mut TextEdit| {
        Field::new().label(label).control(
            TextInput::new(edit).width(None).label(label).placeholder(placeholder).on_edit(bind)
                .on_key_preview(move |s: &mut State, event, tx| {
                    if event.key == Key::Enter && !s.formatting.insert.label.is_composing()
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
    if draft.has_directory() {
        body = body.child(row().w_full().child(
            Button::new("Choose local file…").variant(ButtonVariant::Outline).control_size(ControlSize::Regular)
                .disabled(s.file_picker_is_open()).on_press(move |s: &mut State, tx: &mut rune::Tx| s.browse_insert_file(serial, tx))
                .build(k).key("format-insert-browse"),
        ));
    } else {
        body = body.child(text("Save this document to insert a local file.")
            .font(k.ty.small).color(k.c.text_muted).w_full().wrap());
    }
    if let Some(error) = form.error {
        body = body.child(text(error).key("format-insert-error").role("status")
            .font(k.ty.small).color(k.c.danger.fg).w_full().wrap());
    }
    Dialog::new("format-insert", title).width(450.).fit().body_padded(true).body_scrollable(true)
        .click_outside(false).open(true).focus_return("input")
        .on_close_tx(move |s: &mut State, tx: &mut rune::Tx| s.cancel_insert(serial, tx))
        .child(body)
        .footer(row().gap(6.)
            .child(Button::new("Cancel").variant(ButtonVariant::Outline).control_size(ControlSize::Large)
                .on_press(move |s: &mut State, tx: &mut rune::Tx| s.cancel_insert(serial, tx)).build(k)
                .key("format-insert-cancel").min_w(76.))
            .child(Button::new("Insert").variant(ButtonVariant::Submit).control_size(ControlSize::Large)
                .disabled(s.file_picker_is_open()).on_press(move |s: &mut State, tx: &mut rune::Tx| s.submit_insert(serial, tx))
                .build(k).key("format-insert-submit").min_w(76.)))
        .build(k, overlays);
}
