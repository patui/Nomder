//! Native display-formula presentation and explicit TeX draft.
//! Only the public Rune Markdown renderer and existing local math worker are
//! used. An unresolved/unsupported TeX body remains Rune's real raw fallback.
use crate::workspace::{State,live_edit::{InputTarget,MathTarget,math_diag}};
use nomder_core::live_edit::MathObject;
use rune::{El,TextStyle,col,row,text};
use rune_kit::{Kit,Markdown,markdown::MarkdownStyle};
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
    let edit=super::controls::button(format!("live-math-edit-{start}"),"Edit formula",s.is_dark(),move|s,tx|s.begin_live_body_edit(target,tx))
        .label("Edit formula TeX").py(3.).px(7.);
    let source=super::controls::button(format!("live-math-source-{start}"),"Source",s.is_dark(),move|s,tx|s.open_live_body_source(target,tx))
        .label("Open exact formula Markdown in Source").py(3.).px(7.);
    let remove=super::controls::button(format!("live-math-remove-{start}"),"Remove",s.is_dark(),move|s,tx|s.remove_live_body(target,tx))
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
