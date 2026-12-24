use super::*;
use crate::menu_tests::{Fixture,settle};
use rune::{Key,KeyEvent,Mods};
fn cmd(rt:&mut rune::Runtime<State>,c:char,shift:bool){
    rt.key(KeyEvent{key:Key::Command(c),mods:Mods{ctrl:true,cmd:true,shift,..Mods::NONE}});settle(rt);
}
#[cfg(feature="table-structure-edit")]
#[test]
fn formula_table_image_and_task_source_certificates_share_one_transaction(){
    use nomder_core::live_edit::CellAddress;
    use nomder_core::table_edit::{Action,Row};
    let raw="$$\r\n- x\r\n$$\r\n\r\n| A | B |\r\n| --- | --- |\r\n| **Middle** | Tail |\r\n\r\n![Same](a.png)\r\n\r\n$$\r\n- x\r\n$$\r\n\r\n- [ ] Same\r\n- [ ] Same\r\n";
    let v=Projection::parse_with_tables(raw,super::tables::resolve).unwrap();assert_eq!(v.math_objects.len(),2);assert_eq!(v.tables.len(),1);assert_eq!(v.images.len(),1);
    let a=CellAddress{table_start:v.tables[0].source.start,row:Row::Body(0),column:0};
    let lens=v.cell_lens(a).unwrap();let first=v.math_objects[0].clone();let next=&v.math_objects[1];
    let ch=v.plan_cell(raw,&lens,(0,0),"LargeMiddle",(5,5)).unwrap().unwrap();
    assert_eq!(ch.next.math_objects[0],first);assert_eq!(ch.next.math_objects[1].source.start,next.source.start+5);
    assert_eq!(ch.next.math_objects[1].source_snapshot(),next.source_snapshot());
    let deletion=v.plan_cell_delete(raw,&lens,(0,6)).unwrap().unwrap();
    assert_eq!(deletion.next.math_objects[1].source.start,next.source.start-"**Middle**".len());
    let row=v.plan_table_action(raw,a,(0,0),Action::InsertRow(1),false).unwrap().unwrap();
    assert_eq!(row.next.math_objects.len(),2);assert_eq!(row.next.math_objects[1].source_snapshot(),next.source_snapshot());
    let img=v.plan_image_edit(raw,v.images[0].source.start,(0,0),"New","assets/long.png").unwrap().unwrap();
    assert_eq!(img.next.math_objects[0],first);assert_eq!(img.next.math_objects[1].source_snapshot(),next.source_snapshot());
    let m=v.plan_math_edit(raw,next.source.start,(0,0),"x\n- y\n= z").unwrap().unwrap();
    assert_eq!(m.next.tables[0],v.tables[0]);assert_eq!(m.next.images[0],v.images[0]);
    assert_eq!(m.next.lines.last().unwrap().row,v.lines.last().unwrap().row+2);
    let row=v.lines.last().unwrap().row;let task=v.toggle_task(raw,row).unwrap();
    assert_eq!(task.next.math_objects,v.math_objects);
}
#[test]
fn native_math_private_draft_owner_undo_remove_and_stale_source(){
    let f=Fixture::new();let token="$$\r\n\\frac{1}{2}\r\n$$";let raw=format!("Before\r\n\r\n{token}\r\n\r\n{token}\r\n\r\nAfter\r\n");
    let path=f.file("Formula.md",&raw);let mut rt=crate::app::build().with_state(State::default()).headless_runtime((1440.,900.),rune::Env::new(false,1.0));
    rt.update(|s,_|s.open(&[path.clone()]));rt.frame(0.);
    rt.click("mode-live");settle(&mut rt);
    let second=rt.state.active_doc().unwrap().live.as_ref().unwrap().view.math_objects[1].source.start;
    rt.update(|s,_|{let d=s.active_doc_mut().unwrap();d.editor_mut().set_selection(4,1);d.sync_live();});
    rt.click(&format!("live-math-edit-{second}"));settle(&mut rt);
    let form=rt.state.math_draft().expect("native modal");let serial=form.serial;
    assert_eq!(form.body.text,"\\frac{1}{2}");
    let target=InputTarget::bind(rt.state.active_doc().unwrap()).unwrap();
    rt.update(|s,tx|{
        assert!(s.live_input(target).is_none(),"draft owns native input");
        assert!(s.live_input_key(target,&KeyEvent{key:Key::Command('z'),mods:Mods{ctrl:true,cmd:true,..Mods::NONE}},tx));
        s.math_draft_input(serial).unwrap().replace_text("\\frac{3}{4}\n+ x");
    });
    assert_eq!(rt.state.active_doc().unwrap().editor().text,raw);assert_eq!(std::fs::read(&path).unwrap(),raw.as_bytes());
    rt.click("live-math-draft-submit");settle(&mut rt);
    let want=raw[..second].to_owned()+&raw[second..].replacen("\\frac{1}{2}","\\frac{3}{4}\r\n+ x",1);
    assert_eq!(rt.state.active_doc().unwrap().editor().text,want);assert!(rt.state.math_draft().is_none());
    assert_eq!(std::fs::read(&path).unwrap(),raw.as_bytes());
    cmd(&mut rt,'z',false);let d=rt.state.active_doc().unwrap();assert_eq!(d.editor().text,raw);assert_eq!((d.editor().anchor,d.editor().focus),(4,1));
    cmd(&mut rt,'z',true);assert_eq!(rt.state.active_doc().unwrap().editor().text,want);
    rt.click(&format!("live-math-remove-{second}"));settle(&mut rt);
    let removed=want[..second].to_owned()+&want[second..].replacen("$$\r\n\\frac{3}{4}\r\n+ x\r\n$$","",1);
    assert_eq!(rt.state.active_doc().unwrap().editor().text,removed);
    cmd(&mut rt,'z',false);assert_eq!(rt.state.active_doc().unwrap().editor().text,want);
    rt.click(&format!("live-math-edit-{second}"));settle(&mut rt);
    let serial=rt.state.math_draft().unwrap().serial;
    rt.update(|s,_|{
        s.math_draft_input(serial).unwrap().replace_text("private draft");
        let d=s.active_doc_mut().unwrap();d.editor_mut().replace_text_recorded(raw.clone());d.sync_live();
    });
    assert!(rt.state.stale_math_draft(serial));
    rt.update(|s,tx|s.submit_live_math(serial,tx));
    assert_eq!(rt.state.active_doc().unwrap().editor().text,raw);
    assert_eq!(rt.state.math_draft().unwrap().body.text,"private draft");
    assert!(rt.state.math_draft().unwrap().error.is_some());
    rt.click("live-math-draft-cancel");settle(&mut rt);assert!(rt.state.math_draft().is_none());
}
#[test]
fn native_math_toolbar_private_insert_cancel_crlf_one_undo(){
    let f=Fixture::new();let raw="Before\r\n\r\nAfter\r\n";let path=f.file("Formula-insert.md",raw);
    let mut rt=crate::app::build().with_state(State::default()).headless_runtime((1440.,900.),rune::Env::new(false,1.0));
    rt.update(|s,_|s.open(&[path.clone()]));rt.frame(0.);
    rt.click("mode-live");settle(&mut rt);
    rt.update(|s,_|{let d=s.active_doc_mut().unwrap();d.editor_mut().set_caret(8);d.sync_live();});
    rt.click("format-math");settle(&mut rt);assert!(rt.state.math_draft().unwrap().inserting());
    rt.click("live-math-draft-cancel");settle(&mut rt);assert_eq!(rt.state.active_doc().unwrap().editor().text,raw);
    rt.click("format-math");settle(&mut rt);let serial=rt.state.math_draft().unwrap().serial;
    rt.update(|s,_|s.math_draft_input(serial).unwrap().replace_text("\\frac{1}{2}\n= x"));
    assert_eq!(rt.state.active_doc().unwrap().editor().text,raw);
    rt.click("live-math-draft-submit");settle(&mut rt);
    let want="Before\r\n\r\n$$\r\n\\frac{1}{2}\r\n= x\r\n$$\r\n\r\nAfter\r\n";
    let d=rt.state.active_doc().unwrap();assert_eq!(d.editor().text,want);assert_eq!(d.live.as_ref().unwrap().view.math_objects.len(),1);
    assert_eq!(std::fs::read(&path).unwrap(),raw.as_bytes());
    cmd(&mut rt,'z',false);assert_eq!(rt.state.active_doc().unwrap().editor().text,raw);
    cmd(&mut rt,'z',true);assert_eq!(rt.state.active_doc().unwrap().editor().text,want);
}

#[cfg(feature = "table-structure-edit")]
#[test]
fn certified_exterior_tables_coexist_with_standalone_math_without_hidden_authority(){
    use nomder_core::{live_edit::CellAddress, table_edit::{Action, Row}};
    let mut supported=0;
    for eol in ["\n","\r\n"]{
        let table=["| A | B |","| --- | --- |","| 中文 | **same** |"].join(eol)+eol;
        let separated=eol.repeat(2);
        for f in [
            ["$$",r"\frac{1}{2}","$$"].join(eol),
            ["$$","x","+ y","- z","= t","$$"].join(eol),
            ["$$","中文😀","$$"].join(eol),
            ["```math",r"\sqrt{x}","```"].join(eol),
            "$$x^2$$".to_owned(),
        ]{
            for before in [true,false]{
                let raw=if before{format!("{f}{separated}{table}{eol}After{eol}")}else{format!("{table}{eol}{f}{separated}After{eol}")};
                let v=Projection::parse_with_tables(&raw, super::tables::resolve).unwrap();assert_eq!(v.math_objects.len(),1,"{raw:?} {:?}",v.math_diagnostics);
                assert_eq!(v.tables.len(),1,"{raw:?} {:?}",v.table_diagnostics);
                let m=&v.math_objects[0];let t=&v.tables[0];
                assert_eq!(m.source_snapshot(),f);assert_eq!(t.source_snapshot(),table);
                assert_eq!(t.cell_visible(Row::Body(0),0),Some("中文"));
                let a=CellAddress{table_start:t.source.start,row:Row::Body(0),column:0};
                let lens=v.cell_lens(a).unwrap();
                let ch=v.plan_cell(&raw,&lens,(3,3),"中候文",(6,6)).unwrap().unwrap();
                assert_eq!(ch.next.math_objects[0].source_snapshot(),f);
                assert_eq!(ch.candidate,raw.replace("| 中文 |","| 中候文 |"));
                assert_eq!(ch.next.tables[0].cell_visible(Row::Body(0),0),Some("中候文"));
                let rich=CellAddress{table_start:t.source.start,row:Row::Body(0),column:1};
                let lens=v.cell_lens(rich).unwrap();
                let removed=v.plan_cell_delete(&raw,&lens,(0,4)).unwrap().unwrap();
                assert_eq!(removed.next.math_objects[0].source_snapshot(),f);
                assert_eq!(removed.candidate,raw.replace("**same**",""));
                let row=v.plan_table_action(&raw,a,(0,0),Action::InsertRow(1),false).unwrap().unwrap();
                assert_eq!(row.next.tables[0].raw.rows.len(),2);
                assert_eq!(row.next.math_objects[0].source_snapshot(),f);
                let change=v.plan_math_edit(&raw,m.source.start,(0,0),r"\frac{3}{4}").unwrap().unwrap();
                assert_eq!(change.next.tables[0].source_snapshot(),table);
                let mut want=raw.clone();want.replace_range(m.body_source(),r"\frac{3}{4}");
                assert_eq!(change.candidate,want);
                let removed=v.plan_math_remove(&raw,m.source.start,(0,0)).unwrap();
                assert_eq!(removed.next.tables[0].source_snapshot(),table);
                supported+=1;
            }
        }
    }
    // External table-shaped TeX, and unsupported multiline transformations,
    // must retain preexisting non-authority rather than bypass Rune's guard.
    let table="| A | B |\n| --- | --- |\n| 中文 | **same** |\n";
    let raw=format!("$$\n| I | J |\n| --- | --- |\n| X | Y |\n$$\n\n{table}");
    let v=Projection::parse_with_tables(&raw, super::tables::resolve).unwrap();assert_eq!(v.math_objects.len(),1,"{:?}",v.math_diagnostics);
    assert_eq!(v.tables.len(),1,"{:?}",v.table_diagnostics);assert_eq!(v.tables[0].source_snapshot(),table);
    let bad=["$\nx\n$","\\[\nx\n\\]","> $$\n> x\n> $$","Before\n$$\nx\n$$"];
    for f in bad {
        let raw=format!("$$\nx\n$$\n\n{f}\n\n{table}");
        let v=Projection::parse_with_tables(&raw, super::tables::resolve).unwrap();assert_eq!(v.math_objects.len(),1,"{raw:?} {:?}",v.math_diagnostics);
        assert!(v.tables.is_empty(),"unproved external math context may not claim table: {raw:?}");
    }
    let raw="$$\n| a | b |\n| --- | --- |\n| c | d |\n$$\n";
    let v=Projection::parse_with_tables(raw, super::tables::resolve).unwrap();assert_eq!(v.math_objects.len(),1);assert!(v.tables.is_empty());
    println!("real pinned Rune + core transaction harness: {supported} positive LF/CRLF/math-language/position cases, 6 negative hidden/unproved contexts; cell edit, complete-rich-delete, row insert, math edit/remove exact");
}
