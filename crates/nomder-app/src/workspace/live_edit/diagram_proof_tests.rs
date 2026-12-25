use super::*;
use crate::menu_tests::{Fixture, settle};
use nomder_core::live_edit::BodyClass;
use rune::{Key, KeyEvent, Mods};

fn cmd(rt: &mut rune::Runtime<State>, c: char, shift: bool) {
    rt.key(KeyEvent{key:Key::Command(c),mods:Mods{ctrl:true,cmd:true,shift,..Mods::NONE}});
    settle(rt);
}

fn diagram(body:&str)->String {
    let mark=char::from(96).to_string().repeat(3);
    format!("{mark}mermaid\r\n{body}\r\n{mark}")
}

#[cfg(feature="table-structure-edit")]
#[test]
fn actual_rune_table_resolver_and_shared_body_source_transactions() {
    use nomder_core::{live_edit::CellAddress,table_edit::{Action,Row}};
    let body="flowchart TD\r\n A[Start] --> B[End]";
    let d=diagram(body);
    let m="$$\r\n- x\r\n$$";
    let table="| A | B |\r\n| --- | --- |\r\n| 中文 | **same** |\r\n";
    let raw=format!("{d}\r\n\r\n{m}\r\n\r\n{table}\r\n![Same](a.png)\r\n\r\n{d}\r\n\r\n{m}\r\n\r\n- [ ] Same\r\n- [ ] Same\r\n");
    let v=Projection::parse_with_tables(&raw,super::tables::resolve).unwrap();
    assert_eq!((v.diagram_objects.len(),v.math_objects.len(),v.tables.len(),v.images.len(),v.lines.len()),(2,2,1,1,2));
    let t=&v.tables[0];let address=CellAddress{table_start:t.source.start,row:Row::Body(0),column:0};
    let lens=v.cell_lens(address).unwrap();
    let ch=v.plan_cell(&raw,&lens,(3,3),"中候文",(6,6)).unwrap().unwrap();
    assert_eq!(ch.candidate,raw.replace("| 中文 |","| 中候文 |"));
    for (a,b) in v.diagram_objects.iter().zip(&ch.next.diagram_objects){
        assert_eq!(a.source_snapshot(),b.source_snapshot());
    }
    let row=v.plan_table_action(&raw,address,(0,0),Action::InsertRow(1),false).unwrap().unwrap();
    assert_eq!(row.next.tables[0].raw.rows.len(),2);
    assert_eq!(row.next.diagram_objects[1].source_snapshot(),d);
    let rich=CellAddress{column:1,..address};let lens=v.cell_lens(rich).unwrap();
    let removed=v.plan_cell_delete(&raw,&lens,(0,4)).unwrap().unwrap();
    assert_eq!(removed.next.diagram_objects[1].source_snapshot(),d);
    let second=v.diagram_objects[1].source.start;
    let change=v.plan_diagram_edit(&raw,second,(4,1),"flowchart LR\n A-->B\n B-->C").unwrap().unwrap();
    assert_eq!(change.next.tables[0],v.tables[0]);assert_eq!(change.next.math_objects[0],v.math_objects[0]);
    assert_eq!(change.next.diagram_objects[0],v.diagram_objects[0]);
    assert_eq!(change.next.lines.last().unwrap().row,v.lines.last().unwrap().row+1);
    let math=v.plan_math_edit(&raw,v.math_objects[0].source.start,(0,0),"x\n= y").unwrap().unwrap();
    assert_eq!(math.next.tables[0].source_snapshot(),table);
    assert_eq!(math.next.diagram_objects[0],v.diagram_objects[0]);
    assert_eq!(math.next.diagram_objects[1].source_snapshot(),d);
    let task=v.toggle_task(&raw,v.lines.last().unwrap().row).unwrap();
    assert_eq!(task.next.diagram_objects,v.diagram_objects);
}

#[test]
fn one_private_body_modal_preserves_formula_and_diagram_owner() {
    let f=Fixture::new();
    let d=diagram("flowchart TD\r\n A[Start] --> B[End]");
    let second="$$\r\n\\frac{1}{2}\r\n$$";
    let raw=format!("Before\r\n\r\n{d}\r\n\r\n{second}\r\n\r\nAfter\r\n");
    let path=f.file("Objects.md",&raw);
    let mut rt=crate::app::build().with_state(State::default()).headless_runtime((1440.,900.),rune::Env::new(false,1.0));
    rt.update(|s,_|s.open(&[path.clone()]));rt.frame(0.);rt.click("mode-live");settle(&mut rt);
    let at=rt.state.active_doc().unwrap().live.as_ref().unwrap().view.diagram_objects[0].source.start;
    rt.update(|s,_|{let d=s.active_doc_mut().unwrap();d.editor_mut().set_selection(4,1);d.sync_live();});
    rt.click(&format!("live-mermaid-edit-{at}"));settle(&mut rt);
    let form=rt.state.body_draft().unwrap();
    assert_eq!(form.class(),BodyClass::Mermaid);let serial=form.serial;
    assert!(rt.state.math_draft().is_none());assert_eq!(form.body.text,"flowchart TD\r\n A[Start] --> B[End]");
    rt.update(|s,_|{
        assert!(s.body_draft_input(serial.wrapping_add(1)).is_none());
        s.body_draft_input(serial).unwrap().replace_text("flowchart LR\n A[New]-->B[End]");
    });
    assert_eq!(rt.state.active_doc().unwrap().editor().text,raw);
    rt.click("live-mermaid-draft-submit");settle(&mut rt);
    let want=raw.replacen("flowchart TD\r\n A[Start] --> B[End]","flowchart LR\r\n A[New]-->B[End]",1);
    assert_eq!(rt.state.active_doc().unwrap().editor().text,want);assert!(rt.state.body_draft().is_none());
    assert_eq!(std::fs::read(&path).unwrap(),raw.as_bytes());
    cmd(&mut rt,'z',false);
    let after=rt.state.active_doc().unwrap().editor();
    assert_eq!(after.text,raw);assert_eq!((after.anchor,after.focus),(4,1));
    cmd(&mut rt,'z',true);assert_eq!(rt.state.active_doc().unwrap().editor().text,want);
    let math=rt.state.active_doc().unwrap().live.as_ref().unwrap().view.math_objects[0].source.start;
    rt.click(&format!("live-math-edit-{math}"));settle(&mut rt);
    assert_eq!(rt.state.body_draft().unwrap().class(),BodyClass::Math);
    assert!(rt.state.math_draft().is_some());
    rt.click("live-math-draft-cancel");settle(&mut rt);assert!(rt.state.body_draft().is_none());
    assert_eq!(rt.state.active_doc().unwrap().editor().text,want);
}

#[test]
fn diagram_fallback_error_fields_are_static_and_private() {
    use super::diagram_diag::RenderState;
    use rune_kit::mermaid::MermaidError;
    let supplied="PRIVATE_SYNTHETIC_HEADER_DO_NOT_LOG";
    let error=MermaidError::UnsupportedDiagram{header:supplied.into()};
    let state=RenderState::error(&error);
    assert_eq!(state,RenderState::Unsupported);
    assert!(!state.message().contains(supplied));
    let supplied_statement="PRIVATE_SYNTHETIC_STATEMENT_DO_NOT_LOG";
    let error=MermaidError::NoItems{diagram:"flowchart".into(),line:Some(2),statement:Some(supplied_statement.into())};
    let state=RenderState::error(&error);
    assert_eq!(state,RenderState::NoItems);assert!(!state.message().contains(supplied_statement));
}
