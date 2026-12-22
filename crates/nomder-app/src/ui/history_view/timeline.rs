use super::*;
use rune::{el,text_input,GrowthSpec,ScrollSpec};
use std::borrow::Cow;
pub(super) fn render<S:Host>(s:&S,k:&Kit,narrow:bool,width:f32)->El{
 let ink=Ink::of(k);let m=s.panel();let pal=k.clone();let route=m.page_stamp();let route_key=route.clone();
 let body=col().key("history-timeline-rows").w_full().growth(GrowthSpec::default())
  .virtual_rows(m.rows.len(),82.,|s:&S,i|Cow::Owned(s.panel().rows.get(i).map(|r|format!("history-item-{}",r.version.id)).unwrap_or_else(||format!("history-padding-{i}"))),
  move|s:&S,i|{
   let m=s.panel();if !route.same(&m.page_stamp()){return el()}let Some(r)=m.rows.get(i)else{return el()};
   let id=r.version.id;let picked=m.selected==Some(id);let current=m.current_id==Some(id);let stamp=route_key.clone();
   let mut title=row().gap(7.).items_center()
    .child(el().size(8.,8.).radius(4.).fill(if current{ink.saved}else if picked{ink.accent}else{ink.caption}))
    .child(text(r.clock.clone()).font(face(&pal,13.,if picked||current{650.}else{500.},18.)).color(ink.text));
   if current{title=title.child(text("Current").font(face(&pal,11.,600.,15.)).color(ink.saved))}
   let row_bg=if picked{ink.selected}else{ink.subtle};
   let detail=col().grow(1.).min_w(0.).px(8.).gap(2.)
    .child(text(if i==0||m.rows[i-1].day!=r.day{r.day.clone()}else{String::new()}).font(face(&pal,11.,600.,15.)).color(ink.caption))
    .child(title)
    .child(text(r.reason.clone()).font(face(&pal,12.,400.,16.)).color(ink.secondary))
    .child(text(format!("Revision {id}{}",if picked{" · selected"}else{""})).font(face(&pal,11.,400.,15.)).color(ink.caption));
   row().key(format!("history-item-{id}")).role("button").label(format!("{} {}",r.clock,r.reason))
    .w_full().h(82.).items_center().radius(5.).fill(row_bg).focusable(true).press_on_return()
    .child(el().w(3.).h(72.).radius(1.5).fill(if picked{ink.accent}else{row_bg})).child(detail)
    .on_press(move|s:&mut S,tx:&mut Tx|{let p=s.panel_mut();if stamp.same(&p.page_stamp()){if let Some(stamp)=p.choose(id){s.history(Request::Compare(stamp,id),tx);}}})
  }).virtual_rows_version(m.rows_generation);
 let list=col().key("history-timeline").label("Version timeline").role("list").min_h(0.).grow(1.).w_full()
  .scroll(ScrollSpec {stick_bottom:false}).child(body);
 let search=text_input(&m.query,k.ty.ui).key("history-search").label("Search versions").single_line().w_full().h(34.)
  .px(9.).color(ink.text).placeholder("Search versions",ink.caption).fill(ink.surface).border(1.,ink.line).radius(5.)
  .on_edit(|s:&mut S|&mut s.panel_mut().query).on_input_change(|s:&mut S,tx|{let p=s.panel_mut();let q=p.query.text.clone();let token=p.query_reset();s.history(Request::List(token,None,q),tx);});
 let mut out=col().key("history-sidebar").w(width.max(1.)).h_full().padding(12.).gap(8.).fill(ink.subtle)
  .child(text("Local History").font(face(k,17.,660.,23.)).color(ink.text)).child(text(m.file.clone()).font(face(k,13.,400.,18.)).color(ink.secondary)).child(search).child(list);
 if m.rows.is_empty(){out=out.child(text(if m.load_pending{"Loading versions…"}else if m.page_error.is_some(){"Could not read versions"}else{"No matching versions"}).font(k.ty.small).color(ink.secondary));}
 if m.next.is_some(){out=out.child(action::<S>("history-more","Load more",!m.load_pending,false,k,|s,tx|{let p=s.panel_mut();let q=p.query.text.clone();if let Some((t,n))=p.more(){s.history(Request::List(t,Some(n),q),tx);}}))}
 out=out.child(text("Stored on this device").font(face(k,13.,600.,18.)).color(ink.text)).child(text(m.storage_summary.clone()).font(face(k,11.,400.,15.)).color(ink.caption));
 if narrow{out=out.child(action::<S>("history-back-from-list","Back to editor",true,false,k,|s,tx|s.history(Request::Back,tx)))}
 if m.can_manage{out=out.child(action::<S>("history-manage","Manage local history",true,false,k,|s,tx|s.history(Request::Manage,tx)))}out
}
