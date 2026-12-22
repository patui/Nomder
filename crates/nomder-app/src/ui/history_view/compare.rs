use super::*;
use super::model::Phase;
use rune::el;
use rune_kit::diff::DiffView;
pub(super) fn render<S:Host>(s:&S,k:&Kit,narrow:bool)->El{
 let ink=Ink::of(k);let m=s.panel();let ready=matches!(m.phase,Phase::Ready);let stamp=m.compare_stamp();let stamp_whole=stamp.clone();
 let heading=col().grow(1.).child(text("Compare versions").font(face(k,20.,680.,25.)).color(ink.text)).child(text(format!("{} / Local history",m.file)).font(face(k,12.,400.,17.)).color(ink.caption));
 let prev=action::<S>("history-previous","Previous",ready&&m.changes>0,false,k,|s,tx|{s.panel_mut().diff.next_hunk(false,tx);});
 let next=action::<S>("history-next","Next",ready&&m.changes>0,false,k,|s,tx|{s.panel_mut().diff.next_hunk(true,tx);});
 let confirm_stamp=stamp.clone();let restore=action::<S>("history-restore","Restore version",m.can_restore()&&m.restore==model::RestoreStage::Idle,true,k,move|s,tx|{if s.panel().allows(&stamp_whole,None){s.history(Request::Restore(stamp_whole.clone(),None),tx);}});
 let restore=if m.writable{restore}else{restore.help("Read-only comparison; restoring is not available here.").disabled(true)};
 let back=action::<S>("history-back","Back to editor",true,false,k,|s,tx|s.history(Request::Back,tx));
 let top=if narrow{
    col().key("history-comparison-toolbar").w_full().h(126.).px(8.).gap(4.)
    .child(row().w_full().h(40.).items_center().child(heading).child(back))
    .child(row().w_full().h(36.).gap(6.).child(action::<S>("history-versions","Versions",true,false,k,|s,_|s.panel_mut().narrow_compare=false)).child(prev).child(next))
    .child(row().w_full().h(34.).child(restore))
 }else{row().key("history-comparison-toolbar").w_full().h(62.).px(14.).gap(6.).items_center().fill(ink.surface).child(heading).child(prev).child(next).child(restore).child(back)};
 let label=m.rows.iter().find(|r|Some(r.version.id)==m.selected).map(|r|format!("{}  {}",r.day,r.clock)).unwrap_or_else(||"Selected version".into());
 let selected=m.selected.map(|n|format!("Revision {n}")).unwrap_or_default();
 let headings=row().key("history-pane-headings").h(50.).w_full().fill(ink.subtle)
  .child(col().key("history-left-heading").w(0.).grow(1.).px(16.).justify_center().child(text(label).font(face(k,13.,650.,18.)).color(ink.text)).child(text(selected).font(face(k,11.,400.,15.)).color(ink.caption)))
  .child(col().key("history-right-heading").w(0.).grow(1.).px(16.).justify_center().child(text("Current version").font(face(k,13.,650.,18.)).color(ink.text)).child(text(if m.saved{"Saved locally"}else{"Unsaved changes"}).font(face(k,11.,450.,15.)).color(if m.saved{ink.saved}else{ink.caption})));
 let toolbar=row().key("history-diff-summary").w_full().h(40.).px(14.).gap(14.).items_center().fill(ink.subtle)
  .child(text("Side-by-side").font(face(k,13.,650.,18.)).color(ink.accent)).child(text(if ready{match m.change_count(){Some(n)=>format!("{} {}",n,if n==1{"change"}else{"changes"}),None=>format!("{} diff hunks",m.changes)}}else{String::new()}).font(face(k,13.,600.,18.)).color(ink.secondary))
  .child(text(if ready{format!("+ {}",m.added)}else{String::new()}).font(face(k,12.,600.,17.)).color(ink.saved))
  .child(text(if ready{format!("− {}",m.removed)}else{String::new()}).font(face(k,12.,600.,17.)).color(ink.removed))
  .child(row().grow(1.)).child(text("✓ Sync scrolling").font(face(k,12.,400.,17.)).color(ink.secondary));
 let palette=k.clone();let area=match &m.phase{Phase::Ready=>DiffView::new(|s:&S|&s.panel().diff,|s:&mut S|&mut s.panel_mut().diff)
 .key("history-native-diff").header_height(0.).sticky_headers(false)
 .annotation(move|s:&S,a|{let Ok(id)=a.id.parse::<u64>() else{return el()};let t=stamp.clone();let panel=s.panel();let enabled=panel.restore==model::RestoreStage::Idle&&panel.allows(&t,Some(id));
 let is_selected=panel.part==Some(id)&&panel.restore!=model::RestoreStage::Idle;let label=panel.part_label(id).unwrap_or_else(||"Change unavailable".into());
 // Native annotations are mounted under the verified old/new source line. Snap the
 // compact control to the facing edge of that pane, never to the centre of an arbitrary row.
 let ink=Ink::of(&palette);let aria=format!("Restore {label}");
 let arrow=row().key(format!("history-hunk-{id}")).role("button").label(aria.clone()).help(aria)
     .size(30.,26.).items_center().justify_center().radius(5.).border(1.,ink.line)
     .fill(if is_selected{ink.selected}else{ink.surface})
     .child(text("›").font(face(&palette,19.,650.,22.)).color(if enabled||is_selected{ink.accent}else{ink.caption}));
 let arrow=if enabled{arrow.focusable(true).press_on_return().on_press(move|s:&mut S,tx:&mut rune::Tx|{if s.panel().allows(&t,Some(id)){s.history(Request::Restore(t.clone(),Some(id)),tx);}})}
     else{arrow.disabled(true)};
 let slot=row().w_full().px(3.).py(1.);
 if a.at.side==rune_kit::diff::Side::Old{slot.child(row().grow(1.)).child(arrow)}else{slot.child(arrow).child(row().grow(1.))}
 }).build(s,k),Phase::Pick=>text("Select a version to compare.").color(ink.secondary),Phase::Loading=>text("Comparing versions…").color(ink.secondary),Phase::Error(message)=>text(message.clone()).color(ink.removed)};
 let mut body=col().key("history-compare").grow(1.).h_full().child(top);
 if ready && m.writable {
  if let Some(reason)=m.map_issue {body=body.child(row().key("history-no-partial").w_full().px(14.).py(4.).items_center()
    .child(text(format!("Partial restore unavailable: {reason} Use Restore version for the whole file.")).font(face(k,12.,450.,17.)).color(ink.secondary)));}
 }
 if m.restore!=model::RestoreStage::Idle {
  let preparing=m.restore==model::RestoreStage::Protecting;
  let part=m.part;let nonce=m.confirmation;
  let explain=if preparing{"Verifying the safety snapshot…".to_owned()}else if let Some(id)=part{format!("{} from revision {}? Other lines stay unchanged. You can undo this edit.",m.part_label(id).unwrap_or_default(),m.selected.unwrap_or_default())}else{format!("Restore revision {}? The current text will be backed up. You can undo this edit.",m.selected.unwrap_or_default())};
  let prompt=col().key("history-restore-prompt").w_full().px(12.).py(6.).gap(4.).fill(ink.subtle)
    .child(text(explain).font(face(k,13.,550.,18.)).color(ink.text))
    .child(row().gap(6.).child(action::<S>("history-restore-confirm",if part.is_some(){"Restore this change"}else{"Restore to editor"},!preparing,true,k,move|s,tx|s.history(Request::ConfirmRestore(confirm_stamp.clone(),part,nonce),tx)))
      .child(action::<S>("history-restore-cancel","Cancel",true,false,k,|s,tx|s.history(Request::CancelRestore,tx))));
  body=body.child(prompt);
 }
 body.child(toolbar).child(headings)
  .child(col().key("history-native-diff-frame").w_full().grow(1.).child(area))
}
