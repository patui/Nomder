//! Native image line widgets, presentation only. Reuse the existing fenced
//! resolver, decoders, held handles, and remote opt-in. No cache/service changes.
use crate::workspace::{State,live_edit::{InputTarget,ImageTarget,image_diag::{self,RenderState}}};
use nomder_core::{files::linked_image_in,live_edit::ImageObject};
use rune::{El,Image,TextStyle,col,el,row,text};
use rune_kit::Kit;
use std::{cell::RefCell,collections::{BTreeMap,BTreeSet},path::PathBuf};

#[derive(Clone,PartialEq,Eq)]
struct Signature{start:usize,state:RenderState,size:Option<[u32;2]>,id:Option<[u8;32]>}
struct Presented{signature:Signature,handle:Option<Image>}
#[derive(Default)]
pub(crate) struct LayoutState {
    observed:RefCell<(u64,Vec<Presented>)>,
}
fn state(image:&Image)->RenderState{
    if image.error().is_some(){RenderState::Failed}
    else if image.is_ready()&&image.size().is_some(){RenderState::Ready}
    else{RenderState::Loading}
}
impl LayoutState{
    pub(crate) fn epoch(&self)->u64{self.observed.borrow().0}
    fn observe(&self,items:Vec<Presented>){
        let mut old=self.observed.borrow_mut();
        if !old.1.iter().map(|i|&i.signature).eq(items.iter().map(|i|&i.signature)){
            old.0=old.0.wrapping_add(1);
        }
        old.1=items;
    }
    /// Actual decoded state/size transitions, even if aggregate ready counts
    /// happen to be equal. Holds presentation references only, not another cache.
    pub(crate) fn needs_refresh(&self)->bool{
        self.observed.borrow().1.iter().any(|p|p.handle.as_ref().is_some_and(|i|state(i)!=p.signature.state||i.size()!=p.signature.size))
    }
}
fn https(s:&str)->bool{s.get(..8).is_some_and(|p|p.eq_ignore_ascii_case("https://"))}
fn handle(s:&State,object:&ImageObject,local:Option<&PathBuf>,active_paths:&BTreeSet<PathBuf>)->(RenderState,Option<Image>){
    handle_destination(s,&object.destination,local,active_paths)
}
fn handle_destination(s:&State,destination:&str,local:Option<&PathBuf>,active_paths:&BTreeSet<PathBuf>)->(RenderState,Option<Image>){
    if https(destination){
        if !s.remote_images_enabled{return (RenderState::Disabled,None)}
        let picture=super::preview::decode_image(s,destination);
        return (picture.as_ref().map_or(RenderState::Loading,state),picture)
    }
    let Some(path)=local else{return (RenderState::Missing,None)};
    // Use the current preview-held handle map and exact existing image loader.
    // This stage does not add a cache, eviction policy or a network request.
    if let Some(image)=s.image_handles.borrow().get(path).cloned(){return (state(&image),Some(image))}
    let Some(image)=super::preview::decode_image(s,destination)else{return (RenderState::Missing,None)};
    let mut held=s.image_handles.borrow_mut();
    if held.len()>=64&&!held.contains_key(path){
        // Match existing bounded preview retention. Native images are <=32;
        // don't evict a still-mounted sibling merely to hold the next handle.
        let Some(old)=held.keys().find(|p|!active_paths.contains(*p)).cloned()else{return (RenderState::Missing,None)};
        held.remove(&old);
    }
    held.entry(path.clone()).or_insert_with(||image.clone());
    (state(&image),Some(image))
}
fn object(s:&State,k:&Kit,target:ImageTarget,i:&ImageObject,st:RenderState,picture:Option<&Image>,base:TextStyle)->El{
    let start=i.source.start;let label=if i.alt.is_empty(){"Image".to_owned()}else{i.alt.clone()};
    let mut card=col().key(format!("live-image-{start}")).w_full().min_w(0.).gap(4.).py(4.);
    let content=if st==RenderState::Ready{
        if let Some(pic)=picture&&let Some([w,_])=pic.size(){
            let e=el().key(format!("live-image-picture-{start}")).role("image").label(label.clone())
                .w_full().max_w(w as f32).pixels(pic.pixels()).radius(4.)
                .cursor(rune::Cursor::Pointer).help("Edit image")
                .on_press(move |s:&mut State,tx:&mut rune::Tx|s.begin_live_image_edit(target,tx));
            crate::animated_images::preview_frame(e,pic,format!("live-image-{}-{start}",target.input.doc))
        }else{el().w_full().h(24.)}
    }else{
        let explain=match st{
            RenderState::Loading=>"Image loading or unavailable",
            RenderState::Disabled=>"Remote image disabled",
            RenderState::Missing=>"Image unavailable",
            RenderState::Failed=>"Image could not be decoded",
            RenderState::Ready=>unreachable!(),
        };
        col().key(format!("live-image-unavailable-{start}")).w_full().gap(4.).py(6.).px(8.).radius(4.)
            .fill(k.c.layer_01).role("image").label(label.clone())
            .cursor(rune::Cursor::Pointer).help("Edit image")
            .on_press(move |s:&mut State,tx:&mut rune::Tx|s.begin_live_image_edit(target,tx))
            .child(text(label.clone()).font(base).color(k.c.text_base).w_full().wrap())
            .child(text(explain).key(format!("live-image-state-{start}")).font(k.ty.small).color(k.c.text_muted).w_full().wrap())
    };
    card=card.child(content);
    let edit=super::controls::button(format!("live-image-edit-{start}"),"Edit image",s.is_dark(),move|s,tx|s.begin_live_image_edit(target,tx))
        .label("Edit image alt text and destination").py(3.).px(7.);
    let remove=super::controls::button(format!("live-image-remove-{start}"),"Remove",s.is_dark(),move|s,tx|s.remove_live_image(target,tx))
        .label("Remove image reference (keeps image file)").py(3.).px(7.);
    let source=super::controls::button(format!("live-image-source-{start}"),"Source",s.is_dark(),move|s,tx|s.open_live_image_source(target,tx))
        .label("Open image Markdown in Source").py(3.).px(7.);
    card.child(row().key(format!("live-image-actions-{start}")).w_full().gap(4.).items_center().child(edit).child(remove).child(source))
}
pub(super) fn attach(s:&State,k:&Kit,input:InputTarget,base:TextStyle,mut field:El)->El{
    let Some(d)=s.active_doc().filter(|d|input.matches(d))else{return field};
    let Some(l)=d.live.as_ref()else{return field};
    let locals:BTreeMap<usize,PathBuf>=d.path.as_ref().and_then(|p|p.parent()).map(|folder|
        l.view.images.iter().filter_map(|i|linked_image_in(folder,&i.destination).map(|p|(i.source.start,p))).collect()
    ).unwrap_or_default();
    let active_paths=locals.values().cloned().collect::<BTreeSet<_>>();
    let mut observed=vec![];
    for (ordinal,i) in l.view.images.iter().enumerate(){
        if let Some(target)=ImageTarget::bind(d,i){
            let(st,pic)=handle(s,i,locals.get(&i.source.start),&active_paths);
            image_diag::render(target,ordinal,st);
            field=field.line_widget_auto(i.anchor,object(s,k,target,i,st,pic.as_ref(),base));
            observed.push(Presented{signature:Signature{start:i.source.start,state:st,size:pic.as_ref().and_then(Image::size),id:pic.as_ref().map(Image::id)},handle:pic});
        }else{
            field=field.line_widget_auto(i.anchor,text("Image unavailable during document refresh").font(k.ty.small).color(k.c.text_muted).wrap());
        }
    }
    // Inline images: the spelling is an atomic pill (see Surface::sync_inline_image_pills)
    // and the decoded picture is painted over it, like Preview's lifted image block.
    let mut inline:BTreeMap<String,(RenderState,Option<Image>)>=BTreeMap::new();
    let inline_locals:BTreeMap<usize,PathBuf>=d.path.as_ref().and_then(|p|p.parent()).map(|folder|
        l.view.inline_images.iter().filter_map(|i|linked_image_in(folder,&i.destination).map(|p|(i.display.start,p))).collect()
    ).unwrap_or_default();
    let mut active_inline=active_paths.clone();
    active_inline.extend(inline_locals.values().cloned());
    for (ordinal,i) in l.view.inline_images.iter().enumerate(){
        let(st,pic)=handle_destination(s,&i.destination,inline_locals.get(&i.display.start),&active_inline);
        let _=ordinal;
        observed.push(Presented{signature:Signature{start:usize::MAX-i.display.start,state:st,size:pic.as_ref().and_then(Image::size),id:pic.as_ref().map(Image::id)},handle:pic.clone()});
        inline.insert(format!("live-inline-image-{}",i.display.start),(st,pic));
    }
    if !inline.is_empty(){
        let inline=std::rc::Rc::new(inline);
        field=field.pill_inline_image(move|id|{
            let(st,pic)=inline.get(id)?;
            if *st!=RenderState::Ready{return None}
            let pic=pic.as_ref()?;
            let [w,h]=pic.size()?;
            if w==0||h==0{return None}
            let (mut w,mut h)=(w as f32,h as f32);
            if w>MAX_INLINE_WIDTH{h*=MAX_INLINE_WIDTH/w;w=MAX_INLINE_WIDTH}
            Some(rune::InlineImage::new(pic.pixels().clone(),w,h,0.0))
        });
    }
    l.image_layout.observe(observed);
    field
}
const MAX_INLINE_WIDTH:f32=560.0;
