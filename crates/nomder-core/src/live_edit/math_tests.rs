use super::{MathKind,MathProjectionReason,Projection,Refusal,StructuralEdit,MAX_MATH_BODY,MAX_MATH_OBJECTS};
fn p(raw:&str)->Projection{Projection::parse(raw).unwrap()}

#[test]
fn standalone_dollar_and_fence_exact_spelling_matrix(){
    let mut count=0;
    for (body,kind) in [("x^2",0),("\\frac{1}{2}+\\sqrt{x}",0),("中文😀+e\u{301}",0),("x\\$y",0),("  y^3  ",0)]{
        assert_eq!(kind,0);
        for lead in ["","  "]{for tail in ["","  ","\t"]{for eol in ["","\n","\r\n"]{
            let raw=format!("{lead}$${body}$${tail}{eol}");
            let v=p(&raw);assert_eq!(v.math_objects.len(),1,"{raw:?}: {:?}",v.math_diagnostics);
            let m=&v.math_objects[0];assert_eq!(m.kind,MathKind::DollarLine);assert_eq!(m.body_text(),body);assert_eq!(m.source_snapshot(),raw.strip_suffix(eol).unwrap_or(&raw)); // empty suffix preserves all
            assert_eq!(v.visible,eol);assert_eq!(m.anchor,0);assert_eq!(v.caret(0),Err(Refusal::Structural));count+=1;
        }}}
    }
    for body in ["x^2","\\frac{1}{2}+\\sqrt{x}","中文😀+e\u{301}","x\\$y","  y^3  "]{
        for eol in ["\n","\r\n"]{for tail in ["","\n","\r\n"]{for (lead,open_tail,close_tail) in [("","",""),("  ","","  "),("","  ","  ")]{
            let raw=format!("{lead}$${open_tail}{eol}{body}{eol}$${close_tail}{tail}");
            let v=p(&raw);assert_eq!(v.math_objects.len(),1,"{raw:?}: {:?}",v.math_diagnostics);let m=&v.math_objects[0];
            assert_eq!(m.kind,MathKind::DollarBlock);assert_eq!(m.body_text(),body);assert_eq!(m.source_snapshot(),&raw[..raw.len()-tail.len()]);assert_eq!(v.visible,tail);count+=1;
        }}}
        for mark in ['`','~']{for widths in [(3,3),(4,5)]{for (lang,kind) in [("math",MathKind::MathFence),("LATEX",MathKind::LatexFence),(" Math ",MathKind::MathFence),("latex\t",MathKind::LatexFence)]{
            for eol in ["\n","\r\n"]{for tail in ["","\n","\r\n"]{
                let open=mark.to_string().repeat(widths.0);let close=mark.to_string().repeat(widths.1);
                let raw=format!("{open}{lang}{eol}{body}{eol}{close}  {tail}");
                let v=p(&raw);assert_eq!(v.math_objects.len(),1,"{raw:?}: {:?}",v.math_diagnostics);let m=&v.math_objects[0];
                assert_eq!(m.kind,kind);assert_eq!(m.body_text(),body);assert_eq!(m.source_snapshot(),&raw[..raw.len()-tail.len()]);assert_eq!(v.visible,tail);assert!(v.code_blocks.is_empty());count+=1;
            }}
        }}}
    }
    println!("certified math grammar cases {count}");assert!(count>=600);
}
#[test]
fn unsupported_and_split_root_fallback_is_exact(){
    let invalid=["$$$$","$$ $$","$$$x$$$","\\$$x$$","Before $$x$$ after","Before\n$$\nx\n$$","$$\nx\n$$\nAfter",
        "$$\nx\n$$\n$$\ny\n$$","$$\nx\n\ny\n$$",
        "$$\nx","$$\rx\r$$","$$x\u{202e}$$","$\nx\n$","\\[x\\]","\\[\nx\n\\]","> $$x$$","- item\n  $$x$$",
        "```math,title\nx\n```","```math escaped\nx\n```","```math\nx","```math\n```","```math\n \n```","  ```math\nx\n  ```"];
    for raw in invalid{let v=p(raw);assert!(v.math_objects.is_empty(),"{raw:?}");assert_eq!(v.visible,raw,"unproven formula syntax lost exact original: {raw:?} {:?}",v.math_diagnostics);}
    for raw in ["```tex\nx\n```","```rust\n$$\n- [ ] text\n$$\n```"]{
        let v=p(raw);assert_eq!(v.code_blocks.len(),1,"{raw:?}");assert!(v.math_objects.is_empty());
    }
    let large=format!("$${}$$","x".repeat(MAX_MATH_BODY+1));let v=p(&large);assert_eq!(v.visible,large);assert!(v.math_diagnostics.iter().any(|d|d.reason==MathProjectionReason::Limits));
    let raw="$$x$$\n\n".repeat(MAX_MATH_OBJECTS+1);let v=p(&raw);assert_eq!(v.math_objects.len(),MAX_MATH_OBJECTS);assert!(v.math_diagnostics.iter().any(|d|d.reason==MathProjectionReason::Limits));
    let raw="$$\n\\begin{aligned}\nx &= y\\\\\nx &= z\n\\end{aligned}\n$$";
    assert_eq!(p(raw).math_objects.len(),1);
}
#[test]
fn math_edit_preserves_source_delimiters_and_other_objects(){
    let token="$$\r\n  \\frac{1}{2}\r\n$$  ";
    let raw=format!("Before\r\n\r\n{token}\r\n\r\n![A](assets/a.png)\r\n\r\n```rust\r\nfn f(){{}}\r\n```\r\n\r\n{token}\r\n\r\n- [ ] same\r\n- [ ] same\r\n");
    let v=p(&raw);assert_eq!(v.math_objects.len(),2);let a=v.math_objects[1].source.start;
    let draft="  \\frac{3}{4}\n+ x^2\n中文😀";let body="  \\frac{3}{4}\r\n+ x^2\r\n中文😀";
    let old=&v.math_objects[1];let mut desired=raw.clone();desired.replace_range(old.body_source(),body);
    let ch=v.plan_math_edit(&raw,a,(4,1),draft).unwrap().unwrap();
    assert_eq!(ch.source_before,(4,1));assert_eq!(ch.source_after,(a,a));assert_eq!(ch.expected,raw);assert_eq!(ch.candidate,desired);
    assert_eq!(ch.next.math_objects[0],v.math_objects[0]);assert_eq!(ch.next.math(a).unwrap().body_text(),body);
    assert_eq!(ch.next.visible,v.visible);assert_eq!(ch.next.images,v.images);assert_eq!(ch.next.code_blocks,v.code_blocks);
    assert_eq!(ch.next.lines.last().unwrap().row,v.lines.last().unwrap().row+2);
    assert!(v.plan_math_edit(&raw,a,(0,0),old.body_text()).unwrap().is_none());
    assert!(v.plan_math_edit(&raw.replacen("1","9",1),a,(0,0),draft).is_err());
    for draft in ["","   ","x\n\ny","x\n$$\nother","x\n```\ny","x\n<pre>\ny","x\rY","x\u{202e}y"]{
        assert!(v.plan_math_edit(&raw,a,(0,0),draft).is_err(),"{draft:?}");
    }
}
#[test]
fn formula_draft_line_and_mixed_eol_semantics(){
    let raw="  $$x^2$$  \r\n";let v=p(raw);let a=v.math_objects[0].source.start;
    assert!(v.plan_math_edit(raw,a,(0,0),"x\ny").is_err());assert!(v.plan_math_edit(raw,a,(0,0),"x$$y").is_err());
    assert_eq!(v.plan_math_edit(raw,a,(0,0),"\\frac{a}{b}").unwrap().unwrap().candidate,"  $$\\frac{a}{b}$$  \r\n");
    let raw="$$\r\na\r\nb\nc\r\n$$\r\n";let v=p(raw);let m=&v.math_objects[0];
    let draft="a\r\nb\nnew\nc";
    assert_eq!(v.plan_math_edit(raw,m.source.start,(0,0),draft).unwrap().unwrap().candidate,"$$\r\na\r\nb\nnew\nc\r\n$$\r\n");
    let raw="```math\r\na\r\n```\r\n";let v=p(raw);let a=v.math_objects[0].source.start;
    assert_eq!(v.plan_math_edit(raw,a,(0,0),"a\n\nb").unwrap().unwrap().candidate,"```math\r\na\r\n\r\nb\r\n```\r\n");
    assert!(v.plan_math_edit(raw,a,(0,0),"a\n```\nb").is_err());
}
#[test]
fn insert_remove_are_explicit_and_exact(){
    for (raw,at,expected) in [
        ("",0,"$$\nx^2\n$$\n"),
        ("Before\n",7,"Before\n\n$$\nx^2\n$$\n"),
        ("Before\r\n\r\nAfter\r\n",8,"Before\r\n\r\n$$\r\nx^2\r\n$$\r\n\r\nAfter\r\n"),
        ("![A](assets/a.png)\n\n",20,"![A](assets/a.png)\n\n$$\nx^2\n$$\n"),
    ] {
        let v=p(raw);let ch=v.plan_math_insert(raw,(at,at),"x^2").unwrap();assert_eq!(ch.candidate,expected,"{raw:?}");assert_eq!(ch.next.math_objects.len(),1);assert!(ch.next.math_anchor_selection(ch.source_after));
    }
    for raw in ["$$x$$","  $$x$$  \r\n","$$\nx\n$$","Before\n\n```math\nx\n```\n\nAfter\n","$$x$$\n\n$$x$$\n"]{
        let v=p(raw);let m=v.math_objects.last().unwrap();let ch=v.plan_math_remove(raw,m.source.start,(0,0)).unwrap();let mut expected=raw.to_owned();expected.replace_range(m.source.clone(),"");assert_eq!(ch.candidate,expected);assert_eq!(ch.next.math_objects.len()+1,v.math_objects.len());
    }
    let raw="Before\n\nAfter\n";let v=p(raw);assert!(v.plan_math_insert(raw,(1,1),"x").is_err());assert!(v.plan_math_insert(raw,(7,7),"x\n$$\ny").is_err());
}
#[test]
fn protected_generic_edits_and_task_translated_identity(){
    let raw="Before\r\n\r\n$$\r\nx^2\r\n$$\r\n\r\n- [ ] same\r\n- [ ] same\r\n";
    let v=p(raw);let m=&v.math_objects[0];let a=m.anchor;
    assert!(v.source_selection(a,a).is_err()&&v.source_selection(0,a+2).is_err()&&v.source_selection(a+2,0).is_err());
    for op in [StructuralEdit::Delete,StructuralEdit::Backspace,StructuralEdit::Cut,StructuralEdit::Indent,StructuralEdit::Outdent,StructuralEdit::Enter]{
        assert!(v.structural_edit(raw,(a,a),op).is_err());assert!(v.structural_edit(raw,(0,a+2),op).is_err());
    }
    let mut shown=v.visible.clone();shown.insert(2,'Q');let ch=v.plan(raw,(2,2),&shown,3).unwrap();assert_eq!(ch.source,2..2);assert_eq!(ch.next.math_objects[0].source.start,m.source.start+1);assert_eq!(ch.next.math_objects[0].source_snapshot(),m.source_snapshot());
    let row=v.lines.last().unwrap().row;let toggled=v.toggle_task(raw,row).unwrap();assert_eq!(toggled.next.math_objects,v.math_objects);
    assert!(v.preserves_math_for_explicit_patch(raw,0..0,"# "));assert!(!v.preserves_math_for_explicit_patch(raw,m.source.start..m.source.start,"# "));
    assert!(!v.preserves_math_for_explicit_patch(raw,m.body_source(),"y"));
    let plain=p("Before\n\n");assert!(!plain.preserves_math_for_explicit_patch("Before\n\n",8..8,"$$x$$"));
    assert!(!v.preserves_math_for_explicit_patch(raw,8..10,""));
}

#[test]
fn masked_standalone_operator_bodies_do_not_create_markdown_controls(){
    for body in ["x\n= y","x\n+ y","x\n- y","x\n=","- [ ] q","> x","x\n+ y\n- z\n= t"]{
        let raw=format!("Before\n\n$$\n{body}\n$$\n\nAfter\n");
        let v=p(&raw);assert_eq!(v.math_objects.len(),1,"{raw:?}: {:?}",v.math_diagnostics);
        let m=&v.math_objects[0];assert_eq!(m.body_text(),body);assert_eq!(v.visible,"Before\n\n\n\nAfter\n");assert!(v.lines.is_empty());
    }
}

#[test]
fn masked_operator_following_same_marker_list_has_independent_suffix_proof(){
    let raw="$$\n- x\n$$\n\n- [ ] Same\n- [ ] Same\n";
    let v=p(raw);assert_eq!(v.math_objects.len(),1,"{:?}",v.math_diagnostics);assert_eq!(v.lines.len(),2);
    assert_eq!(v.math_objects[0].body_text(),"- x");assert_eq!(v.visible,"\n\nSame\nSame\n");
    let row=v.lines.last().unwrap().row;let ch=v.toggle_task(raw,row).unwrap();let mut expected=raw.to_owned();
    let state=raw.rfind("[ ]").unwrap()+1;expected.replace_range(state..state+1,"x");
    assert_eq!(ch.source,state..state+1);assert_eq!(ch.replacement,"x");assert_eq!(ch.next.math_objects,v.math_objects);
    let edit=v.plan_math_edit(raw,0,(0,0),"x\n- y\n= z").unwrap().unwrap();
    assert_eq!(edit.candidate,"$$\nx\n- y\n= z\n$$\n\n- [ ] Same\n- [ ] Same\n");
    assert_eq!(edit.next.lines.len(),2);assert_eq!(edit.next.lines.last().unwrap().row,row+2);
}

#[test]
fn disjoint_table_witness_masks_only_exact_certified_formula_bytes() {
    use super::structures::SourceLines;
    use super::math::{masked_split_formulas, suspected_display_ranges};
    for eol in ["\n", "\r\n"] {
        let table = ["| A | B |", "| :--- | ---: |", "| 中文 | **same** |"].join(eol);
        for body in [r"\frac{1}{2}", "中文😀", "- x", "+ y", "= z", "> q"] {
            let formula = ["$$", body, "$$"].join(eol);
            let raw = format!("{formula}{eol}{eol}{table}{eol}{eol}After{eol}");
            let rows = SourceLines::new(&raw);
            let ranges = suspected_display_ranges(&raw);
            let (proof, objects) = masked_split_formulas(&raw, &rows, &ranges, true);
            assert_eq!(objects.len(), 1, "{raw:?}");
            let m = &objects[0];
            assert_eq!(m.hidden, 0..formula.len());
            assert_eq!(m.source_snapshot(), formula);
            assert_eq!(proof.len(), raw.len());
            assert_eq!(&proof[formula.len()..], &raw[formula.len()..]);
            assert_eq!(&proof[..2], "aa");
            let (plain, _) = masked_split_formulas(&raw, &rows, &ranges, false);
            if body == r"\frac{1}{2}" {
                assert_eq!(plain, raw, "no extra mask without a table-proof request");
            }
        }
    }
}

#[test]
fn disjoint_table_witness_never_grants_unproved_formula_context() {
    use super::structures::SourceLines;
    use super::math::{masked_split_formulas, suspected_display_ranges};
    for raw in [
        "Before\n$$\nx\n$$\n\n| A | B |\n| --- | --- |\n",
        "$$\nx\n$$\n| A | B |\n| --- | --- |\n",
        "$$\nx\n\ny\n$$\n\n| A | B |\n| --- | --- |\n",
        "> $$\n> x\n> $$\n\n| A | B |\n| --- | --- |\n",
        "$\nx\n$\n\n| A | B |\n| --- | --- |\n",
        "\\[\nx\n\\]\n\n| A | B |\n| --- | --- |\n",
        "Before $$x$$ after\n\n| A | B |\n| --- | --- |\n",
    ] {
        let ranges = suspected_display_ranges(raw);
        let (proof, objects) = masked_split_formulas(raw, &SourceLines::new(raw), &ranges, true);
        assert!(objects.is_empty(), "{raw:?}");
        assert_eq!(proof, raw);
    }
}
