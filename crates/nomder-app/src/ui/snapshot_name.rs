//! Named snapshots reuse the compact in-workspace text-entry treatment used for tab Rename.
use super::controls::button;
use crate::workspace::State;
use rune::{El,Key,row,text,text_input,tok::type_};
pub(super) fn panel(s:&State)->El{
 let t=super::theme::tok_for(s);
 row().key("history-create-panel").w_full().h(38.).px(12.).gap(8.).items_center().fill(t.card)
  .child(text("Create local snapshot").font(type_::LABEL).color(t.text))
  .child(text_input(&s.history.name,type_::LABEL).key("history-snapshot-name").label("Snapshot name")
   .single_line().w(220.).h(28.).px(8.).align_y(rune::Align::Center).color(t.text).fill(t.bg).radius(4.)
   .on_edit(|s:&mut State|&mut s.history.name).on_input_key(|s:&mut State,e,tx|match e.key{
    Key::Enter=>{s.submit_named_snapshot(tx);true},Key::Escape=>{s.history.naming=None;true},_=>false}))
  .child(button("history-create-apply","Create",s.is_dark(),|s,tx|s.submit_named_snapshot(tx)))
  .child(button("history-create-cancel","Cancel",s.is_dark(),|s,_|s.history.naming=None))
}
