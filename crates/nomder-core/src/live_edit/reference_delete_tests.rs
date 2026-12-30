use super::{Projection, Style, StructuralEdit};

fn deletion(raw: &str, sel: &str, kind: StructuralEdit) -> String {
    let p=Projection::parse(raw).unwrap();
    let i=p.visible.find(sel).unwrap(); let j=i+sel.len();
    let ch=p.delete_intent(raw,(j,i),i..j,kind,false).expect("ordinary rich-text edit").unwrap();
    let result=ch.candidate;
    assert_eq!(Projection::parse(&result).unwrap().visible, format!("{}{}",&p.visible[..i],&p.visible[j..]));
    result
}

#[test]
fn references_are_atomic_native_edit_targets() {
    let raw="**&#x20;测试&#x1F680;**&#x4E2D;。\n"; let p=Projection::parse(raw).unwrap();
    assert_eq!(p.visible," 测试🚀中。\n"); assert!(p.raw_blocks.is_empty());
    for (spelling,glyph) in [("&#x20;", " "),("&#x1F680;", "🚀"),("&#x4E2D;", "中")] {
        let start=raw.find(spelling).unwrap();let end=start+spelling.len();
        let vis=p.visible.find(glyph).unwrap();
        for i in start..end {assert_eq!(p.to_display(i),vis);}
        assert_eq!(p.to_display(end),vis+glyph.len());
        assert_eq!(p.source_selection(vis,vis+glyph.len()).unwrap(),(start,end));
        assert_eq!(deletion(raw,glyph,StructuralEdit::Cut),raw.replacen(spelling,"",1));
    }
    for raw in ["a &amp; b","a &#13; b","a &#x00; b","a &#xD800; b","a \\* &#x20; b"] {
        assert_eq!(Projection::parse(raw).unwrap().visible,raw);
    }
}

#[test]
fn repaired_seams_keep_spaces_punctuation_style_and_list_structure() {
    for kind in [StructuralEdit::Delete,StructuralEdit::Backspace,StructuralEdit::Cut] {
        for (raw,sel,style,expected_run) in [
            ("**这是 测试** *内容* 中文。\n","这是",Style::Strong," 测试"),
            ("**这是 测试** *内容* 中文。\r\n","测试",Style::Strong,"这是 "),
            ("**这是 测试** *内容* 中文。\n","这是 测试 内",Style::Emphasis,"容"),
            ("**这是，** *内容* 中文。\n"," 内容 ",Style::Strong,"这是，"),
            ("**这是 *数字*** 中文。\n","这是",Style::Strong," 数字"),
            ("- **这是** *内容* 中文。\n","这是",Style::Emphasis,"内容"),
        ] {
            let out=deletion(raw,sel,kind);
            let p=Projection::parse(&out).unwrap();
            assert!(p.runs.iter().any(|r|r.style==style && &p.visible[r.range.clone()]==expected_run),"{raw:?} {sel:?} {out:?}");
            if raw.starts_with("- "){assert_eq!(p.lines.len(),1);assert_eq!(p.lines[0].prefix,0..2);}
        }
    }
}

#[test]
fn reopened_single_row_examples_accept_every_ordinary_scalar_selection() {
    // Don't count a classified refusal as a pass. The rows in the reopen
    // evidence are unambiguous prose. Ensure every cut accepts exactly the
    // requested span and retains styles on *every* remaining Unicode scalar.
    let cases=[
        "**我说的是什么** *还不错吧* 天气的真的；",
        "**我说的 是什么** *还不错吧* 天气的真的；",
        "**我说的是什么** *还不 错吧* 天气的真的；",
        "**预警指标枚举 （module）**",
        "**我说的是什么，** *还不错吧* 天气的真的；",
        "**我说的是什么** *还不错吧；* 天气的真的；",
        "**我说的是什么 *还不错吧*** 天气的真的；",
        "- **我说的是什么** *还不错吧* 天气的真的；",
    ];
    let mut failed=vec![];let mut total=0;
    for row in cases {
        for nl in ["\n","\r\n"] {
            let raw=format!("{row}{nl}");let p=Projection::parse(&raw).unwrap();
            let v=p.visible.trim_end_matches(['\r','\n']);
            let mut points:Vec<_>=v.char_indices().map(|(i,_)|i).collect();points.push(v.len());
            for (n,&a) in points.iter().enumerate() { for &b in &points[n+1..] {
                for (orig,cmd) in [((a,b),StructuralEdit::Delete),((b,a),StructuralEdit::Backspace),((a,b),StructuralEdit::Cut)] {
                    total+=1;
                    let Some(ch)=p.delete_intent(&raw,orig,a..b,cmd,false).ok().flatten() else {
                        if failed.len()<18 { failed.push(format!("refusal row={row:?}, selected={:?}, action={cmd:?}",&v[a..b])); }
                        continue;
                    };
                    assert_eq!(ch.next.visible,format!("{}{}",&p.visible[..a],&p.visible[b..]));
                    for (old_pos,glyph) in v.char_indices().filter(|(i,_)|*i<a||*i>=b) {
                        let new_pos=if old_pos<a{old_pos}else{old_pos-(b-a)};
                        for style in [Style::Strong,Style::Emphasis] {
                            let before=p.runs.iter().any(|r|r.style==style&&r.range.contains(&old_pos));
                            let after=ch.next.runs.iter().any(|r|r.style==style&&r.range.contains(&new_pos));
                            assert_eq!(before,after,"row={row:?}, range={a}..{b}, glyph={glyph}, candidate={:?}",ch.candidate);
                        }
                    }
                }
            }}
        }
    }
    assert!(failed.is_empty(),"{total} cases; first failures: {failed:#?}");
    println!("{total} postcondition-verified selections");
}

#[test]
fn typing_and_replacing_at_repaired_character_boundaries_are_atomic() {
    let raw="**&#x20;乙**尾";
    let p=Projection::parse(raw).unwrap();
    for (selected, next, caret, expected) in [
        ((0,0), "甲 乙尾", 3, "**甲&#x20;乙**尾"),
        ((1,1), " 甲乙尾", 4, "**&#x20;甲乙**尾"),
        ((0,1), "甲乙尾", 3, "**甲乙**尾"),
        ((1,0), "甲乙尾", 3, "**甲乙**尾"),
        ((0,4), "甲尾", 3, "**甲**尾"),
    ] {
        let change=p.plan(raw,selected,next,caret).unwrap();
        let mut actual=raw.to_owned();actual.replace_range(change.source,&change.replacement);
        assert_eq!(actual,expected);
    }
    // An ordinary scalar, not a valid native UTF-8 stop, cannot address its
    // numeric spelling from inside the emoji.
    let emoji=Projection::parse("ab&#x1F680;cd").unwrap();
    assert!(emoji.source_selection(3,4).is_err());
}
