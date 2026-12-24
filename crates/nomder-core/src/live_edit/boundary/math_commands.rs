//! Every display-formula command uses the existing canonical transaction and
//! proves other exact parser objects and hidden spans independently.
use super::{BlockRoot, Projection, Refusal, Splice, StructuralChange, candidate, map_pos, map_span, valid_endpoint};
use std::collections::BTreeSet;

impl Projection {
    /// Generic source writers have no capability to mutate/introduce an object.
    pub(in crate::live_edit) fn verify_math_regions(&self,raw:&str,want:&str,next:&Self,edits:&[Splice])->Result<(),Refusal>{
        self.verify_other_math(raw,want,next,edits,None,None)
    }
    fn verify_other_math(&self,raw:&str,want:&str,next:&Self,edits:&[Splice],old_active:Option<usize>,new_active:Option<usize>)->Result<(),Refusal>{
        if old_active.is_some_and(|x|self.math(x).is_none())||new_active.is_some_and(|x|next.math(x).is_none()){return Err(Refusal::Stale)}
        let old=self.math_objects.iter().filter(|m|Some(m.source.start)!=old_active);
        let mut new=next.math_objects.iter().filter(|m|Some(m.source.start)!=new_active);
        for a in old{
            let b=new.next().ok_or(Refusal::Structural)?;
            if map_span(edits,&a.source).as_ref()!=Some(&b.source)
                ||map_span(edits,&a.root).as_ref()!=Some(&b.root)
                ||map_span(edits,&a.hidden).as_ref()!=Some(&b.hidden)
                ||map_span(edits,&a.body).as_ref()!=Some(&b.body)
                ||a.kind!=b.kind||a.source_snapshot()!=b.source_snapshot()
                ||raw.get(a.hidden.clone())!=want.get(b.hidden.clone()){
                return Err(Refusal::Structural)
            }
        }
        if new.next().is_some(){return Err(Refusal::Structural)}
        Ok(())
    }
    /// Shared toolbar/source format patch guard. No ordinary formatting command
    /// may introduce a hidden formula or change/reclassify an existing object.
    pub fn preserves_math_for_explicit_patch(&self,raw:&str,range:std::ops::Range<usize>,replacement:&str)->bool{
        if self.require_current(raw).is_err()||!valid_endpoint(raw,range.start)||!valid_endpoint(raw,range.end)
            ||self.math_objects.iter().any(|m|range.start<m.hidden.end&&m.hidden.start<range.end
                ||range.is_empty()&&m.hidden.start<=range.start&&range.start<m.hidden.end){return false}
        let edits=[Splice{source:range,insert:replacement.to_owned()}];
        let Ok(want)=candidate(raw,&edits)else{return false};let Ok(next)=self.reproject(&want)else{return false};
        self.verify_math_regions(raw,&want,&next,&edits).is_ok()
    }
    fn verify_formula_others(&self,raw:&str,want:&str,next:&Self,edits:&[Splice],old_active:Option<usize>,new_active:Option<usize>)->Result<(),Refusal>{
        self.verify_items(raw,want,next,edits,&BTreeSet::new(),&[],None)?;
        self.verify_code_regions(raw,want,next,edits,None)?;
        self.verify_table_regions(raw,want,next,edits,None)?;
        self.verify_image_regions(raw,want,next,edits,None)?;
        self.verify_other_math(raw,want,next,edits,old_active,new_active)?;
        let old_formula=old_active.and_then(|x|self.math(x));
        let new_formula=new_active.and_then(|x|next.math(x));
        // Only the explicitly addressed root may be inserted/removed/replaced.
        let mut former=self.roots.iter().filter(|r|old_formula.is_none_or(|m|m.root!=r.source));
        let mut later=next.roots.iter().filter(|r|new_formula.is_none_or(|m|m.root!=r.source));
        for a in &mut former{
            let b=later.next().ok_or(Refusal::Structural)?;
            let expected=BlockRoot{source:map_span(edits,&a.source).ok_or(Refusal::Structural)?,kind:a.kind,supported:a.supported};
            if expected!=*b||raw.get(a.source.clone())!=want.get(b.source.clone()){return Err(Refusal::Structural)}
        }
        if later.next().is_some(){return Err(Refusal::Structural)}
        let mut old_hidden=self.hidden.iter().filter(|h|old_formula.is_none_or(|m|m.hidden!=h.source));
        let mut new_hidden=next.hidden.iter().filter(|h|new_formula.is_none_or(|m|m.hidden!=h.source));
        for a in &mut old_hidden{
            let b=new_hidden.next().ok_or(Refusal::Structural)?;
            if map_span(edits,&a.source).as_ref()!=Some(&b.source)||a.open!=b.open
                ||raw.get(a.source.clone())!=want.get(b.source.clone()){return Err(Refusal::Structural)}
        }
        if new_hidden.next().is_some(){return Err(Refusal::Structural)}
        Ok(())
    }
    pub fn plan_math_edit(&self,raw:&str,start:usize,before:(usize,usize),draft:&str)->Result<Option<StructuralChange>,Refusal>{
        self.require_current(raw)?;
        let old=self.math(start).ok_or(Refusal::Stale)?;
        if !valid_endpoint(raw,before.0)||!valid_endpoint(raw,before.1){return Err(Refusal::Boundary)}
        let body=old.draft_text(draft)?;
        if body==old.body_text(){return Ok(None)}
        let edits=[Splice{source:old.body.clone(),insert:body.clone()}];
        let want=candidate(raw,&edits)?;let next=self.reproject(&want)?;
        let new=next.math(start).ok_or(Refusal::Structural)?;
        if new.kind!=old.kind||new.body_text()!=body||new.opener()!=old.opener()||new.closer()!=old.closer()
            ||new.source.end!=map_pos(&edits,old.source.end,true).ok_or(Refusal::Boundary)?
            ||new.root.end!=map_pos(&edits,old.root.end,true).ok_or(Refusal::Boundary)?
            ||new.hidden.end!=map_pos(&edits,old.hidden.end,true).ok_or(Refusal::Boundary)?
            ||new.root.start!=old.root.start||new.hidden.start!=old.hidden.start
            ||new.anchor!=old.anchor||new.display_row!=old.display_row||next.visible!=self.visible
            ||next.runs!=self.runs||next.raw_blocks!=self.raw_blocks{
            return Err(Refusal::Structural)
        }
        let i=self.roots.iter().position(|r|r.source==old.root).ok_or(Refusal::Stale)?;
        self.verify_roots(&want,&next,&edits,i..i+1)?;
        self.verify_formula_others(raw,&want,&next,&edits,Some(start),Some(start))?;
        Ok(Some(StructuralChange{expected:raw.to_owned(),source_before:before,candidate:want,source_after:(start,start),next}))
    }
    /// Remove only an explicitly certified formula token, preserving surrounding
    /// indentation/trivia and final outer separator where they lie outside it.
    pub fn plan_math_remove(&self,raw:&str,start:usize,before:(usize,usize))->Result<StructuralChange,Refusal>{
        self.require_current(raw)?;
        let old=self.math(start).ok_or(Refusal::Stale)?;
        if !valid_endpoint(raw,before.0)||!valid_endpoint(raw,before.1){return Err(Refusal::Boundary)}
        let edits=[Splice{source:old.source.clone(),insert:String::new()}];
        let want=candidate(raw,&edits)?;let next=self.reproject(&want)?;
        self.verify_formula_others(raw,&want,&next,&edits,Some(start),None)?;
        let mut visible=self.visible.clone();let mut trivia=String::new();
        trivia.push_str(raw.get(old.hidden.start..old.source.start).ok_or(Refusal::Stale)?);
        trivia.push_str(raw.get(old.source.end..old.hidden.end).ok_or(Refusal::Stale)?);
        visible.insert_str(old.anchor,&trivia);
        if next.visible!=visible{return Err(Refusal::Structural)}
        let a=next.to_display(start);
        if next.source_selection(a,a).ok()!=Some((start,start)){return Err(Refusal::Structural)}
        Ok(StructuralChange{expected:raw.to_owned(),source_before:before,candidate:want,source_after:(start,start),next})
    }
    /// Existing blank-line template slot policy with a private user-entered
    /// formula. Prove exact insertion in the actual full projection/resolver.
    pub fn plan_math_insert(&self,raw:&str,before:(usize,usize),draft:&str)->Result<StructuralChange,Refusal>{
        self.require_current(raw)?;
        if before.0!=before.1||!valid_endpoint(raw,before.0){return Err(Refusal::Boundary)}
        let caret=self.to_display(before.0);
        if self.source_selection(caret,caret).ok()!=Some(before){return Err(Refusal::Boundary)}
        let patch=crate::formatting::insert::live_math_formula(raw,[before.0,before.1],draft)
            .map_err(|e|if e==crate::formatting::insert::Error::TooLarge{Refusal::Limit}else{Refusal::Structural})?;
        let start=patch.selection[0];
        let edits=[Splice{source:patch.range.clone(),insert:patch.replacement.clone()}];
        let want=candidate(raw,&edits)?;let next=self.reproject(&want)?;
        let new=next.math(start).ok_or(Refusal::Structural)?;
        let inserted=patch.range.start..patch.range.start+patch.replacement.len();
        if new.hidden.start<inserted.start||new.hidden.end>inserted.end{return Err(Refusal::Structural)}
        self.verify_formula_others(raw,&want,&next,&edits,None,Some(start))?;
        let a=self.to_display(patch.range.start);let b=self.to_display(patch.range.end);
        if self.touches_embedded_object(a,b){return Err(Refusal::Structural)}
        let mut visible=self.visible.clone();let mut insertion=String::new();
        insertion.push_str(want.get(inserted.start..new.hidden.start).ok_or(Refusal::Boundary)?);
        insertion.push_str(want.get(new.hidden.end..inserted.end).ok_or(Refusal::Boundary)?);
        visible.replace_range(a..b,&insertion);
        if next.visible!=visible||!next.math_anchor_selection((start,start)){return Err(Refusal::Structural)}
        Ok(StructuralChange{expected:raw.to_owned(),source_before:before,candidate:want,source_after:(start,start),next})
    }
}
