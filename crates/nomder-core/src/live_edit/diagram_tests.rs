use super::{
    DiagramKind, DiagramProjectionReason, Projection, Refusal, StructuralEdit,
    MAX_DIAGRAM_BODY, MAX_DIAGRAM_OBJECTS,
};

fn p(raw: &str) -> Projection { Projection::parse(raw).unwrap() }
fn token(body: &str, eol: &str, mark: char, widths: (usize, usize), language: &str, trivia: &str) -> String {
    format!(
        "{}{language}{eol}{body}{eol}{}{trivia}",
        mark.to_string().repeat(widths.0), mark.to_string().repeat(widths.1),
    )
}
fn ordinary(body: &str, eol: &str) -> String {
    token(body, eol, char::from(96), (3,3), "mermaid", "")
}

#[test]
fn standalone_diagram_fence_exact_spelling_matrix() {
    let mut total = 0usize;
    for body in [
        "flowchart TD\n  A[Start] --> B[End]",
        "sequenceDiagram\n  A->>B: hello",
        "stateDiagram-v2\n  [*] --> Active",
        "flowchart LR\n  中文[开始😀] --> B[结果]",
        "flowchart TD\n\n  A[One] --> B[Two]\n",
        "not-a-supported-diagram\n  still exact source",
    ] {
        for mark in [char::from(96), '~'] {
            for widths in [(3,3),(3,5),(4,4)] {
                for language in ["mermaid", "MERMAID", " Mermaid ", "mermaid\t"] {
                    for eol in ["\n","\r\n"] {
                        for tail in ["","\n","\r\n"] {
                            for trivia in ["","  "] {
                                let body = body.replace('\n', eol);
                                let t = token(&body,eol,mark,widths,language,trivia);
                                let raw = t.clone()+tail;
                                let v=p(&raw);
                                assert_eq!(v.diagram_objects.len(),1,"{raw:?} {:?}",v.diagram_diagnostics);
                                let d=&v.diagram_objects[0];
                                assert_eq!(d.kind,DiagramKind::Mermaid);assert_eq!(d.source_snapshot(),t);
                                assert_eq!(d.body_text(),body);
                                assert_eq!(d.body_source(),d.body.clone());
                                assert_eq!(v.visible,tail);
                                assert_eq!(d.anchor,0);assert_eq!(d.display_row,0);
                                assert_eq!(v.caret(0),Err(Refusal::Structural));
                                assert!(v.code_blocks.is_empty()&&v.math_objects.is_empty());
                                total+=1;
                            }
                        }
                    }
                }
            }
        }
    }
    println!("certified Mermaid fence grammar cases {total}");assert_eq!(total,1728);
}

#[test]
fn diagram_unproved_spelling_and_bound_keep_verbatim_source() {
    let f=char::from(96).to_string().repeat(3);
    let rows=[
        format!("{f}mermaid title\nflowchart TD\n{f}"),
        format!("{f}mermaid,extra\nflowchart TD\n{f}"),
        format!("{f}mermaid\nflowchart TD"),
        format!("{f}mermaid\n{f}"),
        format!("{f}mermaid\n \n{f}"),
        format!(" {f}mermaid\nflowchart TD\n {f}"),
        format!("> {f}mermaid\n> flowchart TD\n> {f}"),
        format!("- item\n  {f}mermaid\n  flowchart TD\n  {f}"),
        format!("{f}mermaid\nx\u{202e}y\n{f}"),
        format!("{f}mermaid\nx\0y\n{f}"),
        format!("{f}mermaid\rx\r{f}"),
        ordinary(&"x".repeat(MAX_DIAGRAM_BODY+1),"\n"),
    ];
    for raw in rows{
        let v=p(&raw);
        assert!(v.diagram_objects.is_empty(),"{raw:?}");
        assert_eq!(v.visible,raw,"unproved diagram lost original source");
    }
    let raw=(ordinary("flowchart TD\n A-->B","\n")+"\n\n").repeat(MAX_DIAGRAM_OBJECTS+1);
    let v=p(&raw);assert_eq!(v.diagram_objects.len(),MAX_DIAGRAM_OBJECTS);
    assert!(v.diagram_diagnostics.iter().any(|d|d.reason==DiagramProjectionReason::Limits));
    let raw=format!("{f}rust\nlet a = \"mermaid\";\n{f}");
    let v=p(&raw);assert_eq!(v.code_blocks.len(),1);assert!(v.diagram_objects.is_empty());
}

#[test]
fn diagram_no_implicit_source_normalization_and_delimiter_injection() {
    let f=char::from(96).to_string().repeat(3);
    let t=token("flowchart TD\r\n  A[起点] --> B[终点]","\r\n",'~',(4,6)," MERMAID ","  ");
    let raw=format!("Before\r\n\r\n{t}\r\n\r\nAfter\r\n");
    let v=p(&raw);let d=v.diagram_objects.first().unwrap();let at=d.source.start;
    assert!(v.plan_diagram_edit(&raw,at,(4,1),d.body_text()).unwrap().is_none());
    let requested="flowchart TB\n  A --> B\n  B --> C";
    let normalized=requested.replace('\n',"\r\n");
    let mut want=raw.clone();want.replace_range(d.body_source(),&normalized);
    let ch=v.plan_diagram_edit(&raw,at,(4,1),requested).unwrap().unwrap();
    assert_eq!(ch.expected,raw);assert_eq!(ch.source_before,(4,1));assert_eq!(ch.source_after,(at,at));
    assert_eq!(ch.candidate,want);assert_eq!(ch.next.visible,v.visible);
    assert_eq!(ch.next.diagram(at).unwrap().body_text(),normalized);
    for body in ["", "   ", "flowchart TD\n~~~~~~\nother", "flowchart TD\rx", "x\u{202e}", "x\0"] {
        assert!(v.plan_diagram_edit(&raw,at,(0,0),body).is_err(),"{body:?}");
    }
    assert!(v.plan_diagram_edit(&raw.replacen("Before","X",1),at,(0,0),requested).is_err());
    let raw=format!("{f}mermaid\r\na\r\nb\nc\r\n{f}");let v=p(&raw);
    let change=v.plan_diagram_edit(&raw,0,(0,0),"a\r\nb\nnew\nc").unwrap().unwrap();
    assert_eq!(change.candidate,format!("{f}mermaid\r\na\r\nb\nnew\nc\r\n{f}"));
}

#[test]
fn certified_diagram_insert_remove_only_exact_token() {
    for raw in ["","Before\n\nAfter\n","Before\r\n\r\nAfter\r\n"] {
        let eol=if raw.contains("\r\n"){"\r\n"}else{"\n"};
        let at=if raw.is_empty(){0}else{"Before".len()+eol.len()};
        let v=p(raw);
        let body="flowchart TD\n A[Start] --> B[End]";
        let ch=v.plan_diagram_insert(raw,(at,at),body).unwrap();
        let d=ch.next.diagram(ch.source_after.0).unwrap();
        let expected=if raw.is_empty(){ordinary(&body.replace('\n',eol),eol)+eol}
            else {format!("Before{eol}{eol}{}{eol}{eol}After{eol}",ordinary(&body.replace('\n',eol),eol))};
        assert_eq!(ch.candidate,expected);assert!(ch.next.diagram_anchor_selection(ch.source_after));
        let rm=ch.next.plan_diagram_remove(&ch.candidate,d.source.start,(at,at)).unwrap();
        let mut want=ch.candidate.clone();want.replace_range(d.source.clone(),"");
        assert_eq!(rm.candidate,want);assert!(rm.next.diagram_objects.is_empty());
    }
    let body="flowchart TD\n A-->B";let f=char::from(96).to_string().repeat(3);
    let raw="Before\n\nAfter";let v=p(raw);
    assert!(v.plan_diagram_insert(raw,(1,1),body).is_err());
    assert!(v.plan_diagram_insert(raw,(7,7),&format!("{body}\n{f}\nextra")).is_err());
    let raw=ordinary(body,"\n");let v=p(&raw);
    assert_eq!(v.plan_diagram_remove(&raw,0,(0,0)).unwrap().candidate,"");
}

#[test]
fn body_classes_share_canonical_protection_not_hidden_authority() {
    let eol="\r\n";let d=ordinary("flowchart TD\r\n A-->B",eol);
    let m="$$\r\n\\frac{1}{2}\r\n$$";
    let code=format!("{f}rust{eol}fn f(){{}}{eol}{f}",f=char::from(96).to_string().repeat(3));
    let raw=format!("Before{eol}{eol}{d}{eol}{eol}{m}{eol}{eol}![Same](a.png){eol}{eol}{code}{eol}{eol}{d}{eol}{eol}{m}{eol}{eol}- [ ] Same{eol}- [ ] Same{eol}");
    let v=p(&raw);
    assert_eq!((v.diagram_objects.len(),v.math_objects.len(),v.images.len(),v.code_blocks.len(),v.lines.len()),(2,2,1,1,2));
    let first=&v.diagram_objects[0];let second=&v.diagram_objects[1];let a=second.anchor;
    assert!(v.source_selection(a,a).is_err()&&v.source_selection(0,a+2).is_err()&&v.source_selection(a+2,0).is_err());
    for op in [StructuralEdit::Delete,StructuralEdit::Backspace,StructuralEdit::Cut,StructuralEdit::Indent,StructuralEdit::Outdent,StructuralEdit::Enter] {
        assert!(v.structural_edit(&raw,(a,a),op).is_err());
        assert!(v.structural_edit(&raw,(0,a+2),op).is_err());
    }
    assert!(v.preserves_body_objects_for_explicit_patch(&raw,0..0,"# "));
    assert!(!v.preserves_body_objects_for_explicit_patch(&raw,second.body_source(),"unsafe"));
    assert!(!v.preserves_body_objects_for_explicit_patch(&raw,second.source.start..second.source.start,"x"));
    let plain=p("Before\n\n");
    assert!(!plain.preserves_body_objects_for_explicit_patch("Before\n\n",8..8,&d));
    let ch=v.plan_diagram_edit(&raw,second.source.start,(4,1),"flowchart LR\n A-->B\n B-->C").unwrap().unwrap();
    assert_eq!(ch.next.diagram_objects[0],*first);assert_eq!(ch.next.math_objects[0],v.math_objects[0]);
    assert_eq!(ch.next.math_objects[1].source_snapshot(),v.math_objects[1].source_snapshot());
    assert_eq!(ch.next.images,v.images);assert_eq!(ch.next.code_blocks,v.code_blocks);
    assert_eq!(ch.next.lines.last().unwrap().row,v.lines.last().unwrap().row+1);
    assert_eq!(ch.next.visible,v.visible);
    let math=v.plan_math_edit(&raw,v.math_objects[0].source.start,(0,0),"x\n+ y").unwrap().unwrap();
    assert_eq!(math.next.diagram_objects[0],*first);assert_eq!(math.next.diagram_objects[1].source_snapshot(),second.source_snapshot());
    let image=v.plan_image_edit(&raw,v.images[0].source.start,(0,0),"Other","assets/long.png").unwrap().unwrap();
    assert_eq!(image.next.diagram_objects[0],*first);assert_eq!(image.next.diagram_objects[1].source_snapshot(),second.source_snapshot());
    let task=v.toggle_task(&raw,v.lines.last().unwrap().row).unwrap();
    assert_eq!(task.next.diagram_objects,v.diagram_objects);
    let mut shown=v.visible.clone();shown.insert(2,'Q');
    let change=v.plan(&raw,(2,2),&shown,3).unwrap();
    assert_eq!(change.next.diagram_objects[0].source.start,first.source.start+1);
    assert_eq!(change.next.diagram_objects[1].source_snapshot(),second.source_snapshot());
}
