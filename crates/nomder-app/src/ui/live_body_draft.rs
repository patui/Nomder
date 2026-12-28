//! Shared native private draft presentation; one state/input owner for
//! editable source bodies. Existing Math keys and interaction are preserved.
use crate::workspace::{State, live_edit::draft_body_key};
use nomder_core::live_edit::BodyClass;
use rune::{Autocapitalize, El, TextStyle, TextSubstitutions, col, row, text, text_input};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit};

struct Keys {
    dialog: &'static str,
    scroll: &'static str,
    stale: &'static str,
    error: &'static str,
    cancel: &'static str,
    submit: &'static str,
}
impl Keys {
    fn for_class(class: BodyClass) -> Self {
        match class {
            BodyClass::Math => Self {
                dialog:"live-math-draft",scroll:"live-math-draft-scroll",
                stale:"live-math-draft-stale",error:"live-math-draft-error",
                cancel:"live-math-draft-cancel",submit:"live-math-draft-submit",
            },
            BodyClass::Mermaid => Self {
                dialog:"live-mermaid-draft",scroll:"live-mermaid-draft-scroll",
                stale:"live-mermaid-draft-stale",error:"live-mermaid-draft-error",
                cancel:"live-mermaid-draft-cancel",submit:"live-mermaid-draft-submit",
            },
        }
    }
}

pub(super) fn draft_dialog(s:&State,k:&Kit,overlays:&mut Vec<El>) {
    let Some(form)=s.body_draft()else{return};
    let serial=form.serial;
    let class=form.class();
    let keys=Keys::for_class(class);
    let stale=s.stale_body_draft(serial);
    let inserting=form.inserting();
    let multiline=form.multiline(s);
    let (title,label,field_label,hint,stale_message)=match class {
        BodyClass::Math=>(
            if inserting{"Insert formula"}else{"Edit formula"},"TeX","Formula TeX",
            if multiline{"Enter TeX without the Markdown delimiter lines. The original delimiters stay unchanged."}
                else{"This formula uses a single Markdown line. Keep the TeX on one line."},
            "The document changed. Copy your draft if needed, cancel, then reopen the formula.",
        ),
        BodyClass::Mermaid=>(
            if inserting{"Insert diagram"}else{"Edit diagram"},"Mermaid source","Mermaid source",
            "Enter Mermaid syntax without the Markdown fence lines. The original fence stays unchanged.",
            "The document changed. Copy your draft if needed, cancel, then reopen the diagram.",
        ),
    };
    let font=TextStyle::new(k.text_size(14.),400.).mono().lh(k.text_size(21.));
    let input=text_input(&form.body,font).key(draft_body_key(class)).label(field_label).autofocus()
        .w_full().min_h(90.).color(k.c.text_base).caret(k.c.text_base,k.selection())
        .dir(rune::Direction::Ltr).wrap_greedy().line_home_end(true).indent_with_tab(false)
        .autocapitalize(Autocapitalize::None).autocorrect(false).text_substitutions(TextSubstitutions::NONE)
        .multi_caret_click(rune::MultiCaretClick::Off).return_inserts_newline(true)
        .on_edit_opt(move|s:&mut State|s.body_draft_input(serial))
        .on_input_key(move|s:&mut State,ev,tx|{
            if ev.key==rune::Key::Enter&&(ev.mods.cmd||ev.mods.ctrl)&&!ev.mods.alt&&!ev.mods.shift
                &&s.body_draft().is_some_and(|d|d.serial==serial&&!d.body.is_composing()){
                s.submit_live_body(serial,tx);return true
            }
            false
        });
    let mut body=col().w_full().gap(8.)
        .child(text(label).font(k.ty.small).color(k.c.text_base))
        .child(col().key(keys.scroll).w_full().min_h(105.).max_h(if class==BodyClass::Math{185.}else{250.})
            .scroll(rune::ScrollSpec{stick_bottom:false})
            .fill(k.c.layer_01).radius(5.).px(8.).py(5.).child(input))
        .child(text(hint).font(k.ty.small).color(k.c.text_muted).w_full().wrap());
    if stale{
        body=body.child(text(stale_message).key(keys.stale).role("status").font(k.ty.small).color(k.c.danger.fg).w_full().wrap());
    }else if let Some(error)=form.error{
        body=body.child(text(error).key(keys.error).role("status").font(k.ty.small).color(k.c.danger.fg).w_full().wrap());
    }
    super::overlay::dialog(keys.dialog,title,if class==BodyClass::Math{super::overlay::DialogSize::Medium}else{super::overlay::DialogSize::Wide}).body_padded(true).body_scrollable(true)
        .click_outside(false).open(true).focus_return("input")
        .on_close_tx(move|s:&mut State,tx:&mut rune::Tx|s.cancel_live_body(serial,tx))
        .child(body)
        .footer(row().gap(6.)
            .child(Button::new("Cancel").variant(ButtonVariant::Outline).control_size(ControlSize::Large)
                .on_press(move|s:&mut State,tx:&mut rune::Tx|s.cancel_live_body(serial,tx)).build(k).key(keys.cancel).min_w(76.))
            .child(Button::new(if inserting{"Insert"}else{"Apply changes"}).variant(ButtonVariant::Submit).control_size(ControlSize::Large)
                .disabled(stale||form.body.is_composing())
                .on_press(move|s:&mut State,tx:&mut rune::Tx|s.submit_live_body(serial,tx)).build(k).key(keys.submit).min_w(76.)))
        .build(k,overlays);
}
