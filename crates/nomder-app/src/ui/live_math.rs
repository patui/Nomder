//! Native display-formula presentation and explicit TeX draft.
//! Only the public Rune Markdown renderer and existing local math worker are
//! used. An unresolved/unsupported TeX body remains Rune's real raw fallback.
use crate::workspace::{State,live_edit::{InputTarget,MathTarget,math_diag}};
use nomder_core::live_edit::MathObject;
use rune::{El,TextStyle,TextSubstitutions,Autocapitalize,col,row,text,text_input};
use rune_kit::{Kit,Markdown,Dialog,Button,ButtonVariant,ControlSize,markdown::MarkdownStyle};
use std::cell::RefCell;

#[derive(Default)]
pub(crate) struct LayoutState{
    observed:RefCell<(u64,Vec<(usize,u64)>)>,
}
impl LayoutState{
    pub(crate) fn epoch(&self)->u64{self.observed.borrow().0}
    fn observe(&self,items:Vec<(usize,u64)>){
        let mut old=self.observed.borrow_mut();
        if old.1!=items{old.0=old.0.wrapping_add(1);old.1=items;}
    }
}
fn object(s:&State,k:&Kit,target:MathTarget,m:&MathObject,base:TextStyle,ordinal:usize)->(El,u64){
    let start=m.source.start;
    // The Rune render cache may share a TeX raster; this row and every action
    // are separately addressed to the mounted canonical source identity.
    let render_key=format!("live-math-render-{}-{}-{start}",target.input.doc,target.model);
    let generation=rune_kit::math::version(&render_key);
    let style=MarkdownStyle::from_kit(k).body_font(base).text(k.c.text_base)
        .paragraph_margin(0.,0.).code_margin(0.,0.);
    let rendered=rune_kit::math::collect(&render_key,||{
        Markdown::new(m.source_snapshot()).key(render_key.clone())
            .dialect(super::preview::dialect()).selectable(false).scroll_wide(true).wrap_code(true)
            .render(&style)
    });
    // The public version is only a pending completion generation. Do not
    // infer Ready/Failed or invent a bitmap. Rune itself supplies the raw
    // code card until/unless its native formula raster is actually ready.
    math_diag::render(target.model,target.revision,ordinal,start,generation);
    let edit=super::controls::button(format!("live-math-edit-{start}"),"Edit formula",s.dark,move|s,tx|s.begin_live_math_edit(target,tx))
        .label("Edit formula TeX").py(3.).px(7.);
    let source=super::controls::button(format!("live-math-source-{start}"),"Source",s.dark,move|s,tx|s.open_live_math_source(target,tx))
        .label("Open exact formula Markdown in Source").py(3.).px(7.);
    let remove=super::controls::button(format!("live-math-remove-{start}"),"Remove",s.dark,move|s,tx|s.remove_live_math(target,tx))
        .label("Remove this formula").py(3.).px(7.);
    // Put actions above tall or scrollable output. Keep horizontal scrolling
    // of the native formula independent; never hijack it with an edit press.
    let host=col().key(format!("live-math-{start}")).w_full().min_w(0.).gap(4.).py(4.).instant_changes()
        .child(row().key(format!("live-math-actions-{start}")).w_full().gap(4.).items_center()
            .child(edit).child(source).child(remove))
        .child(col().key(format!("live-math-presentation-{start}")).w_full().min_w(0.)
            .child(rendered))
        .help("Native display formula. TeX is shown while rendering or if it is unsupported.");
    (host,generation)
}
pub(super) fn attach(s:&State,k:&Kit,input:InputTarget,base:TextStyle,mut field:El)->El{
    let Some(d)=s.active_doc().filter(|d|input.matches(d))else{return field};
    let Some(l)=d.live.as_ref()else{return field};
    let mut observed=Vec::new();
    for (ordinal,m) in l.view.math_objects.iter().enumerate(){
        if let Some(t)=MathTarget::bind(d,m){
            let (el,generation)=object(s,k,t,m,base,ordinal);
            field=field.line_widget_auto(m.anchor,el);
            observed.push((m.source.start,generation));
        }else{
            field=field.line_widget_auto(m.anchor,text("Formula unavailable during document refresh").font(k.ty.small).color(k.c.text_muted).wrap());
        }
    }
    l.math_layout.observe(observed);
    field
}
pub(super) fn draft_dialog(s:&State,k:&Kit,overlays:&mut Vec<El>){
    let Some(form)=s.math_draft()else{return};
    let serial=form.serial;
    let stale=s.stale_math_draft(serial);
    let inserting=form.inserting();
    let multiline=form.multiline(s);
    let title=if inserting{"Insert formula"}else{"Edit formula"};
    let font=TextStyle::new(k.text_size(14.),400.).mono().lh(k.text_size(21.));
    let input=text_input(&form.body,font).key("live-math-draft-body").label("Formula TeX").autofocus()
        .w_full().min_h(90.).color(k.c.text_base).caret(k.c.text_base,k.selection())
        .dir(rune::Direction::Ltr).wrap_greedy().line_home_end(true).indent_with_tab(false)
        .autocapitalize(Autocapitalize::None).autocorrect(false).text_substitutions(TextSubstitutions::NONE)
        .multi_caret_click(rune::MultiCaretClick::Off).return_inserts_newline(true)
        .on_edit_opt(move|s:&mut State|s.math_draft_input(serial))
        .on_input_key(move|s:&mut State,ev,tx|{
            if ev.key==rune::Key::Enter&&(ev.mods.cmd||ev.mods.ctrl)&&!ev.mods.alt&&!ev.mods.shift
                &&s.math_draft().is_some_and(|d|d.serial==serial&&!d.body.is_composing()){
                s.submit_live_math(serial,tx);return true
            }
            false
        });
    let hint=if multiline{"Enter TeX without the Markdown delimiter lines. The original delimiters stay unchanged."}
        else{"This formula uses a single Markdown line. Keep the TeX on one line."};
    let mut body=col().w_full().gap(8.)
        .child(text("TeX").font(k.ty.small).color(k.c.text_base))
        .child(col().key("live-math-draft-scroll").w_full().min_h(105.).max_h(185.).scroll(rune::ScrollSpec{stick_bottom:false})
            .fill(k.c.layer_01).radius(5.).px(8.).py(5.).child(input))
        .child(text(hint).font(k.ty.small).color(k.c.text_muted).w_full().wrap());
    if stale{
        body=body.child(text("The document changed. Copy your draft if needed, cancel, then reopen the formula.")
            .key("live-math-draft-stale").role("status").font(k.ty.small).color(k.c.danger.fg).w_full().wrap());
    }else if let Some(error)=form.error{
        body=body.child(text(error).key("live-math-draft-error").role("status").font(k.ty.small).color(k.c.danger.fg).w_full().wrap());
    }
    Dialog::new("live-math-draft",title).width(520.).fit().body_padded(true).body_scrollable(true)
        .click_outside(false).open(true).focus_return("input")
        .on_close_tx(move|s:&mut State,tx:&mut rune::Tx|s.cancel_live_math(serial,tx))
        .child(body)
        .footer(row().gap(6.)
            .child(Button::new("Cancel").variant(ButtonVariant::Outline).control_size(ControlSize::Large)
                .on_press(move|s:&mut State,tx:&mut rune::Tx|s.cancel_live_math(serial,tx)).build(k).key("live-math-draft-cancel").min_w(76.))
            .child(Button::new(if inserting{"Insert"}else{"Apply changes"}).variant(ButtonVariant::Submit).control_size(ControlSize::Large)
                .disabled(stale||form.body.is_composing())
                .on_press(move|s:&mut State,tx:&mut rune::Tx|s.submit_live_math(serial,tx)).build(k).key("live-math-draft-submit").min_w(76.)))
        .build(k,overlays);
}
