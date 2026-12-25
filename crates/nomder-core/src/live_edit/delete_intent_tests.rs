//! The visible removal range and true pre-event selection are separate
//! certificates. Complete rich syntax is removed only when its entire
//! rendered run was selected by an explicit deletion intent.
use super::{Projection,Refusal,StructuralEdit};
fn selected(raw:&str,needle:&str,want:&str){
    let p=Projection::parse(raw).unwrap();
    let a=p.visible.find(needle).expect("actual native visible needle");
    let b=a+needle.len();
    for original in [(a,b),(b,a)]{
        for command in [StructuralEdit::Delete,StructuralEdit::Backspace,StructuralEdit::Cut]{
            let source_before=p.source_selection(original.0,original.1).unwrap();
            let ch=p.delete_intent(raw,original,a..b,command,false).unwrap_or_else(|e|panic!("{raw:?} {needle:?} {original:?} {command:?} => {e:?}")).unwrap();
            assert_eq!(ch.expected,raw);
            assert_eq!(ch.candidate,want,"{raw:?}");
            assert_eq!(ch.source_before,source_before);
            assert_eq!(ch.source_after.0,ch.source_after.1);
            assert_eq!(ch.next.to_display(ch.source_after.0),a);
            assert_eq!(ch.next.visible,format!("{}{}",&p.visible[..a],&p.visible[b..]));
        }
    }
}
#[test]
fn complete_rich_runs_exact_marker_ownership(){
    for (mark,want) in [
        ("**word**",""),("__word__",""),("*word*",""),("_word_",""),("~~word~~",""),("`word`",""),
        ("[word](./one.md \"title\")",""),("[**word**](./one.md)",""),("**_word_**",""),
    ]{
        let raw=format!("Alpha {mark} tail\r\n\r\n**word** and [word](./two.md)\r\n");
        let expected=format!("Alpha {want} tail\r\n\r\n**word** and [word](./two.md)\r\n");
        selected(&raw,"word",&expected);
    }
    selected("Alpha **word** and *tail* end","word and tail","Alpha  end");
    selected("**pre _word_ tail**","word","**pre  tail**");
    selected("Word ~~中👩‍💻~~ tail","中👩‍💻","Word  tail");
    selected("Alpha **word** tail","or","Alpha **wd** tail");
    selected("Anchor\n~~word~~","word","Anchor\n");
    selected("Anchor\r\n~~word~~","word","Anchor\r\n");
    selected("~~word~~\r\nAfter","word","\r\nAfter");
    selected("# **word** heading","word","#  heading");
}
#[test]
fn original_word_caret_is_undo_owner_not_synthetic_selection(){
    for raw in ["Before\n\n~~word~~","Before\r\n\r\n[word](https://example.invalid)","Before\n\n**_word_**"]{
        let p=Projection::parse(raw).unwrap();let a=p.visible.rfind("word").unwrap();let b=p.visible.len();
        for (orig,cmd) in [((a,a),StructuralEdit::Delete),((b,b),StructuralEdit::Backspace)]{
            let ch=p.delete_intent(raw,orig,a..b,cmd,false).unwrap().unwrap();
            assert!(ch.candidate=="Before\n\n"||ch.candidate=="Before\r\n\r\n");
            assert_eq!(ch.source_before,p.source_selection(orig.0,orig.1).unwrap());
            assert_eq!(ch.next.visible,p.visible[..a]);
        }
    }
    let raw="- [x] ~~word~~\r\n- [ ] next\r\n";
    let p=Projection::parse(raw).unwrap();let a=0;let b="word".len();
    let ch=p.delete_intent(raw,(b,b),a..b,StructuralEdit::Backspace,false).unwrap().unwrap();
    assert_eq!(ch.candidate,"- [x] \r\n- [ ] next\r\n");
    assert_eq!(p.items.len(),ch.next.items.len());
    assert_eq!(p.lines[0].kind,ch.next.lines[0].kind);
}
#[test]
fn inherited_literal_and_structural_commands_remain_certified(){
    selected("Hello planet tail","planet","Hello  tail");
    selected("AlphaBeta\r\n\r\nGammaDelta","Beta\r\n\r\nGamma","AlphaDelta");
    selected("- AlphaBeta\r\n- GammaDelta\r\n- Outside\r\n","Beta\r\nGamma","- AlphaDelta\r\n- Outside\r\n");
    selected("```rust\r\nlet a=10;\r\n```\r\n\r\nTail","10","```rust\r\nlet a=;\r\n```\r\n\r\nTail");
    let raw="Alpha\r\n\r\nBeta";
    let p=Projection::parse(raw).unwrap();
    let at=p.visible.find("Beta").unwrap();
    let ch=p.delete_intent(raw,(at,at),(at-2)..at,StructuralEdit::Backspace,true).unwrap().unwrap();
    assert_eq!(ch.candidate,"AlphaBeta");assert_eq!(ch.source_before,(at,at));
    assert!(p.delete_intent(raw,(0,0),0..0,StructuralEdit::Backspace,false).unwrap().is_none());
}
#[test]
fn refusing_unproved_semantic_deletes_does_not_authorize_source_mutation(){
    // Whole-document mixed selection is certified by #110; partial cross-object
    // ranges below remain hard refusals.
    {
        let raw="# Heading\r\n\r\n**word**";
        let p=Projection::parse(raw).unwrap();
        let end=p.visible.len();
        let ch=p.delete_intent(raw,(0,end),0..end,StructuralEdit::Delete,false).unwrap().unwrap();
        assert_eq!(ch.candidate,"");
    }
    for (raw,needle) in [
        ("- [ ] Alpha\n- [x] Beta","pha\nBe"),
        ("Alpha **word** tail","ha wo"),
        ("[one](./a.md) and [two](./b.md)","ne and tw"),
    ]{
        let p=Projection::parse(raw).unwrap();let a=p.visible.find(needle).unwrap();let b=a+needle.len();
        assert!(p.delete_intent(raw,(a,b),a..b,StructuralEdit::Delete,false).is_err(),"{raw:?}");
    }
    let raw="**中😀**";let p=Projection::parse(raw).unwrap();
    for (prior,span) in [((0,3),0..7),((1,1),0..1),((7,7),0..8),((0,0),1..3)]{
        assert!(p.delete_intent(raw,prior,span,StructuralEdit::Delete,false).is_err());
    }
    let source="[word](./a.md)";let p=Projection::parse(source).unwrap();
    assert_eq!(p.delete_intent("[word](./longer.md)",(0,4),0..4,StructuralEdit::Delete,false).unwrap_err(),Refusal::Stale);
    // Different hidden destinations with equal rendered text and lengths are
    // bound by the caller's canonical revision; core require_current checks
    // geometry and relationships. A value change without differing geometry
    // must not authorize deletion of source not bound to the actual editor.
}

#[test]
fn generated_repeated_rich_labels_delete_only_exact_occurrence_and_mark_pair(){
    let mut tested=0;
    for (open,close) in [
        ("**","**"),("__","__"),("*","*"),("_","_"),("~~","~~"),("`","`"),("[","](./first.md \"T\")"),
    ]{
        for payload in ["Word","中文","👩‍💻","A中😀z"]{
            for eol in ["\n","\r\n"]{
                let first=format!("{open}{payload}{close}");
                let second=if open=="["{format!("[{payload}](./other.md \"U\")")}else{first.clone()};
                let raw=format!("Lead {first} tail{eol}{eol}Lead {second} tail{eol}Tail");
                let p=Projection::parse(&raw).unwrap();
                let targets=[(raw.find(&first).unwrap(),first.len(),p.visible.find(payload).unwrap()),
                             (raw.rfind(&second).unwrap(),second.len(),p.visible.rfind(payload).unwrap())];
                for (start,n,at) in targets{
                    let mut want=raw.clone();want.replace_range(start..start+n,"");
                    let end=at+payload.len();
                    for (original,command) in [
                        ((at,end),StructuralEdit::Delete),((end,at),StructuralEdit::Cut),
                        ((end,end),StructuralEdit::Backspace),((at,at),StructuralEdit::Delete),
                    ]{
                        let ch=p.delete_intent(&raw,original,at..end,command,false).unwrap().unwrap();
                        assert_eq!(ch.candidate,want);assert_eq!(ch.source_before,p.source_selection(original.0,original.1).unwrap());
                        assert_eq!(ch.next.to_display(ch.source_after.0),at);
                        tested+=1;
                    }
                }
            }
        }
    }
    assert_eq!(tested,448);
}
