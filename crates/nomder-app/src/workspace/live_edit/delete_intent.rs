//! Native deletion intents use the exact canonical source planner. The
//! disposable TextEdit computes only Rune's platform-native removal span.
use super::{Document, InputTarget, State, Surface, newline_diag::{self, Outcome, Snapshot}};
use nomder_core::live_edit::{DeleteBlocker, Refusal, StructuralChange, StructuralEdit};
use rune::{Key, KeyEvent, KeyPlatform, TextEdit, Tx};
use std::{ops::Range, time::Instant};

pub(super) struct DeleteRequest {
    pub(super) range: Range<usize>,
    pub(super) command: StructuralEdit,
    pub(super) caret_join: bool,
    pub(super) gesture: &'static str,
}
/// Determine an exact removal, never use longest-common-prefix (ambiguous
/// repeated text), and never treat replacement/IME payload as deletion.
pub(super) fn exact_removed(
    old:&str, prior:(usize,usize), next:&str, after:(usize,usize),
)->Option<Range<usize>>{
    if after.0!=after.1 || next.len()>old.len(){return None}
    let start=after.0;
    let end=start.checked_add(old.len()-next.len())?;
    let lo=prior.0.min(prior.1);let hi=prior.0.max(prior.1);
    if (lo!=hi&&(start!=lo||end!=hi)) || (lo==hi&&lo!=start&&lo!=end){return None}
    for at in [start,end,lo,hi]{
        if !old.is_char_boundary(at)
            || (at>0&&old.as_bytes().get(at-1)==Some(&b'\r')&&old.as_bytes().get(at)==Some(&b'\n')){
            return None
        }
    }
    if old.get(..start)!=next.get(..start)||old.get(end..)!=next.get(start..){return None}
    Some(start..end)
}

/// Only these key gestures use layout-independent removal in pinned Rune.
/// macOS Ctrl-K uses actual visual line layout; its native Delete callback
/// is certified by exact_removed instead. No user clipboard is simulated.
pub(super) fn key_command(ev:&KeyEvent,platform:KeyPlatform)->Option<StructuralEdit>{
    match ev.control_binding_on(platform){
        Some('h')=>return Some(StructuralEdit::Backspace),
        Some('d')=>return Some(StructuralEdit::Delete),
        Some(_)=>return None,
        None=>{}
    }
    match ev.key{Key::Backspace=>Some(StructuralEdit::Backspace),Key::Delete=>Some(StructuralEdit::Delete),_=>None}
}
pub(super) fn native_request(field:&TextEdit,ev:&KeyEvent,platform:KeyPlatform)->Result<DeleteRequest,Refusal>{
    let command=key_command(ev,platform).ok_or(Refusal::Structural)?;
    // Inline-image pills are presentation marks owned by Live Edit; they do not
    // make the field rich. Any other mark keeps the existing refusal.
    let pills_only=field.marks().iter().all(|m|matches!(&m.mark,rune::Mark::Pill(id) if id.starts_with("live-inline-image-")));
    if (!field.is_plain()&&!pills_only)||field.is_secure()||field.is_rich()||field.has_display_transforms()
        ||field.has_extra_carets()||field.is_composing(){return Err(Refusal::Structural)}
    let prior=(field.anchor,field.focus);
    let mut probe=TextEdit::new(&field.text);
    probe.set_selection(prior.0,prior.1);
    if (probe.anchor,probe.focus)!=prior{return Err(Refusal::Boundary)}
    probe.key_in_on(ev,None,platform);
    let mut range=exact_removed(&field.text,prior,&probe.text,(probe.anchor,probe.focus)).ok_or(Refusal::Structural)?;
    // An inline image is atomic: a deletion that touches its spelling removes
    // the whole `![alt](destination)` token, like the pill the user sees.
    for m in field.marks(){
        if matches!(&m.mark,rune::Mark::Pill(id) if id.starts_with("live-inline-image-"))
            && m.start<range.end.max(range.start+1) && range.start<m.end {
            range.start=range.start.min(m.start);
            range.end=range.end.max(m.end);
        }
    }
    let plain=!ev.mods.ctrl&&!ev.mods.cmd&&!ev.mods.alt&&!ev.mods.logo&&!ev.mods.shift;
    let gesture=match (command,plain){
        (StructuralEdit::Backspace,true)=>"backspace",
        (StructuralEdit::Delete,true)=>"delete",
        (StructuralEdit::Backspace,false)=>"modified_backspace",
        _=>"modified_delete",
    };
    Ok(DeleteRequest{range,command,caret_join:plain,gesture})
}
impl Surface {
    pub(super) fn delete_plan(&self,d:&Document,request:&DeleteRequest)->Result<Option<StructuralChange>,Refusal>{
        self.structural_preflight(d)?;
        let source=d.editor();let original=(self.field.anchor,self.field.focus);
        let mut plan=self.view.delete_intent(&source.text,original,request.range.clone(),request.command,request.caret_join)?;
        if let Some(ch)=plan.as_mut(){
            let actual=(source.anchor,source.focus);
            if ch.source_before!=actual {
                // Same initial-caret affinity certificate as line break. It
                // cannot authorize a different directed/native selection.
                if original.0!=original.1||actual.0!=actual.1||self.canonical_selection!=actual
                    ||!source.text.is_char_boundary(actual.0)
                    ||(actual.0>0&&source.text.as_bytes().get(actual.0-1)==Some(&b'\r')
                        &&source.text.as_bytes().get(actual.0)==Some(&b'\n'))
                    ||self.view.to_display(actual.0)!=original.0{return Err(Refusal::Stale)}
                ch.source_before=actual;
            }
        }
        Ok(plan)
    }
    /// Restore accepted display after a native-only pure deletion. It carries
    /// no newly typed data; refusing it must not manufacture a pending draft.
    pub(super) fn restore_delete_field(&mut self){
        let selection=self.before;
        self.field.replace_text(&self.view.visible);
        self.field.set_selection(selection.0,selection.1);
        self.input_epoch=self.input_epoch.wrapping_add(1);
        self.finish_field();
    }
}
/// Every refusal names its reason (#110): no deletion refusal falls back to a
/// generic "cannot delete" message.
fn notice(outcome:Outcome,blocker:Option<DeleteBlocker>)->&'static str{
    match (outcome,blocker){
        (Outcome::Pending,_)=>"Review the unapplied edit before deleting. Your Markdown is unchanged.",
        (Outcome::ImeGuard|Outcome::ImeDeferred|Outcome::ImeCancelled,_)=>"Finish or cancel the current input composition first. Your Markdown is unchanged.",
        (Outcome::Conflict,_)=>"Resolve the external file change before deleting. Your Markdown is unchanged.",
        (Outcome::Modal,_)=>"Close the active dialog or menu before deleting. Your Markdown is unchanged.",
        (Outcome::Stale|Outcome::CommitRefused,_)=>"The document or selection changed. Try again; your Markdown is unchanged.",
        (Outcome::Limit,_)=>"This deletion exceeds the Live Edit size limit. Use Source; your Markdown is unchanged.",
        (_,Some(DeleteBlocker::PartialObject))=>"This selection cuts into a table, image, math or diagram. Select the whole block to delete it; your Markdown is unchanged.",
        (_,Some(DeleteBlocker::PartialCode))=>"This selection cuts across a code block fence. Select inside the code or the whole block; your Markdown is unchanged.",
        (_,Some(DeleteBlocker::PartialRaw))=>"This selection cuts into a block shown as Markdown source. Select within it or the whole block; your Markdown is unchanged.",
        (_,Some(DeleteBlocker::Formatting))=>"Deleting exactly this range would change the formatting of the remaining text. Adjust the selection or use Source; your Markdown is unchanged.",
        (_,Some(DeleteBlocker::Structure))=>"Deleting exactly this range would change list, quote or heading structure you did not select. Adjust the selection or use Source; your Markdown is unchanged.",
        (Outcome::Boundary,None)=>"The caret or selection edge is not at an editable Markdown position. Move it and try again; your Markdown is unchanged.",
        (_,None)=>"This key would delete hidden Markdown structure next to the caret. Select the text to delete or use Source; your Markdown is unchanged.",
    }
}
impl State{
    pub(super) fn live_delete_key(&mut self,target:InputTarget,ev:&KeyEvent,tx:&mut Tx)->Option<bool>{
        let platform=tx.key_platform();
        key_command(ev,platform)?;
        let started=Instant::now();
        let Some(d)=self.active_doc().filter(|d|target.matches(d))else{return Some(true)};
        let before=Snapshot::read(d);
        let l=d.live.as_ref().expect("bound live input");
        let guard=if l.field.is_composing(){Some(Outcome::ImeGuard)}
            else if l.pending.is_some()||l.pending_cell.is_some(){Some(Outcome::Pending)}
            else if d.disk_changed{Some(Outcome::Conflict)}else{None};
        let (gesture,range,plan)=if let Some(o)=guard{("delete_guard",None,Err(o))}
            else{match native_request(&l.field,ev,platform){
                Ok(request)=>(request.gesture,Some((request.range.start,request.range.end)),l.delete_plan(d,&request).map_err(Outcome::from)),
                Err(reason)=>("native_boundary",None,Err(reason.into())),
            }};
        self.commit_live_delete(target,gesture,range,before,plan,started,tx);
        Some(true)
    }

    pub(super) fn commit_live_delete(
        &mut self,target:InputTarget,gesture:&'static str,range:Option<(usize,usize)>,before:Snapshot,
        plan:Result<Option<StructuralChange>,Outcome>,started:Instant,tx:&mut Tx,
    ){
        let outcome=match plan{
            Ok(None)=>Outcome::Noop,
            Err(reason)=>reason,
            Ok(Some(change))=>{
                let Some(d)=self.active_doc_mut().filter(|d|target.matches(d))else{return};
                let Some(mut l)=d.live.take()else{return};
                let ok=l.apply_structural_source(d.editor_mut(),change);
                d.live=Some(l);
                if ok{Outcome::Accepted}else{Outcome::CommitRefused}
            }
        };
        let Some(d)=self.active_doc().filter(|d|d.id==target.doc)else{return};
        let after=Snapshot::read(d);
        newline_diag::deletion(before,after,gesture,range,outcome,started,tx.key_repeat());
        match outcome{
            Outcome::Accepted=>{
                self.status.clear();tx.instant();self.note_source_change(target.doc,tx);tx.focus("input",false);
            }
            Outcome::Noop=>{self.status.clear();},
            failure=>{
                // A refused non-empty range is explained by its specific blocker.
                let blocker=range.filter(|(s,e)|s<e).and_then(|(s,e)|{
                    let d=self.active_doc().filter(|d|d.id==target.doc)?;
                    Some(d.live.as_ref()?.view.delete_blocker(&d.editor().text,s,e))
                });
                self.status=notice(failure,blocker).into();
            }
        }
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn platform_native_delete_span_uses_actual_rune_key_semantics_without_mutation(){
        use rune::Mods;
        let value="Alpha word 中文👩‍💻";
        let (lo,hi)=(6,10);
        for platform in [KeyPlatform::Linux,KeyPlatform::Windows,KeyPlatform::Mac]{
            let mods=if platform==KeyPlatform::Mac{Mods::ALT}else{Mods{ctrl:true,cmd:true,..Mods::NONE}};
            let mut field=TextEdit::new(value);
            for (at,key,range) in [
                (hi,Key::Backspace,rune::edit::prev_word_in(value,hi,&[])..hi),
                (lo,Key::Delete,lo..rune::edit::next_word_in_on(value,lo,&[],platform)),
            ]{
                field.set_selection(at,at);
                let model=field.model_id();let rev=field.content_revision();
                let req=native_request(&field,&KeyEvent{key,mods},platform).unwrap();
                assert_eq!(req.range,range);
                assert!(!req.caret_join);
                assert_eq!(field.text,value);assert_eq!((field.anchor,field.focus),(at,at));
                assert_eq!((field.model_id(),field.content_revision()),(model,rev));
            }
            let end=value.len();
            field.set_selection(end,end);
            let req=native_request(&field,&KeyEvent::from(Key::Backspace),platform).unwrap();
            assert_eq!(&value[req.range],"👩‍💻");
            field.set_selection(hi,lo);
            let req=native_request(&field,&KeyEvent::from(Key::Delete),platform).unwrap();
            assert_eq!(req.range,lo..hi);assert_eq!((field.anchor,field.focus),(hi,lo));
        }
        let raw="First\r\nAlpha word";
        let mut field=TextEdit::new(raw);field.set_selection(raw.len(),raw.len());
        let req=native_request(&field,&KeyEvent{key:Key::Backspace,mods:Mods::CMD},KeyPlatform::Mac).unwrap();
        assert_eq!(req.range,7..raw.len());
        let req=native_request(&field,&KeyEvent{key:Key::Text("h".into()),mods:Mods::CTRL},KeyPlatform::Mac).unwrap();
        assert_eq!(&raw[req.range],"d");
        assert!(key_command(&KeyEvent{key:Key::Text("k".into()),mods:Mods::CTRL},KeyPlatform::Mac).is_none());
    }
    #[test]
    fn deletion_proof_is_anchored_to_real_selection_and_caret_not_a_repeated_label(){
        assert_eq!(exact_removed("aaaa",(2,2),"aaa",(1,1)),Some(1..2));
        assert_eq!(exact_removed("aaaa",(2,2),"aaa",(0,0)),None);
        assert_eq!(exact_removed("字🙂aa",(7,3),"字aa",(3,3)),Some(3..7));
        assert_eq!(exact_removed("x\r\ny",(2,2),"x\ry",(2,2)),None);
        assert_eq!(exact_removed("abc",(1,1),"xbc",(1,1)),None);
        assert_eq!(exact_removed("abc",(2,1),"ac",(1,1)),Some(1..2));
    }
}
