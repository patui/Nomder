//! Synthetic public table fixtures; all source identities are parser-proven.
use super::resolve as resolver;
use nomder_core::{
    formatting::Action as Format,
    live_edit::{CellAddress,CellLens,Projection,Style,Refusal,MAX_TABLE_DIAGNOSTICS,TableProjectionReason},
    table_edit::{Action,Alignment,Row},
};
fn p(raw:&str)->Projection {Projection::parse_with_tables(raw,resolver).unwrap()}
fn addr(v:&Projection,t:usize,row:Row,col:usize)->CellAddress {CellAddress{table_start:v.tables[t].source.start,row,column:col}}
fn fixture(body:&str)->String {format!("Before\r\n\r\n| left | right |\r\n| :--- | ---: |\r\n| {body} | Same |\r\n\r\n- [ ] Task\r\n- [ ] Task\r\n")}
fn lens(v:&Projection)->CellLens{v.cell_lens(addr(v,0,Row::Body(0),0)).unwrap()}
fn exact(v:&Projection,raw:&str,l:&CellLens,selection:(usize,usize),want:(usize,usize)){
    assert_eq!(v.cell_selection(raw,l,selection),Ok(want));
    assert_eq!(v.cell_local_selection(raw,l,want),Ok(selection));
}

#[test]
fn rich_inline_certificates_literal_context_and_styles(){
    let raw=fixture("**bold** *italic* ~~strike~~ `code` [Label](./path.md \"Title\") ***nested***");
    let v=p(&raw);assert_eq!(v.tables.len(),1,"{:?}",v.table_diagnostics);
    let l=lens(&v);
    assert_eq!(l.visible(),"bold italic strike code Label nested");
    for (needle,kind) in [("bold",Style::Strong),("italic",Style::Emphasis),("strike",Style::Strike),("code",Style::Code),("Label",Style::Link),("nested",Style::Strong),("nested",Style::Emphasis)]{
        assert!(l.runs().iter().any(|r|r.style==kind&&l.visible().get(r.range.clone())==Some(needle)),"{needle}: {kind:?}");
    }
    for body in ["# title","- item","[ ] task","R&D","__bold__","_italic_","``a`b``"]{
        let raw=fixture(body);let v=p(&raw);assert_eq!(v.tables.len(),1,"{body}: {:?}",v.table_diagnostics);
        let expected=match body{"__bold__"=>"bold","_italic_"=>"italic","``a`b``"=>"a`b",_=>body};
        assert_eq!(lens(&v).visible(),expected);
    }
}
#[test]
fn adjacent_affinity_nested_direction_and_verbatim_marker_selection(){
    let raw=fixture("**a**_b_");let v=p(&raw);let l=lens(&v);let at=l.window.start;
    assert_eq!(l.visible(),"ab");
    exact(&v,&raw,&l,(0,0),(at+2,at+2));
    exact(&v,&raw,&l,(1,1),(at+5,at+5));
    exact(&v,&raw,&l,(2,2),(at+7,at+7));
    exact(&v,&raw,&l,(2,1),(at+7,at+6));
    assert!(v.plan_cell(&raw,&l,(2,0),"X",(1,1)).is_err(),"cannot cross hidden delimiters");
    let raw=fixture("***中文***");let v=p(&raw);let l=lens(&v);let at=l.window.start;
    exact(&v,&raw,&l,(0,l.visible().len()),(at+3,at+9));
    exact(&v,&raw,&l,(l.visible().len(),0),(at+9,at+3));
    let raw_lens=v.cell_lens_at(&raw,(at+1,at)).unwrap();
    assert!(raw_lens.is_verbatim());
    let local=v.cell_local_selection(&raw,&raw_lens,(at+1,at)).unwrap();
    assert_eq!(v.cell_selection(&raw,&raw_lens,local),Ok((at+1,at)));
    assert!(v.plan_cell(&raw,&raw_lens,local,"unsafe",(6,6)).is_err());
}
#[test]
fn exact_same_run_edit_duplicate_text_and_link_target(){
    let raw=fixture("**aaaa** [aaaa](./target.md \"T\")");let v=p(&raw);let l=lens(&v);
    let at=l.window.start;let a=1;let b=2;
    let ch=v.plan_cell(&raw,&l,(b,a),"a改aa aaaa",(4,4)).unwrap().unwrap();
    let mut expected=raw.clone();expected.replace_range(at+2+a..at+2+b,"改");
    assert_eq!(ch.candidate,expected);assert_eq!(ch.source_before,(at+4,at+3));assert_eq!(ch.source_after,(at+6,at+6));
    assert_eq!(ch.next.visible,v.visible);assert_eq!(ch.next.tables[0].raw.alignment,v.tables[0].raw.alignment);
    assert_eq!(ch.next.lines.iter().map(|r|(r.row,r.display_row)).collect::<Vec<_>>(),v.lines.iter().map(|r|(r.row,r.display_row)).collect::<Vec<_>>());
    assert!(ch.candidate.contains("[aaaa](./target.md \"T\")"));
    assert!(v.plan_cell(&raw,&l,(0,4)," aaaa",(0,0)).is_err(),"entire marked run deletion deferred");
    assert!(v.plan_cell(&raw,&l,(0,0),"x",(1,1)).is_err(),"collapsed caret cannot replace whole cell");
}
#[test]
fn direct_format_add_remove_and_placeholder(){
    for (action,open,close,style) in [(Format::Bold,"**","**",Style::Strong),(Format::Italic,"*","*",Style::Emphasis),(Format::Strike,"~~","~~",Style::Strike),(Format::Code,"`","`",Style::Code)]{
        let raw=fixture("hello world");let v=p(&raw);let l=lens(&v);let a=l.window.start;
        let ch=v.plan_cell_format(&raw,&l,(5,0),(5,0),action).unwrap().unwrap();
        let mut expected=raw.clone();expected.replace_range(a..a+5,&format!("{open}hello{close}"));
        assert_eq!(ch.candidate,expected,"{action:?}");assert_eq!(ch.local_after,(5,0));assert_eq!(ch.lens.visible(),"hello world");
        assert!(ch.lens.runs().iter().any(|r|r.style==style&&r.range==(0..5)));
        let back=ch.next.plan_cell_format(&ch.candidate,&ch.lens,ch.local_after,ch.local_after,action).unwrap().unwrap();
        assert_eq!(back.candidate,raw);assert_eq!(back.source_after,(a+5,a));
        let caret=v.plan_cell_format(&raw,&l,(3,3),(0,5),action).unwrap().unwrap();
        assert_eq!(caret.candidate,expected);
        let raw=fixture("");let v=p(&raw);let l=lens(&v);
        let ch=v.plan_cell_format(&raw,&l,(0,0),(0,0),action).unwrap().unwrap();
        assert!(ch.candidate.contains(&format!("{open}text{close}")));assert_eq!(ch.local_after,(0,4));
        assert_eq!(ch.lens.visible(),"text");
    }
}
#[test]
fn unsupported_transforms_and_event_shapes_remain_source(){
    for body in ["a\\|b","&amp;","&#x4e2d;","` x `","<https://example.com>","[text][ref]","![alt](x.png)","<em>x</em>","$x$"]{
        let mut raw=fixture(body);if body=="[text][ref]"{raw.push_str("\r\n[ref]: ./url.md\r\n")}
        let v=p(&raw);
        assert!(v.tables.is_empty(),"{body}: {:?}",v.table_diagnostics);
        assert!(v.visible.contains(body),"{body}");
        assert_ne!(v.table_diagnostics[0].reason,TableProjectionReason::Native);
    }
    let raw=fixture("**abc**");let v=p(&raw);let l=lens(&v);
    for text in ["a|bc","a\nbc","a\r\nbc"]{assert!(v.plan_cell(&raw,&l,(1,1),text,(2,2)).is_err())}
}
#[test]
fn structure_actions_preserve_rich_cell_bytes_and_map_destination_caret(){
    let raw="| **same** | *same* |\r\n| --- | --- |\r\n| ~~same~~ | [same](./target.md) |\r\n| `same` | ***same*** |\r\n\r\n- [ ] Task\r\n";
    let v=p(raw);let address=addr(&v,0,Row::Body(0),1);let l=v.cell_lens(address).unwrap();
    let prior=v.cell_selection(raw,&l,(4,0)).unwrap();
    let ch=v.plan_table_action(raw,address,prior,Action::MoveRow{from:0,to:1,column:1},false).unwrap().unwrap();
    assert_eq!(ch.candidate,"| **same** | *same* |\r\n| --- | --- |\r\n| `same` | ***same*** |\r\n| ~~same~~ | [same](./target.md) |\r\n\r\n- [ ] Task\r\n");
    assert_eq!(ch.lens.address.row,Row::Body(1));assert_eq!(ch.lens.visible(),"same");
    assert_eq!(ch.source_after,(ch.lens.window.start+1,ch.lens.window.start+1));
    let a=ch.lens.address;
    let cc=ch.next.plan_table_action(&ch.candidate,a,ch.source_after,Action::MoveColumn{from:1,to:0,active:a.row},false).unwrap().unwrap();
    assert_eq!(cc.lens.address.column,0);assert_eq!(cc.lens.visible(),"same");assert!(cc.candidate.contains("| [same](./target.md) | ~~same~~ |"));
    assert_eq!(cc.next.cell_local_selection(&cc.candidate,&cc.lens,cc.source_after),Ok((0,0)));
    let align=cc.next.plan_table_action(&cc.candidate,cc.lens.address,cc.source_after,Action::Align{column:0,to:Alignment::Center,active:cc.lens.address.row},false).unwrap().unwrap();
    assert_eq!(align.next.tables[0].raw.alignment[0],Alignment::Center);
}
#[test]
fn typed_table_diagnostics_are_bounded_and_static(){
    let raw=(0..40).map(|i|format!("| A{i} | B |\n| --- | --- |\n| &amp; | text |\n\n")).collect::<String>();
    let v=p(&raw);assert_eq!(v.table_diagnostics.len(),MAX_TABLE_DIAGNOSTICS);
    assert_eq!(v.table_diagnostics_omitted,40-MAX_TABLE_DIAGNOSTICS);
    assert!(v.table_diagnostics.iter().all(|d|d.bytes>0&&d.rows==2&&d.columns==2&&d.reason.code().starts_with("raw_")));
    assert!(v.table_diagnostics.windows(2).all(|d|d[0].offset<d[1].offset));
}

#[test]
fn direct_inline_1728_exact_edit_cases(){
    let mut tested=0;
    for (open,close) in [("**","**"),("*","*"),("~~","~~"),("`","`"),("[","](./url.md \"T\")"),("***","***")]{
        for text in ["alpha","aaaa","中文","A🙂B"]{
            let boundaries=text.char_indices().map(|(i,_)|i).chain(std::iter::once(text.len())).collect::<Vec<_>>();
            let i=boundaries[1];let j=boundaries[2];
            for endings in ["\n","\r\n","mixed"]{for outer in 0..4{
                let mut raw="Before\r\n\r\n".to_owned();
                let marked=format!("{open}{text}{close}");
                for (r,value) in ["Same | Same",":--- | ---:",&format!("{marked} | Same")].into_iter().enumerate(){
                    if outer&1!=0{raw.push_str("| ")}raw.push_str(value);if outer&2!=0{raw.push_str(" |  ")}
                    raw.push_str(if endings=="mixed"{if r%2==0{"\r\n"}else{"\n"}}else{endings});
                }
                let v=p(&raw);assert_eq!(v.tables.len(),1,"{raw:?} {:?}",v.table_diagnostics);let l=lens(&v);
                assert_eq!(l.visible(),text);
                let base=l.window.start+open.len();
                let cases=[((0,0),0,0,"改"),((text.len(),text.len()),text.len(),text.len(),"改"),
                    ((i,j),i,j,"界"),((j,i),i,j,"界"),((0,text.len()),0,text.len(),"改🙂"),((text.len(),0),0,text.len(),"改🙂")];
                for (sel,a,b,ins) in cases{
                    let mut proposed=text.to_owned();proposed.replace_range(a..b,ins);
                    let mut expected=raw.clone();expected.replace_range(base+a..base+b,ins);
                    let after=a+ins.len();
                    let ch=v.plan_cell(&raw,&l,sel,&proposed,(after,after)).unwrap_or_else(|e|panic!("{raw:?} {sel:?} {proposed:?}: {e:?}")).unwrap();
                    assert_eq!(ch.candidate,expected);assert_eq!(ch.source_before,(base+sel.0,base+sel.1));assert_eq!(ch.source_after,(base+after,base+after));
                    tested+=1;
                }
            }}
        }
    }
    assert_eq!(tested,1728);
}

#[test]
fn stale_same_length_and_second_identical_table_are_not_confused(){
    let raw="| **same** | same |\r\n| --- | --- |\r\n| [same](./one.md) | same |\r\n\r\n| **same** | same |\r\n| --- | --- |\r\n| [same](./one.md) | same |";
    let v=p(raw);assert_eq!(v.tables.len(),2);
    let a=addr(&v,1,Row::Body(0),0);let l=v.cell_lens(a).unwrap();
    let ch=v.plan_cell(raw,&l,(1,1),"s改ame",(4,4)).unwrap().unwrap();
    assert_eq!(&ch.candidate[..v.tables[0].source.end],&raw[..v.tables[0].source.end]);
    assert!(ch.candidate.ends_with("| [s改ame](./one.md) | same |"));
    let mut stale=raw.to_owned();stale.replace_range(l.window.start+1..l.window.start+5,"xxxx");
    assert_eq!(stale.len(),raw.len());
    assert_eq!(v.plan_cell(&stale,&l,(1,1),"s改ame",(4,4)).unwrap_err(),Refusal::Stale);
}
#[test]
fn code_ticks_and_authored_cell_trivia_remain_exact(){
    let raw="| A | B |\n| --- | --- |\r\n| \t  ``a`b`` \t | Same |  ";
    let v=p(raw);assert_eq!(v.tables.len(),1,"{:?}",v.table_diagnostics);
    let l=lens(&v);assert_eq!(l.visible(),"a`b");
    let at=l.window.start;let ch=v.plan_cell(raw,&l,(3,2),"a`改",(5,5)).unwrap().unwrap();
    let mut expected=raw.to_owned();expected.replace_range(at+4..at+5,"改");
    assert_eq!(ch.candidate,expected);
    assert!(ch.candidate.ends_with("| \t  ``a`改`` \t | Same |  "));
    assert!(v.plan_cell(raw,&l,(0,0),"`a`b",(1,1)).is_err(),"changed code delimiter cannot be guessed");
}
#[test]
fn format_unsafe_range_and_selected_payload_boundaries_refused(){
    let raw=fixture("**one** _two_");let v=p(&raw);let l=lens(&v);
    assert!(v.plan_cell_format(&raw,&l,(0,7),(0,7),Format::Strike).is_err());
    assert!(v.plan_cell_format(&raw,&l,(0,0),(4,7),Format::Bold).is_err(),"unrelated word selection");
    assert!(v.plan_cell_format(&raw,&l,(0,3),(0,3),Format::Heading(2)).is_err());
    let raw=fixture("one two");let v=p(&raw);let l=lens(&v);
    assert!(v.plan_cell_format(&raw,&l,(3,4),(3,4),Format::Code).is_err(),"normalized padding is unsupported");
    assert!(v.plan_cell(&raw,&l,(4,7),"two",(3,3)).is_err(),"selected suffix cannot erase prefix");
}
#[test]
fn one_unproved_cell_falls_back_as_complete_table_not_partial_hidden_bytes(){
    let raw="| **good** | &amp; |\r\n| --- | --- |\r\n| *safe* | plain |\r\n\r\n| **good** | plain |\r\n| --- | --- |\r\n| *safe* | plain |";
    let v=p(raw);assert_eq!(v.tables.len(),1);
    assert!(v.visible.contains("| **good** | &amp; |"));
    assert!(v.visible.contains("| *safe* | plain |\r\n"));
    assert_eq!(v.table_diagnostics.len(),2);
    assert_eq!(v.table_diagnostics[0].reason,TableProjectionReason::InlineSpelling);
    assert_eq!(v.table_diagnostics[1].reason,TableProjectionReason::Native);
    assert!(v.tables[0].source.start>v.table_diagnostics[0].offset);
    assert_eq!(v.tables[0].cell_visible(Row::Header,0),Some("good"));
}

#[test]
fn format_removes_unique_outer_nested_run_without_touching_inner_delimiters(){
    let raw=fixture("***nested***");let v=p(&raw);let l=lens(&v);assert_eq!(l.visible(),"nested");
    let start=l.window.start;
    let ch=v.plan_cell_format(&raw,&l,(6,0),(6,0),Format::Italic).unwrap().unwrap();
    let mut expected=raw.clone();expected.replace_range(start..start+12,"**nested**");
    assert_eq!(ch.candidate,expected);
    assert_eq!(ch.local_after,(6,0));assert_eq!(ch.source_after,(start+8,start+2));
    assert_eq!(ch.lens.runs(), &[nomder_core::live_edit::Run{range:0..6,style:Style::Strong}]);
    assert_eq!(ch.next.cell_local_selection(&ch.candidate,&ch.lens,ch.source_after),Ok((6,0)));
    let caret=v.plan_cell_format(&raw,&l,(3,3),(0,6),Format::Italic).unwrap().unwrap();
    assert_eq!(caret.candidate,expected);assert_eq!(caret.local_after,(3,3));
    assert_eq!(caret.source_after,(start+5,start+5));
}
#[test]
fn format_caret_inside_multiword_style_removes_whole_run_and_preserves_caret(){
    let raw=fixture("**many words** [Label](./unchanged.md \"T\")");let v=p(&raw);let l=lens(&v);
    let start=l.window.start;
    let ch=v.plan_cell_format(&raw,&l,(7,7),(5,10),Format::Bold).unwrap().unwrap();
    let mut expected=raw.clone();expected.replace_range(start..start+14,"many words");
    assert_eq!(ch.candidate,expected);assert_eq!(ch.local_after,(7,7));
    assert_eq!(ch.source_after,(start+7,start+7));assert_eq!(ch.lens.visible(),l.visible());
    assert!(ch.candidate.contains("[Label](./unchanged.md \"T\")"));
    assert!(ch.lens.runs().iter().any(|r|r.style==Style::Link));
}
#[test]
fn alternate_inline_delimiter_preserves_existing_nested_mark_identity(){
    let raw=fixture("**hello**");let v=p(&raw);let l=lens(&v);let a=l.window.start;
    let ch=v.plan_cell_format(&raw,&l,(5,0),(5,0),Format::Italic).unwrap().unwrap();
    let mut expected=raw.clone();expected.replace_range(a..a+9,"**_hello_**");
    assert_eq!(ch.candidate,expected,"must preserve old strong marker ownership, not reparse it as outer italic");
    assert_eq!(ch.local_after,(5,0));assert_eq!(ch.source_after,(a+8,a+3));
    assert_eq!(ch.lens.visible(),"hello");
    assert!(ch.lens.runs().iter().any(|r|r.style==Style::Strong&&r.range==(0..5)));
    assert!(ch.lens.runs().iter().any(|r|r.style==Style::Emphasis&&r.range==(0..5)));
    let restored=ch.next.plan_cell_format(&ch.candidate,&ch.lens,(5,0),(5,0),Format::Italic).unwrap().unwrap();
    assert_eq!(restored.candidate,raw);
}
#[test]
fn format_ambiguous_same_style_seam_refuses_and_other_cell_proofs_are_untouched(){
    let raw="| **a**__b__ | [Label](./target.md \"T\") |\r\n| --- | --- |\r\n| ***nest*** | `literal` |";
    let v=p(raw);assert_eq!(v.tables.len(),1,"{:?}",v.table_diagnostics);
    let a=addr(&v,0,Row::Header,0);let l=v.cell_lens(a).unwrap();
    assert_eq!(l.visible(),"ab");
    assert_eq!(l.runs().iter().filter(|r|r.style==Style::Strong).count(),2);
    assert!(v.plan_cell_format(raw,&l,(1,1),(1,1),Format::Bold).is_err(),"ambiguous seam must not select either style");
    // Removing the first run would create intraword underscores in
    // a__b__, losing the second mark. The whole parser correctly refuses.
    assert!(v.plan_cell_format(raw,&l,(1,0),(1,0),Format::Bold).is_err());
    let ch=v.plan_cell_format(raw,&l,(2,1),(2,1),Format::Bold).unwrap().unwrap();
    assert_eq!(ch.candidate,"| **a**b | [Label](./target.md \"T\") |\r\n| --- | --- |\r\n| ***nest*** | `literal` |");
    for (r,c) in [(Row::Header,1),(Row::Body(0),0),(Row::Body(0),1)]{
        let before=v.cell_lens(addr(&v,0,r,c)).unwrap();
        let after=ch.next.cell_lens(addr(&ch.next,0,r,c)).unwrap();
        assert_eq!(before.visible(),after.visible());
        assert_eq!(before.runs(),after.runs());
        assert_eq!(raw.get(before.window),ch.candidate.get(after.window));
    }
}

#[test]
fn cell_space_at_right_edge_exits_concealed_inline_spans(){
    for (body,want) in [("**bold**","**bold** "),("*it*","*it* "),("~~st~~","~~st~~ "),("`code`","`code` "),("[Label](./path.md)","[Label](./path.md) "),("**[l](u)**","**[l](u)** "),("[**b**](u)","[**b**](u) ")] {
        let raw=fixture(body);let v=p(&raw);let l=lens(&v);
        let vis=l.visible().to_owned();let at=vis.len();
        let mut proposed=vis.clone();proposed.insert(at,' ');
        let candidate=match v.plan_cell(&raw,&l,(at,at),&proposed,(at+1,at+1)) {
            Ok(Some(ch))=>ch.candidate,
            other=>panic!("{body:?}: {other:?}"),
        };
        assert_eq!(candidate,fixture(want),"{body:?}");
        // A space in the middle of the span stays inside it.
        if vis.len()>1 {
            let mut mid=vis.clone();mid.insert(1,' ');
            if let Ok(Some(ch))=v.plan_cell(&raw,&l,(1,1),&mid,(2,2)) {
                assert!(!ch.candidate.contains(want),"{body:?}");
            }
        }
    }
}
