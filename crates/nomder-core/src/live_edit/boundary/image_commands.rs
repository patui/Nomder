//! Explicit image object commands; every source change is a single canonical transaction.
use super::{candidate,map_pos,map_span,valid_endpoint,Projection,Refusal,Splice,StructuralChange};
use crate::formatting::insert::Destination;
use std::collections::BTreeSet;

impl Projection{
    /// All unaffected object identities and bytes must be carried through each
    /// source transaction. Active source start authorizes only one image change.
    pub(in crate::live_edit) fn verify_image_regions(
        &self,raw:&str,want:&str,next:&Self,edits:&[Splice],active:Option<usize>,
    )->Result<(),Refusal>{
        self.verify_image_regions_mode(raw,want,next,edits,active,false)
    }
    fn verify_image_regions_mode(
        &self,raw:&str,want:&str,next:&Self,edits:&[Splice],active:Option<usize>,allow_additions:bool,
    )->Result<(),Refusal>{
        let affected=usize::from(active.is_some_and(|a|self.image(a).is_some()));
        if active.is_some()&&affected==0{return Err(Refusal::Stale)}
        let mut untouched=0;
        for a in self.images.iter().filter(|a|active!=Some(a.source.start)){
            let token=map_span(edits,&a.source).ok_or(Refusal::Structural)?;
            let b=next.image(token.start).ok_or(Refusal::Structural)?;
            if token!=b.source
                ||map_span(edits,&a.root).as_ref()!=Some(&b.root)
                ||map_span(edits,&a.hidden).as_ref()!=Some(&b.hidden)
                ||map_span(edits,&a.alt_span).as_ref()!=Some(&b.alt_span)
                ||map_span(edits,&a.dest_span).as_ref()!=Some(&b.dest_span)
                ||a.angled!=b.angled
                ||a.alt!=b.alt||a.destination!=b.destination||a.title!=b.title
                ||raw.get(a.hidden.clone())!=want.get(b.hidden.clone())
                ||raw.get(a.root.clone())!=want.get(b.root.clone())
                ||a.source_snapshot()!=b.source_snapshot(){
                return Err(Refusal::Structural)
            }
            untouched+=1;
        }
        if (active.is_none()&&(!allow_additions&&next.images.len()!=untouched||allow_additions&&next.images.len()<untouched))
            || (active.is_some()&&(next.images.len()!=untouched&&next.images.len()!=untouched+1)){
            return Err(Refusal::Structural)
        }
        Ok(())
    }

    /// Existing toolbar source planners use an exact source patch. Permit an
    /// explicit new image insertion, but do not let surrounding formatting
    /// implicitly consume or alter any already-certified object.
    pub fn preserves_images_for_explicit_patch(&self,raw:&str,range:std::ops::Range<usize>,replacement:&str)->bool{
        if self.images.is_empty(){return true}
        if self.require_current(raw).is_err()||!valid_endpoint(raw,range.start)||!valid_endpoint(raw,range.end)
            ||self.images.iter().any(|i|range.start<i.hidden.end&&i.hidden.start<range.end
                ||range.is_empty()&&i.hidden.start<=range.start&&range.start<i.hidden.end){return false}
        let edits=[Splice{source:range,insert:replacement.to_owned()}];
        let Ok(want)=candidate(raw,&edits)else{return false};
        let Ok(next)=self.reproject(&want)else{return false};
        self.verify_image_regions_mode(raw,&want,&next,&edits,None,true).is_ok()
    }

    pub fn patch_creates_native_image(&self,raw:&str,range:std::ops::Range<usize>,replacement:&str)->bool{
        if self.require_current(raw).is_err(){return false}
        let edits=[Splice{source:range,insert:replacement.to_owned()}];
        let Ok(want)=candidate(raw,&edits)else{return false};
        let Ok(next)=self.reproject(&want)else{return false};
        next.images.len()>self.images.len()
            && self.verify_image_regions_mode(raw,&want,&next,&edits,None,true).is_ok()
    }

    /// Explicit whole-field editing can replace only the proven alt/destination
    /// span. Unchanged fields, title, wrappers/trivia and all other source are
    /// byte-identical. Validate a changed destination using existing policy.
    pub fn plan_image_edit(&self,raw:&str,start:usize,before:(usize,usize),alt:&str,dest:&str)
        ->Result<Option<StructuralChange>,Refusal>{
        self.require_current(raw)?;
        let old=self.image(start).ok_or(Refusal::Stale)?;
        if !valid_endpoint(raw,before.0)||!valid_endpoint(raw,before.1){return Err(Refusal::Boundary)}
        let mut edits=vec![];
        if alt!=old.alt{
            edits.push(Splice{source:old.alt_span.clone(),insert:super::super::image::escape_alt(alt).ok_or(Refusal::Structural)?})
        }
        let desired_dest=if dest==old.destination{old.destination.clone()}else{
            Destination::parse(dest).map_err(|_|Refusal::Structural)?.as_str().to_owned()
        };
        if desired_dest!=old.destination{
            edits.push(Splice{source:old.dest_span.clone(),insert:super::super::image::spell_destination(&desired_dest,old.angled).ok_or(Refusal::Structural)?})
        }
        if edits.is_empty(){return Ok(None)}
        let want=candidate(raw,&edits)?;
        let next=self.reproject(&want)?;
        let new=next.image(start).ok_or(Refusal::Structural)?;
        if next.images.len()!=self.images.len()
            ||new.source.end!=map_pos(&edits,old.source.end,true).ok_or(Refusal::Boundary)?
            ||new.hidden.end!=map_pos(&edits,old.hidden.end,true).ok_or(Refusal::Boundary)?
            ||new.hidden.start!=old.hidden.start||new.alt!=alt||new.destination!=desired_dest||new.title!=old.title
            ||new.anchor!=old.anchor||new.display_row!=old.display_row||next.visible!=self.visible{
            return Err(Refusal::Structural)
        }
        self.image_command_proof(raw,&want,&next,&edits,start,false)?;
        Ok(Some(StructuralChange{expected:raw.to_owned(),source_before:before,candidate:want,source_after:(start,start),next}))
    }

    /// Remove only the exact certified image token, never its asset or surrounding
    /// indentation/trailing spaces/EOL. Fail closed if adjacent parse changes.
    pub fn plan_image_remove(&self,raw:&str,start:usize,before:(usize,usize))
        ->Result<StructuralChange,Refusal>{
        self.require_current(raw)?;
        let old=self.image(start).ok_or(Refusal::Stale)?;
        if !valid_endpoint(raw,before.0)||!valid_endpoint(raw,before.1){return Err(Refusal::Boundary)}
        let edits=[Splice{source:old.source.clone(),insert:String::new()}];
        let want=candidate(raw,&edits)?;let next=self.reproject(&want)?;
        if next.images.len()+1!=self.images.len(){return Err(Refusal::Structural)}
        let mut visible=self.visible.clone();
        let mut trivia=String::new();
        trivia.push_str(raw.get(old.hidden.start..old.source.start).ok_or(Refusal::Stale)?);
        trivia.push_str(raw.get(old.source.end..old.hidden.end).ok_or(Refusal::Stale)?);
        visible.insert_str(old.anchor,&trivia);
        if next.visible!=visible{return Err(Refusal::Structural)}
        self.image_command_proof(raw,&want,&next,&edits,start,true)?;
        let a=next.to_display(start);
        if next.source_selection(a,a).ok()!=Some((start,start)){return Err(Refusal::Structural)}
        Ok(StructuralChange{expected:raw.to_owned(),source_before:before,candidate:want,source_after:(start,start),next})
    }

    fn image_command_proof(&self,raw:&str,want:&str,next:&Self,edits:&[Splice],start:usize,remove:bool)->Result<(),Refusal>{
        let old=self.image(start).ok_or(Refusal::Stale)?;
        let i=self.roots.iter().position(|r|r.source==old.root).ok_or(Refusal::Stale)?;
        self.verify_roots(want,next,edits,i..i+1)?;
        self.verify_items(raw,want,next,edits,&BTreeSet::new(),&[],None)?;
        self.verify_code_regions(raw,want,next,edits,None)?;
        self.verify_table_regions(raw,want,next,edits,None)?;
        self.verify_image_regions(raw,want,next,edits,Some(start))?;
        self.verify_body_regions(raw,want,next,edits)?;
        let mut hidden=next.hidden.iter();
        for a in &self.hidden{
            if a.source==old.hidden{
                if remove{continue}
                let b=hidden.next().ok_or(Refusal::Structural)?;
                let image=next.image(start).ok_or(Refusal::Structural)?;
                if b.source!=image.hidden||b.at!=image.anchor||!b.open{return Err(Refusal::Structural)}
                continue;
            }
            let b=hidden.next().ok_or(Refusal::Structural)?;
            let span=map_span(edits,&a.source).ok_or(Refusal::Structural)?;
            if span!=b.source||a.open!=b.open||raw.get(a.source.clone())!=want.get(span){return Err(Refusal::Structural)}
        }
        if hidden.next().is_some(){return Err(Refusal::Structural)}
        Ok(())
    }
}
