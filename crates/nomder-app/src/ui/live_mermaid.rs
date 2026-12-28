//! Real native diagram scene presentation using fixed Rune's public API.
//! The renderer is not a source editor and never writes Markdown bytes.
use crate::workspace::{State, live_edit::{InputTarget, BodyTarget, diagram_diag::{self, RenderState}}};
use nomder_core::live_edit::DiagramObject;
use rune::{El, TextStyle, col, row, text};
use rune_kit::{Kit, markdown::MarkdownStyle};
use std::cell::RefCell;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Signature {
    start: usize,
    state: RenderState,
    size: [u32; 2],
}
#[derive(Default)]
pub(crate) struct LayoutState {
    observed: RefCell<(u64,Vec<Signature>)>,
}
impl LayoutState {
    pub(crate) fn epoch(&self)->u64 { self.observed.borrow().0 }
    fn observe(&self,items:Vec<Signature>) {
        let mut old=self.observed.borrow_mut();
        if old.1!=items {
            old.0=old.0.wrapping_add(1);
            old.1=items;
        }
    }
}
fn object(
    s:&State,k:&Kit,target:BodyTarget,m:&DiagramObject,base:TextStyle,ordinal:usize,width:f32,
)->(El,Signature) {
    let start=m.source.start;
    let style=MarkdownStyle::from_kit(k).body_font(base).diagram_font(base).text(k.c.text_base);
    let usable=(width-16.).max(110.);
    // Rune has its own bounded native scene cache. Use its exact real
    // Drawing point geometry; never infer a diagram from syntax/labels.
    let rendered=rune_kit::mermaid::try_drawing(m.body_text(),&style,usable);
    let (state,size,content)=match rendered {
        Ok(d) if d.size.iter().all(|x|x.is_finite()&&*x>0.) => {
            let size=d.size;
            let figure=d.el.key(format!("live-mermaid-picture-{startv}",startv=start))
                .instant_changes().instant_entrances();
            let drawing=if size[0]>usable {
                row().key(format!("live-mermaid-scroll-{start}")).w_full().min_w(0.).scroll_x()
                    .child(figure)
            } else {
                col().w_full().min_w(0.).center().child(figure)
            };
            (RenderState::Native,Some(size),col().key(format!("live-mermaid-presentation-{start}"))
                .w_full().min_w(0.).padding(7.).radius(5.).fill(d.surface).border(1.,d.surface_border).child(drawing))
        }
        result => {
            let state=match result { Err(e)=>RenderState::error(&e),Ok(_)=>RenderState::Layout };
            // Explicit native fallback: retain exact original token on screen
            // and canonical edit entry. Never reuse a stale rendered diagram.
            (state,None,col().key(format!("live-mermaid-fallback-{start}")).w_full().min_w(0.)
                .gap(4.).padding(8.).radius(5.).fill(k.c.layer_01)
                .child(text(state.message()).key(format!("live-mermaid-state-{start}")).role("status").font(k.ty.small).color(k.c.text_muted).w_full().wrap())
                .child(text(m.source_snapshot()).key(format!("live-mermaid-fallback-source-{start}")).font(base.mono()).color(k.c.text_base).w_full().wrap()))
        }
    };
    diagram_diag::render(target.model,target.revision,ordinal,start,state,size);
    let edit=super::controls::button(format!("live-mermaid-edit-{start}"),"Edit diagram",s.is_dark(),move|s,tx|s.begin_live_body_edit(target,tx))
        .label("Edit Mermaid diagram source").py(3.).px(7.);
    let source=super::controls::button(format!("live-mermaid-source-{start}"),"Source",s.is_dark(),move|s,tx|s.open_live_body_source(target,tx))
        .label("Open exact Mermaid Markdown in Source").py(3.).px(7.);
    let remove=super::controls::button(format!("live-mermaid-remove-{start}"),"Remove",s.is_dark(),move|s,tx|s.remove_live_body(target,tx))
        .label("Remove this diagram").py(3.).px(7.);
    let host=col().key(format!("live-mermaid-{start}")).w_full().min_w(0.).gap(4.).py(4.)
        .instant_changes().instant_entrances()
        .child(row().key(format!("live-mermaid-actions-{start}")).w_full().gap(4.).items_center()
            .child(edit).child(source).child(remove))
        .child(content)
        .help("Native Mermaid diagram (supported syntax subset). The original source is retained.");
    (host,Signature{start,state,size:size.unwrap_or([0.,0.]).map(f32::to_bits)})
}

pub(super) fn attach(s:&State,k:&Kit,input:InputTarget,base:TextStyle,mut field:El)->El {
    let Some(d)=s.active_doc().filter(|d|input.matches(d))else{return field};
    let Some(l)=d.live.as_ref()else{return field};
    let width=l.rows.content_width().unwrap_or(640.).max(120.);
    let mut observed=Vec::new();
    for (ordinal,m) in l.view.diagram_objects.iter().enumerate() {
        if let Some(t)=BodyTarget::bind_diagram(d,m){
            let (el,signature)=object(s,k,t,m,base,ordinal,width);
            field=field.line_widget_auto(m.anchor,el);
            observed.push(signature);
        }else{
            field=field.line_widget_auto(m.anchor,text("Diagram unavailable during document refresh").font(k.ty.small).color(k.c.text_muted).wrap());
        }
    }
    l.diagram_layout.observe(observed);
    field
}
