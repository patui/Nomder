use super::{Projection,Refusal,StructuralEdit,ImageProjectionReason,MAX_IMAGE_OBJECTS};
fn p(raw:&str)->Projection{Projection::parse(raw).unwrap()}
fn edit(raw:&str,start:usize,before:(usize,usize),alt:&str,dest:&str)->String{
    let v=p(raw);let change=v.plan_image_edit(raw,start,before,alt,dest).unwrap().unwrap();
    assert_eq!(change.expected,raw);assert_eq!(change.source_before,before);assert_eq!(change.source_after,(start,start));
    assert_eq!(change.next.image(start).unwrap().alt,alt);
    change.candidate
}

#[test]
fn direct_matrix(){
    let mut n=0;
    for(alt,shown)in [("",""),("Alt","Alt"),("中文😀","中文😀"),("a\\!","a!"),("a\\[b\\]","a[b]"),("A & B","A & B"),("A\\&amp;","A&amp;")]{
        for(dest,sem)in [("a.png","a.png"),("<a b.png>","a b.png"),("a(b).png","a(b).png"),("<a(b).png>","a(b).png"),("https://example.com/a?x=1&y=2","https://example.com/a?x=1&y=2"),("<https://example.com/a?x=1\\&y=2>","https://example.com/a?x=1&y=2"),("",""),("<>","")]{
            for title in [""," \"T\""," 'T'"," (T)","\t\"T\\! \" "," \"\""] {
                for lead in ["","  "] {for tail in ["","  "] {for eol in ["","\n","\r\n"]{
                    let token=format!("![{alt}]({dest}{title})");
                    // A leading space before a title without a destination
                    // can be parsed as a destination; don't assert that grammar.
                    if dest.is_empty()&&!title.is_empty(){continue}
                    let raw=format!("{lead}{token}{tail}{eol}");
                    let v=p(&raw);assert_eq!(v.images.len(),1,"{raw:?} {:?}",v.image_diagnostics);
                    let obj=&v.images[0];assert_eq!(&raw[obj.source.clone()],token);assert_eq!(obj.alt,shown);assert_eq!(obj.destination,sem);
                    assert_eq!(obj.source_snapshot(),format!("{lead}{token}{tail}"));assert_eq!(v.visible,eol);
                    assert_eq!(obj.anchor,0);assert_eq!(v.caret(0),Err(Refusal::Structural));
                    assert!(v.source_selection(0,eol.len()).is_err());
                    n+=1;
                }}}
            }
        }
    }
    println!("certified image grammar cases {n}");assert!(n>=3000);
}

#[test]
fn unsupported_grammar(){
 for raw in ["Intro ![A](a.png)","![A](a.png) trail","![A](a.png)\n![B](b.png)\n","- ![A](a.png)\n","> ![A](a.png)\n","![A][r]\n\n[r]: a.png\n","![a *b*](a.png)\n","![A &amp; B](a.png)\n","![A](a&amp;b.png)\n","![A](a.png \"a &amp; b\")\n","![A](a.png\n \"T\")\n","~~~md\n![A](a.png)\n~~~\n","![A](broken\n"] {
   let v=p(raw);assert!(v.images.is_empty(),"{raw:?}");
   assert!(!v.visible.is_empty());
 }
 let raw="![A](a.png)\n\n".repeat(MAX_IMAGE_OBJECTS+1);
 let v=p(&raw);assert_eq!(v.images.len(),MAX_IMAGE_OBJECTS);assert!(v.image_diagnostics.iter().any(|d|d.reason==ImageProjectionReason::Limits));assert!(v.visible.contains("![A]"));
}

#[test]
fn edit_selected_exact_trivia_and_field_only(){
 let raw="Before\r\n\r\n  ![A](<assets/a b.png>  'T')  \r\n\r\n![A](assets/a.png)\r\n\r\nAfter\r\n";
 let i=raw.find("![A]").unwrap();let j=raw.rfind("![A]").unwrap();
 assert_eq!(edit(raw,i,(4,1),"新😀","assets/a b.png"),raw.replacen("![A]","![新😀]",1));
 let out=edit(raw,j,(j,j),"A","assets/new space.png");assert_eq!(out,raw.replacen("![A](assets/a.png)","![A](<assets/new space.png>)",1));
 let out=edit(raw,i,(0,0),"a![b]","assets/a b.png");assert_eq!(out,raw.replacen("![A]","![a\\!\\[b\\]]",1));
 let v=p(raw);assert!(v.plan_image_edit(raw,i,(0,0),"A","assets/a b.png").unwrap().is_none());
 assert!(v.plan_image_edit(raw,i,(0,0),"A","../escape.png").is_err());
 assert!(v.plan_image_edit(raw,i,(0,0),"bad\nalt","assets/b.png").is_err());
 assert!(v.plan_image_edit(&raw.replacen("A]","B]",1),i,(0,0),"Q","b.png").is_err());
}

#[test]
fn remove_exact_row_and_image_only_eof(){
 for raw in ["![A](a.png)","  ![A](a.png)  \r\n","Before\r\n\r\n![A](a.png)\r\n\r\n![A](a.png)\r\n\r\nAfter\r\n"]{
  let v=p(raw);let i=v.images.last().unwrap();let ch=v.plan_image_remove(raw,i.source.start,(0,0)).unwrap();
  let mut desired=raw.to_owned();desired.replace_range(i.source.clone(),"");
  assert_eq!(ch.candidate,desired);assert_eq!(ch.next.images.len()+1,v.images.len());assert_eq!(ch.source_after,(i.source.start,i.source.start));
 }
}

#[test]
fn ordinary_edit_and_task_keep_exact_objects_and_block_crossing(){
 let raw="Before\r\n\r\n![A](a.png)\r\n\r\n- [ ] same\r\n- [ ] same\r\n";
 let v=p(raw);let a=v.images[0].anchor;assert_eq!(v.caret(a),Err(Refusal::Structural));
 for op in [StructuralEdit::Delete,StructuralEdit::Backspace,StructuralEdit::Cut,StructuralEdit::Indent,StructuralEdit::Outdent,StructuralEdit::Enter]{
   assert!(v.structural_edit(raw,(0,a+2),op).is_err());
   assert!(v.structural_edit(raw,(a,a),op).is_err());
 }
 let mut shown=v.visible.clone();shown.insert(2,'X');let ch=v.plan(raw,(2,2),&shown,3).unwrap();
 assert_eq!(ch.source,2..2);assert_eq!(ch.replacement,"X");assert_eq!(ch.next.images[0].source.start,v.images[0].source.start+1);
 assert_eq!(ch.next.images[0].source_snapshot(),"![A](a.png)");
 let r=v.lines.last().unwrap().row;let check=v.toggle_task(raw,r).unwrap();
 assert_eq!(check.next.images,v.images);
}

#[test]
fn explicit_toolbar_patch_keeps_existing_native_picture(){
 let raw="Before\n\n![A](a.png)\n\nAfter\n\n";
 let v=p(raw);let start=v.images[0].source.start;
 assert!(v.preserves_images_for_explicit_patch(raw,0..0,"# "));
 assert!(v.preserves_images_for_explicit_patch(raw,raw.len()..raw.len(),"![B](b.png)"));
 assert!(!v.preserves_images_for_explicit_patch(raw,start..start,"# "));
 assert!(!v.preserves_images_for_explicit_patch(raw,start..start+1,""));
 // Removing the empty separator fuses the image with prior prose.
 assert!(!v.preserves_images_for_explicit_patch(raw,7..8,""));
}

#[test]
fn live_blank_line_image_insertion_certified_separators_exact(){
 use crate::formatting::insert::{Destination,live_image_reference};
 let dest=Destination::parse("assets/a.png").unwrap();
 let mut checked=0;
 for eol in ["\n","\r\n"]{
  for (raw,at,want) in [
    (format!("Before{eol}{eol}After{eol}"),"Before".len()+eol.len(),format!("Before{eol}{eol}![Label](<assets/a.png>){eol}{eol}After{eol}")),
    (format!("Before{eol}"),"Before".len()+eol.len(),format!("Before{eol}{eol}![Label](<assets/a.png>){eol}")),
    (String::new(),0,format!("![Label](<assets/a.png>){eol}")),
  ]{
    if raw.is_empty()&&eol=="\r\n"{continue}
    let patch=live_image_reference(&raw,[at;2],"Label",&dest).unwrap();let mut actual=raw.clone();actual.replace_range(patch.range.clone(),&patch.replacement);
    assert_eq!(actual,want,"{raw:?}");
    let old=p(&raw);let next=p(&actual);assert_eq!(next.images.len(),1);
    assert!(old.patch_creates_native_image(&raw,patch.range,&patch.replacement));
    let a=next.to_display(patch.selection[0]);assert_eq!(next.source_selection(a,a).unwrap(),(patch.selection[0],patch.selection[1]));checked+=1;
  }
 }
 assert_eq!(checked,5);
 let raw="![A](assets/a.png)\r\n\r\n";
 let at=raw.len();let patch=live_image_reference(raw,[at;2],"B",&dest).unwrap();
 let old=p(raw);assert!(old.preserves_images_for_explicit_patch(raw,patch.range.clone(),&patch.replacement));
 assert!(old.patch_creates_native_image(raw,patch.range,&patch.replacement));
 // Inline insertion deliberately stays raw rather than pretending a native row.
 let patch=live_image_reference("Before", [3;2], "Label",&dest).unwrap();
 let mut text="Before".to_owned();text.replace_range(patch.range,&patch.replacement);
 assert!(p(&text).images.is_empty());
}

#[test]
fn inline_images_render_in_rich_paragraphs_lists_and_quotes(){
    for raw in [
        "Intro ![A](a.png) end\n",
        "Paragraph text ![Untitled](assets/Untitled-0f2db0f5.jpg) after text.\n",
        "- 模型是否支持自动检测或夹杂，以卡 0a![Untitled](assets/Untitled-0f2db0f5.jpg)对已加载模型的能力核对为\n",
        "- ![A](a.png)\n",
        "1. x ![A](./assets/a.png)\n",
        "- [ ] x ![A](a.png)\n",
        "> quote ![A](a.png) end\n",
        "Dot ![A](./assets/a.png) x\n",
        "Space ![pic](<assets/pic one.png>) x\n",
        "CJK ![图片](assets/图片.png) x\n",
        "![A](a.png)\n![B](b.png)\n",
        "text ![A](a.png) and ![B](b.png)\n",
    ]{
        let v=p(raw);
        assert!(v.raw_blocks.is_empty(),"{raw:?} {:?}",v.raw_blocks);
        assert!(v.images.is_empty(),"{raw:?}");
        assert!(!v.inline_images.is_empty(),"{raw:?}");
        for i in &v.inline_images{
            let shown=&v.visible[i.display.clone()];
            assert_eq!(shown,&raw[i.source.clone()],"{raw:?}");
            assert!(shown.starts_with("!["),"{shown:?}");
        }
    }
    let v=p("text ![A](a.png) and ![B](<b c.png>)\n");
    assert_eq!(v.inline_images.iter().map(|i|i.destination.as_str()).collect::<Vec<_>>(),["a.png","b c.png"]);
    // Standalone block images keep their native widget and are not inline.
    let v=p("![A](a.png)\n");
    assert_eq!(v.images.len(),1);assert!(v.inline_images.is_empty());
    // Preview shows only alt text for images in headings and table cells.
    for raw in ["## head ![A](a.png)\n","| a | b |\n|---|---|\n| ![A](a.png) | c |\n","![A][missing]\n","```\n![A](a.png)\n```\n","`![A](a.png)`\n"]{
        let v=p(raw);
        assert!(v.inline_images.is_empty(),"{raw:?}");
    }
}

#[test]
fn inline_image_deletion_removes_literal_spelling_exactly(){
    use super::StructuralEdit;
    let raw="- item ![A](a.png) tail\n";
    let v=p(raw);
    let i=&v.inline_images[0];
    let ch=v.delete_intent(raw,(i.display.end,i.display.end),i.display.clone(),StructuralEdit::Backspace,false).unwrap().unwrap();
    assert_eq!(ch.candidate,"- item  tail\n");
    assert!(ch.next.inline_images.is_empty());
    assert!(ch.next.raw_blocks.is_empty());
}

#[test]
fn reference_and_mixed_paragraph_images_project_consistently_with_preview() {
    use super::StructuralEdit;
    // Reference-style images (full, collapsed, shortcut, empty-alt, case-insensitive, list, quote)
    for (raw, want_dest, want_alt) in [
        ("Reference ![diagram][logo] after.\n\n[logo]: assets/pic.png\n", "assets/pic.png", "diagram"),
        ("![diagram][logo]\n\n[logo]: assets/pic.png\n", "assets/pic.png", "diagram"),
        ("Collapsed ![logo][] here.\n\n[logo]: assets/pic.png\n", "assets/pic.png", "logo"),
        ("Shortcut ![logo] here.\n\n[logo]: assets/pic.png\n", "assets/pic.png", "logo"),
        ("Empty ![][logo] here.\n\n[logo]: assets/pic.png\n", "assets/pic.png", ""),
        ("Case ![diagram][LOGO] here.\n\n[logo]: assets/pic.png\n", "assets/pic.png", "diagram"),
        ("- list ![diagram][logo] end\n\n[logo]: assets/pic.png\n", "assets/pic.png", "diagram"),
        ("> quote ![diagram][logo] end\n\n[logo]: assets/pic.png\n", "assets/pic.png", "diagram"),
    ] {
        let v = p(raw);
        assert!(v.images.is_empty(), "{raw:?}");
        assert_eq!(v.inline_images.len(), 1, "{raw:?} raw_blocks={:?}", v.raw_blocks);
        let img = &v.inline_images[0];
        assert_eq!(img.destination, want_dest, "{raw:?}");
        assert_eq!(img.alt, want_alt, "{raw:?}");
        assert_eq!(&v.visible[img.display.clone()], &raw[img.source.clone()], "{raw:?}");
    }

    // #160 Comment 2 Case A: two local PNGs with same displayed name & angle-bracket paths
    let case_a = "Before\n![Photo One](<assets/Photo One-3092d624.png>)\n![Photo One](<assets/Photo One-e2aa0688.png>)\nAfter\n";
    let va = p(case_a);
    assert!(va.raw_blocks.is_empty(), "{:?}", va.raw_blocks);
    assert_eq!(va.inline_images.len(), 2);
    assert_eq!(
        va.inline_images.iter().map(|i| i.destination.as_str()).collect::<Vec<_>>(),
        ["assets/Photo One-3092d624.png", "assets/Photo One-e2aa0688.png"]
    );
    assert_eq!(va.inline_images[0].alt, "Photo One");
    assert_eq!(va.inline_images[1].alt, "Photo One");

    // #160 Comment 2 Case B: empty alt text in mixed paragraph
    let case_b = "Before\n![](assets/pasted-3092d624.png)\nAfter\n";
    let vb = p(case_b);
    assert!(vb.raw_blocks.is_empty(), "{:?}", vb.raw_blocks);
    assert_eq!(vb.inline_images.len(), 1);
    assert_eq!(vb.inline_images[0].destination, "assets/pasted-3092d624.png");
    assert_eq!(vb.inline_images[0].alt, "");

    // Atomic deletion of reference-style inline image keeps definition intact
    let ref_raw = "Reference ![diagram][logo] after.\n\n[logo]: assets/pic.png\n";
    let vr = p(ref_raw);
    let img = &vr.inline_images[0];
    let ch = vr.delete_intent(ref_raw, (img.display.end, img.display.end), img.display.clone(), StructuralEdit::Backspace, false).unwrap().unwrap();
    assert_eq!(ch.candidate, "Reference  after.\n\n[logo]: assets/pic.png\n");
    assert!(ch.next.inline_images.is_empty());
}
