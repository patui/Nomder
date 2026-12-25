use super::*;

fn enter(raw:&str,v:usize,shift:bool)->LineBreak{
    Projection::parse(raw).unwrap().line_break(raw,(v,v),shift).unwrap_or_else(|e|panic!("{raw:?} at {v}: {e:?}"))
}
#[test]
fn ordinary_enter_preserves_local_physical_line_endings_empty_and_tail(){
    for (raw,at,want,caret) in [
        ("",0,"\n",1),("Before",6,"Before\n",7),
        ("A\r\nBefore",9,"A\r\nBefore\r\n",11),
        ("A\r\nB\nC",4,"A\r\nB\n\nC",5),
        ("Before\r\n\r\nAfter",8,"Before\r\n\r\n\r\nAfter",10),
        ("\r\nBefore",0,"\r\n\r\nBefore",2),
    ] {
        for shift in [false,true]{
            let c=enter(raw,at,shift);assert_eq!(c.change.candidate,want,"{raw:?}");
            assert_eq!(c.change.source_after,(caret,caret));
            assert_eq!(c.change.next.caret(c.change.next.to_display(caret)),Ok(caret));
        }
    }
}

#[test]
fn selected_unicode_enter_forward_reverse_and_visible_start_end_affinity(){
    let raw="Earlier\r\nBefore 中文🙂 tail\r\nAfter";
    let v=Projection::parse(raw).unwrap();let a=raw.find("中文").unwrap();let b=a+"中文🙂".len();
    for sel in [(a,b),(b,a)] {
        let c=v.line_break(raw,sel,false).unwrap();assert_eq!(c.change.candidate,"Earlier\r\nBefore \r\n tail\r\nAfter");
        assert_eq!(c.change.source_before,sel);assert_eq!(c.change.source_after,(a+2,a+2));
    }
    for (raw,visible,want) in [
        ("**bold**\r\n\r\nAfter",4,"**bold**\r\n\r\n\r\nAfter"),
        ("**bold**",0,"\n**bold**"),
        ("[link](./a.md)",4,"[link](./a.md)\n"),
        ("# Heading",0,"\n# Heading"),
        ("# Heading",7,"# Heading\n"),
        ("_one_ and two",3,"_one_\n and two"),
        ("`code`",4,"`code`\n"),
    ]{
        let c=enter(raw,visible,false);assert_eq!(c.change.candidate,want, "{raw:?}");
        let a=c.change.source_after.0;assert_eq!(c.change.next.caret(c.change.next.to_display(a)),Ok(a));
    }
}

#[test]
fn certified_plain_double_enter_makes_actual_independent_paragraph(){
    let raw="Before\r\n\r\nAfter";let c=enter(raw,6,false);
    let v=c.change.next.to_display(c.change.source_after.0);
    let c2=c.change.next.line_break(&c.change.candidate,(v,v),false).unwrap();
    assert_eq!(c2.change.candidate,"Before\r\n\r\n\r\n\r\nAfter");
    let p=c2.change.next.to_display(c2.change.source_after.0);let mut shown=c2.change.next.visible.clone();shown.insert_str(p,"新");
    let x=c2.change.next.plan(&c2.change.candidate,(p,p),&shown,p+3).unwrap();assert_eq!(x.replacement,"新");
}

#[test]
fn list_continuations_remain_exact_source_and_task_policy(){
    for (raw,want) in [
        ("- First","- First\n- "),("009) First\r\n010) 中文","009) First\r\n010) 中文\r\n011) "),
        ("- Parent\r\n  - [X] Child","- Parent\r\n  - [X] Child\r\n  - [ ] "),
        ("- [x] Done","- [x] Done\n- [ ] "),
        ("- One\n- Two","- One\n- Two\n- "),
    ]{
        let v=Projection::parse(raw).unwrap();let c=v.line_break(raw,(v.visible.len(),v.visible.len()),false).unwrap_or_else(|e|panic!("{raw:?}: {e:?}"));
        assert_eq!(c.kind,LineBreakKind::ListContinue);assert_eq!(c.change.candidate,want);
        assert_eq!(c.change.source_after,(want.len(),want.len()));
    }
}

#[test]
fn empty_list_exit_has_real_usable_paragraph_slot_and_exact_remaining_bytes(){
    for sep in ["\n","\r\n"]{
        let cases=[
            (format!("- Item{sep}- "),format!("- Item{sep}{sep}"),"- Item".len()+2*sep.len()),
            (format!("- Parent{sep}  - Leaf{sep}  - "),format!("- Parent{sep}  - Leaf{sep}{sep}"),"- Parent".len()+"  - Leaf".len()+3*sep.len()),
            (format!("- Item{sep}- {sep}{sep}After"),format!("- Item{sep}{sep}{sep}{sep}After"),"- Item".len()+2*sep.len()),
            ("- ".into(),String::new(),0),
        ];
        for (raw,want,source_caret) in cases{
            let v=Projection::parse(&raw).unwrap();
            let at=v.lines.iter().find(|line|line.body_start==line.body_end).expect("empty item").body_start;
            let c=v.line_break(&raw,(at,at),false).unwrap_or_else(|e|panic!("{raw:?}: {e:?}"));
            assert_eq!(c.kind,LineBreakKind::ListExit);assert_eq!(c.change.candidate,want,"{raw:?}");
            assert_eq!(c.change.source_after,(source_caret,source_caret));
            let v=c.change.next.to_display(source_caret);let mut shown=c.change.next.visible.clone();shown.insert_str(v,"新增");
            let next=c.change.next.plan(&want,(v,v),&shown,v+6).unwrap_or_else(|e|panic!("{raw:?} after exit: {e:?}"));
            assert_eq!(next.source,source_caret..source_caret);assert_eq!(next.replacement,"新增");
        }
    }
}

#[test]
fn line_break_rejects_stale_bisected_and_protected_boundaries(){
    let v=Projection::parse("a\r\nb").unwrap();assert!(v.line_break("a\nb",(1,1),false).is_err());
    assert_eq!(v.line_break("a\r\nb",(2,2),false).unwrap_err(),Refusal::Boundary);
    let raw="中";let v=Projection::parse(raw).unwrap();assert!(v.line_break(raw,(1,1),false).is_err());
    let raw="Before\n\n![Local](assets/a.png)\n\nAfter";let v=Projection::parse(raw).unwrap();
    let a=v.images[0].anchor;for sel in [(a,a),(0,a+1),(a+1,0)]{assert!(v.line_break(raw,sel,false).is_err())}
    let raw="\x60\x60\x60rust\nhello\n\x60\x60\x60";let v=Projection::parse(raw).unwrap();
    assert!(v.line_break(raw,(v.code_blocks[0].visible.start,v.code_blocks[0].visible.end),false).is_err());
    let raw="**bold**";let v=Projection::parse(raw).unwrap();assert!(v.line_break(raw,(0,4),false).is_err());
}

#[test]
fn ordinary_newline_matrix_every_utf8_boundary_and_selected_direction(){
    // Independently authored plain strings (no Markdown syntax assumptions).
    for sep in ["\n","\r\n"]{
      for body in ["Alpha","中文🙂","Aé文B","hello  world"]{
       let raw=format!("First{sep}{sep}{body}{sep}{sep}Tail");
       let start="First".len()+2*sep.len();
       let points:Vec<_>=body.char_indices().map(|(i,_)|start+i).chain(std::iter::once(start+body.len())).collect();
       let view=Projection::parse(&raw).unwrap();
       for &a in &points{for &b in &points{for shift in [false,true]{
        let(lo,hi)=(a.min(b),a.max(b));
        let want=format!("{}{sep}{}",&raw[..lo],&raw[hi..]);
        let c=view.line_break(&raw,(a,b),shift).unwrap_or_else(|e|panic!("{raw:?} {a} {b} {e:?}"));
        assert_eq!(c.change.candidate,want);assert_eq!(c.change.source_before,(a,b));
        assert_eq!(c.change.source_after,(lo+sep.len(),lo+sep.len()));
       }}}
      }
    }
}
#[test]
fn selected_exact_eol_collapses_without_new_document_revision_ticket(){
    for sep in ["\n","\r\n"]{
      let raw=format!("Before{sep}After");let view=Projection::parse(&raw).unwrap();
      let a=6;let b=a+sep.len();
      for sel in [(a,b),(b,a)]{
        let c=view.line_break(&raw,sel,false).unwrap();
        assert_eq!(c.change.expected,c.change.candidate);assert_eq!(c.change.source_after,(b,b));assert_eq!(c.change.source_before,sel);
      }
    }
}
#[test]
fn quote_return_preserves_explicit_prefix_and_next_ordinary_input(){
    for sep in ["\n","\r\n"]{
       for shift in [false,true]{
        let raw=format!("> Quote{sep}{sep}After");let v=Projection::parse(&raw).unwrap();
        let c=v.line_break(&raw,(5,5),shift).unwrap_or_else(|e|panic!("{raw:?}: {e:?}"));
        assert_eq!(c.kind,LineBreakKind::QuoteContinue);
        let want=format!("> Quote{sep}> {sep}{sep}After");
        assert_eq!(c.change.candidate,want);
        let source=c.change.source_after.0;let at=c.change.next.to_display(source);
        let mut visible=c.change.next.visible.clone();visible.insert_str(at,"新");
        let x=c.change.next.plan(&want,(at,at),&visible,at+3).unwrap();assert_eq!(x.source,source..source);
       }
       for (raw,want) in [(format!("> Quote{sep}> "),format!("> Quote{sep}{sep}")),("> ".to_owned(),String::new())]{
        let v=Projection::parse(&raw).unwrap();let at=v.visible.len();let c=v.line_break(&raw,(at,at),false).unwrap_or_else(|e|panic!("{raw:?}: {e:?}"));
        assert_eq!(c.kind,LineBreakKind::QuoteExit);assert_eq!(c.change.candidate,want);
        let a=c.change.source_after.0;let v=c.change.next.to_display(a);let mut shown=c.change.next.visible.clone();shown.insert_str(v,"新");
        let plan=c.change.next.plan(&want,(v,v),&shown,v+3).unwrap();assert_eq!(plan.source,a..a);
       }
    }
}
#[test]
fn empty_exit_with_existing_blank_or_following_list_stays_source_certified(){
    for sep in ["\n","\r\n"]{
       let raw=format!("- Item{sep}- {sep}{sep}{sep}After");let v=Projection::parse(&raw).unwrap();
       let at=v.lines[1].body_start;let c=v.line_break(&raw,(at,at),false).unwrap();
       assert_eq!(c.change.candidate,format!("- Item{sep}{sep}{sep}{sep}After"));
       assert_eq!(c.change.source_after,("- Item".len()+2*sep.len(),"- Item".len()+2*sep.len()));
       for raw in [format!("- {sep}- Next"),format!("- Item{sep}- {sep}- Next"),format!("3. First{sep}4. {sep}5. Last")]{
         let v=Projection::parse(&raw).unwrap();let at=v.lines.iter().find(|r|r.body_start==r.body_end).unwrap().body_start;
         let c=v.line_break(&raw,(at,at),false).unwrap_or_else(|e|panic!("{raw:?}: {e:?}"));
         assert_eq!(c.kind,LineBreakKind::ListExit);
         let a=c.change.source_after.0;let p=c.change.next.to_display(a);let mut shown=c.change.next.visible.clone();shown.insert_str(p,"新");
         let next=c.change.next.plan(&c.change.candidate,(p,p),&shown,p+3).unwrap();assert_eq!(next.source,a..a);
         assert!(c.change.candidate.contains("Next")||c.change.candidate.contains("5. Last"));
       }
    }
}


#[test]
fn line_break_at_exact_live_budget_and_after_legacy_lone_cr_refuses_without_splice(){
    let raw="x".repeat(MAX_SOURCE_BYTES);
    let v=Projection::parse(&raw).unwrap();
    assert_eq!(v.line_break(&raw,(raw.len(),raw.len()),false).unwrap_err(),Refusal::Limit);
    let raw="a\rb";let v=Projection::parse(raw).unwrap();
    assert_eq!(v.line_break(raw,(2,2),false).unwrap_err(),Refusal::Boundary);
}


#[test]
fn list_word_boundary_preserves_original_separator_and_selected_body_one_ticket(){
    for sep in ["\n","\r\n"]{
       let raw=format!("- Item tail{sep}{sep}After");let v=Projection::parse(&raw).unwrap();
       let a="Item".len();let c=v.line_break(&raw,(a,a),false).unwrap_or_else(|e|panic!("{raw:?}: {e:?}"));
       assert_eq!(c.change.candidate,format!("- Item{sep}-  tail{sep}{sep}After"));
       assert_eq!(c.change.source_after,("- Item".len()+sep.len()+3,"- Item".len()+sep.len()+3));
       assert_eq!(c.change.next.visible,format!("Item{sep}tail{sep}{sep}After"));
       let raw=format!("- Item chosen tail{sep}{sep}After");let v=Projection::parse(&raw).unwrap();
       let a="Item".len();let b="Item chosen".len();
       for sel in [(a,b),(b,a)]{
          let c=v.line_break(&raw,sel,false).unwrap_or_else(|e|panic!("{raw:?}: {e:?}"));
          assert_eq!(c.change.expected,raw);assert_eq!(c.change.candidate,format!("- Item{sep}-  tail{sep}{sep}After"));
          assert_eq!(c.change.source_before,if sel.0<sel.1{(a+2,b+2)}else{(b+2,a+2)});
       }
       // The present native list certificate cannot safely support a
       // multi-physical-row body. Refuse without making an empty row that
       // would reject the next user's glyph; Source is explicit escape.
       assert_eq!(v.line_break(&raw,(a,a),true).unwrap_err(),Refusal::Structural);
       assert_eq!(v.line_break(&raw,(a,b),true).unwrap_err(),Refusal::Structural);
    }
}
