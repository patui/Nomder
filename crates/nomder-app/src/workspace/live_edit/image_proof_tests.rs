use super::*;
use nomder_core::live_edit::Projection;
#[cfg(feature="table-structure-edit")]
#[test]
fn native_table_and_images_cross_branches_all_identity(){
 use nomder_core::{live_edit::CellAddress,table_edit::{Action,Row}};
 let raw="![Same](a.png)\r\n\r\n| A | B |\r\n| --- | --- |\r\n| **Middle** | Tail |\r\n\r\n![Same](b.png)\r\n\r\n- [ ] Same\r\n";
 let v=Projection::parse_with_tables(raw,super::tables::resolve).unwrap();assert_eq!(v.images.len(),2);assert_eq!(v.tables.len(),1);
 let a=CellAddress{table_start:v.tables[0].source.start,row:Row::Body(0),column:0};
 let lens=v.cell_lens(a).unwrap();assert_eq!(lens.visible(),"Middle");
 let ch=v.plan_cell(raw,&lens,(0,0),"LargeMiddle",(5,5)).unwrap().unwrap();
 assert_eq!(ch.next.images[0],v.images[0]);assert_eq!(ch.next.images[1].source.start,v.images[1].source.start+5);
 assert_eq!(ch.next.images[1].source_snapshot(),v.images[1].source_snapshot());
 let del=v.plan_cell_delete(raw,&lens,(0,6)).unwrap().unwrap();assert_eq!(del.next.images[1].source.start,v.images[1].source.start-"**Middle**".len());
 let row=v.plan_table_action(raw,a,(0,0),Action::InsertRow(1),false).unwrap().unwrap();
 assert_eq!(row.next.images.len(),2);
 assert_eq!(row.next.images[1].source_snapshot(),"![Same](b.png)");
 assert_eq!(row.next.images[1].display_row,v.images[1].display_row);
 let img=v.plan_image_edit(raw,v.images[0].source.start,(0,0),"New","assets/long.png").unwrap().unwrap();
 assert_eq!(img.next.tables[0].source_snapshot(),v.tables[0].source_snapshot());
 assert_eq!(img.next.images[1].source_snapshot(),v.images[1].source_snapshot());
 let removed=v.plan_image_remove(raw,v.images[0].source.start,(0,0)).unwrap();
 assert_eq!(removed.next.tables[0].source_snapshot(),v.tables[0].source_snapshot());
 assert_eq!(removed.next.images[0].destination,"b.png");
}

use crate::menu_tests::{Fixture,runtime,settle};
use rune::{Key,KeyEvent,Mods,TextEdit};
fn cmd(rt:&mut rune::Runtime<State>,c:char,shift:bool){
    rt.key(KeyEvent{key:Key::Command(c),mods:Mods{ctrl:true,cmd:true,shift,..Mods::NONE}});settle(rt);
}
#[test]
fn native_image_dialog_exact_owner_undo_remove_and_stale_draft(){
    let f=Fixture::new();
    let raw="Before\r\n\r\n![Same](missing.png 'T')\r\n\r\n![Same](missing.png 'T')\r\n\r\nAfter\r\n";
    let path=f.file("Pictures.md",raw);let asset=f.file("other.png","synthetic");let mut rt=runtime(&[path.clone()]);
    rt.click("mode-live");settle(&mut rt);
    let starts:Vec<_>=rt.state.active_doc().unwrap().live.as_ref().unwrap().view.images.iter().map(|i|i.source.start).collect();
    assert_eq!(starts.len(),2);
    let second=starts[1];
    rt.update(|s,_|{let d=s.active_doc_mut().unwrap();d.editor_mut().set_selection(4,1);d.sync_live();});
    rt.click(&format!("live-image-edit-{second}"));settle(&mut rt);
    assert_eq!(rt.state.formatting.insert.label.text,"Same");
    assert_eq!(rt.state.formatting.insert.destination.text,"missing.png");
    rt.update(|s,_|{s.formatting.insert.label=TextEdit::new("新😀!");s.formatting.insert.destination=TextEdit::new("other.png");});
    rt.click("format-insert-submit");settle(&mut rt);
    let want=raw[..second].to_owned()+&raw[second..].replacen("![Same](missing.png","![新😀\\!](other.png",1);
    assert_eq!(rt.state.active_doc().unwrap().editor().text,want);
    assert_eq!(std::fs::read(&path).unwrap(),raw.as_bytes());
    assert_eq!(std::fs::read(&asset).unwrap(),b"synthetic");
    cmd(&mut rt,'z',false);
    let d=rt.state.active_doc().unwrap();assert_eq!(d.editor().text,raw);assert_eq!((d.editor().anchor,d.editor().focus),(4,1));
    cmd(&mut rt,'z',true);assert_eq!(rt.state.active_doc().unwrap().editor().text,want);
    // Explicit remove targets the second object, never the asset.
    rt.click(&format!("live-image-remove-{second}"));settle(&mut rt);
    let i=want.find("![新").unwrap();let end=want[i..].find(")\r\n").unwrap()+i+1;
    let expected=want[..i].to_owned()+&want[end..];
    assert_eq!(rt.state.active_doc().unwrap().editor().text,expected);
    cmd(&mut rt,'z',false);assert_eq!(rt.state.active_doc().unwrap().editor().text,want);
    // Retire exact object ticket after a new source revision. Modal retains a
    // copyable draft but confirmation cannot overwrite newer source.
    rt.click(&format!("live-image-edit-{second}"));settle(&mut rt);
    let serial=rt.state.insertion_dialog().unwrap().serial;
    rt.update(|s,_|{s.formatting.insert.label=TextEdit::new("draft");let d=s.active_doc_mut().unwrap();d.editor_mut().replace_text_recorded(raw.to_owned());d.sync_live();});
    assert!(rt.state.stale_live_image_form(serial));
    rt.update(|s,tx|s.submit_insert(serial,tx));
    assert_eq!(rt.state.active_doc().unwrap().editor().text,raw);
    assert_eq!(rt.state.formatting.insert.label.text,"draft");
    assert!(rt.state.formatting.insert.error.is_some());
    rt.click("format-insert-cancel");settle(&mut rt);
    assert!(rt.state.insertion_dialog().is_none());
}

#[test]
fn native_live_image_toolbar_insertion_exact_crlf_single_undo(){
    let f=Fixture::new();let raw="Before\r\n\r\nAfter\r\n";let path=f.file("Insert.md",raw);let _=f.file("a.png","asset");
    let mut rt=runtime(&[path]);rt.click("mode-live");settle(&mut rt);
    rt.update(|s,_|{let d=s.active_doc_mut().unwrap();d.editor_mut().set_caret(8);d.sync_live();});
    rt.click("format-image");settle(&mut rt);assert!(rt.state.insertion_dialog().is_some());
    rt.update(|s,_|{s.formatting.insert.label=TextEdit::new("中!");s.formatting.insert.destination=TextEdit::new("a.png");});
    rt.click("format-insert-submit");settle(&mut rt);
    let want="Before\r\n\r\n![中\\!](<a.png>)\r\n\r\nAfter\r\n";
    let d=rt.state.active_doc().unwrap();assert_eq!(d.editor().text,want);assert_eq!(d.live.as_ref().unwrap().view.images.len(),1);
    cmd(&mut rt,'z',false);assert_eq!(rt.state.active_doc().unwrap().editor().text,raw);
    cmd(&mut rt,'z',true);assert_eq!(rt.state.active_doc().unwrap().editor().text,want);
}
