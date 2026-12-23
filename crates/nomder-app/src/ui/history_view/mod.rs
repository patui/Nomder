//! Isolated native History route. Its host is responsible for the existing tab strip,
//! Files/Outline/History navigation, worker dispatch, durable checks and editor Undo.
pub mod model;
mod timeline;
mod hunk_map;
mod appearance;
use appearance::{face,Ink};
mod compare;
use model::{Model,Stamp};
use rune::{El,Tx,col,row,text};
use rune_kit::Kit;

pub enum Request{List(Stamp,Option<u64>,String),Compare(Stamp,u64),Restore(Stamp,Option<u64>),Manage,Back,ConfirmRestore(Stamp,Option<u64>,u64),CancelRestore}
pub trait Host:'static{fn panel(&self)->&Model;fn panel_mut(&mut self)->&mut Model;fn history(&mut self,request:Request,tx:&mut Tx);}
fn action<S:Host>(key:&str,label:&str,enabled:bool,prominent:bool,k:&Kit,handler:impl Fn(&mut S,&mut Tx)+'static)->El{
 let ink=Ink::of(k);
 let b=row().key(key.to_owned()).role("button").label(label.to_owned()).h(34.).px(12.).items_center().radius(5.)
  .border(1.,ink.line).fill(if prominent&&enabled{k.c.bg_accent}else{ink.surface})
  .child(text(label.to_owned()).font(k.ty.ui_medium).color(if !enabled{ink.caption}else if prominent{k.c.text_inverse}else{ink.text}));
 if enabled{b.focusable(true).press_on_return().on_press(handler)}else{b}
}
pub fn render<S:Host>(s:&S,k:&Kit,width:f32)->El{
 let ink=Ink::of(k);let m=s.panel();let narrow=width<860.;let mut body=row().key("history-body").w_full().grow(1.);
 if !narrow||!m.narrow_compare{body=body.child(timeline::render(s,k,narrow,if narrow{width}else if width<1100.{232.}else{302.}));}
 if !narrow||m.narrow_compare{body=body.child(compare::render(s,k,narrow));}
 col().key("history-content").w_full().grow(1.).h_full().min_w(0.).min_h(0.).fill(ink.surface).child(body).child(
   row().key("history-status").h(38.).w_full().px(16.).gap(20.).items_center().fill(ink.subtle)
    .child(row().gap(8.).items_center()
     .child(rune::el().size(7.,7.).radius(3.5).fill(if m.saved{ink.saved}else{ink.accent}))
     .child(text(if m.saved{"Saved locally"}else{"Working copy"}).font(face(k,12.,500.,17.)).color(ink.secondary)))
    .child(text(m.status.clone()).font(face(k,12.,400.,17.)).color(ink.secondary)))
}
