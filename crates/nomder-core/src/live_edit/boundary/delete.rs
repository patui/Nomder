//! Explicit deletion intent. All source bytes outside the authorized visible
//! range and proven complete paired inline markers are preserved.
use super::{candidate, intersects, map_pos, map_span, valid_endpoint, Projection, Refusal, Splice, StructuralChange, StructuralEdit};
use crate::live_edit::{InlineMark, LineKind, Run};
use std::{collections::BTreeSet, ops::Range};

impl Projection {
    /// A real original selection is distinct from the actual native deletion
    /// range (e.g. a collapsed caret with a Ctrl+Backspace word command). Never
    /// expand the original selection stored by canonical Undo.
    pub fn delete_intent(
        &self, raw: &str, original: (usize, usize), range: Range<usize>,
        command: StructuralEdit, caret_join: bool,
    ) -> Result<Option<StructuralChange>, Refusal> {
        if !matches!(command, StructuralEdit::Backspace | StructuralEdit::Delete | StructuralEdit::Cut) {
            return Err(Refusal::Structural);
        }
        let (lo,hi)=(original.0.min(original.1),original.0.max(original.1));
        if range.start>range.end
            || ![lo,hi,range.start,range.end].into_iter().all(|at|valid_endpoint(&self.visible,at))
            || (lo!=hi && range!=(lo..hi))
            || (lo==hi && match command {
                StructuralEdit::Backspace => range.end!=lo,
                StructuralEdit::Delete => range.start!=lo,
                StructuralEdit::Cut => !range.is_empty() || range.start!=lo,
                _=>true,
            }){return Err(Refusal::Boundary)}
        self.require_current(raw)?;
        // #148: a selection over (or a caret on) an anchored widget has no
        // plain source mapping; the unified object planner owns it.
        let source_before=match self.source_selection(original.0,original.1){
            Ok(s)=>s,
            Err(e)=>{
                if !self.touches_embedded_object(lo,hi){return Err(e)}
                let s=self.object_selection(original.0,original.1)?;
                if !valid_endpoint(raw,s.0)||!valid_endpoint(raw,s.1){return Err(Refusal::Boundary)}
                return if lo==hi{
                    self.delete_adjacent_object(raw,original,s,range,command)?.map(Some).ok_or(Refusal::Structural)
                }else{
                    match self.delete_covered_objects(raw,original,s,range.clone(),false)?{
                        Some(ch)=>Ok(Some(ch)),
                        None=>self.delete_covered_objects(raw,original,s,range,true)?.map(Some).ok_or(Refusal::Structural),
                    }
                }
            }
        };
        if !valid_endpoint(raw,source_before.0)||!valid_endpoint(raw,source_before.1){return Err(Refusal::Boundary)}
        // #145: a collapsed Backspace/Delete inside an empty fenced code block
        // removes that empty fence.
        if lo == hi
            && let Some(mut ch) = self.delete_empty_code_block(raw, original, range.clone(), command)?
        {
            ch.source_before = source_before;
            return Ok(Some(ch));
        }
        // #148: Backspace right after / Delete right before an anchored
        // widget (table, image, math, diagram, thematic break) deletes it.
        if lo == hi
            && let Some(ch) = self.delete_adjacent_object(raw, original, source_before, range.clone(), command)?
        {
            return Ok(Some(ch));
        }
        // #148: Backspace/Delete across the row break between two rows of
        // one blockquote paragraph joins them (drops the next row's `>`).
        if lo == hi
            && let Some(ch) = self.delete_quote_join(raw, original, source_before, range.clone(), command)?
        {
            return Ok(Some(ch));
        }
        // #148: a selection fully covering any block object (code, table,
        // image, math, diagram, HTML, indented code, thematic break), alone or
        // with blank rows and adjacent prose, deletes it in one transaction.
        // A refusal here only means "no covered object"; prose planners follow.
        if lo != hi
            && let Ok(Some(ch)) = self.delete_covered_objects(raw, original, source_before, range.clone(), false)
        {
            return Ok(Some(ch));
        }
        // The existing plain collapsed gesture (Backspace at a paragraph/list
        // boundary) already owns an explicitly certified join. A word deletion
        // is not that gesture: its exact expanded range gets inspected below.
        if caret_join || lo!=hi {
            match self.structural_edit(raw, original, command) {
                Ok(Some(mut ch)) => {
                    ch.source_before = source_before;
                    return Ok(Some(ch));
                }
                Ok(None) => {}
                // A non-empty selection may still be a certified complete-roots
                // or rich-run delete below; only collapsed structural refusals
                // stay hard errors here.
                Err(e) if lo == hi => {
                    return match self.delete_emptied_construct(raw, original, range, command)? {
                        Some(mut ch) => {
                            ch.source_before = source_before;
                            Ok(Some(ch))
                        }
                        None => Err(e),
                    };
                }
                Err(_) => {}
            }
        }
        if range.is_empty(){return Ok(None)}
        let directed=if command==StructuralEdit::Backspace && lo==hi {(range.end,range.start)}
            else if lo!=hi{original}else{(range.start,range.end)};
        if lo==hi && !caret_join && self.visible[range.clone()].contains(['\r','\n']) {
            if let Some(mut ch)=self.structural_edit(raw,directed,command)? {
                ch.source_before=source_before;
                return Ok(Some(ch));
            }
        }
        let mut proposed=self.visible.clone();
        proposed.replace_range(range.clone(),"");
        // First preserve all previously certified literal, plain and partial
        // rich edits. The input plan is independent of how range was selected.
        if let Ok(change)=self.plan(raw,directed,&proposed,range.start) {
            let mut want=raw.to_owned();
            want.replace_range(change.source,&change.replacement);
            // #110: a caret between a closing and an opening delimiter has no
            // certified style affinity; the canonical planner below owns it.
            if let Ok(at)=change.next.caret(range.start)
                && change.next.source_selection(range.start,range.start).ok()==Some((at,at))
                && change.next.to_display(at)==range.start{
                return Ok(Some(StructuralChange {
                    expected:raw.to_owned(),source_before,candidate:want,
                    source_after:(at,at),next:change.next,
                }))
            }
        }
        // #110 / #148: the remaining planners; if every one refuses, blank
        // separator rows selected up to a widget row (e.g. a thematic break)
        // select that widget rather than merging two blocks.
        let rest = || -> Result<Option<StructuralChange>, Refusal> {
            // A shape planner's refusal is not final: #110 (2026-12-30) every
            // prose selection still gets the canonical planner below.
            let mut refused: Option<Refusal> = None;
            // #110: whole-document or complete multi-root selection of supported
            // Live Edit structure deletes through one certified source transaction.
            match self.delete_complete_roots(raw, original, range.clone(), &proposed) {
                Ok(Some(mut ch)) => {
                    ch.source_before = source_before;
                    return Ok(Some(ch));
                }
                Ok(None) => {}
                Err(e) => refused = Some(e),
            }
            // #110 (2026-12-30): the shape-independent canonical planner; it keeps
            // every unselected marker, so it is preferred over shape planners.
            if let Ok(Some(mut ch)) = self.delete_canonical_span(raw, original, range.clone(), &proposed) {
                ch.source_before = source_before;
                return Ok(Some(ch));
            }
            // Contiguous cross-block selections (complete or partial outer blocks)
            // delete their exact visible range through one certified splice.
            match self.delete_cross_block(raw, original, range.clone(), &proposed) {
                Ok(Some(mut ch)) => {
                    ch.source_before = source_before;
                    return Ok(Some(ch));
                }
                Ok(None) => {}
                Err(e) => refused = refused.or(Some(e)),
            }
            // Rich removal is not a permissive fallback on arbitrary syntax:
            // single physical row, no raw/code/object crossing, and at least one
            // fully contained previously parser-certified paired inline mark.
            let e = match self.delete_complete_inline(raw, original, range.clone(), &proposed) {
                Ok(ch) => return Ok(Some(ch)),
                Err(e) => refused.unwrap_or(e),
            };
            Err(e)
        };
        match rest() {
            Ok(ch) => Ok(ch),
            Err(e) if lo != hi => match self.delete_covered_objects(raw, original, source_before, range.clone(), true) {
                Ok(Some(ch)) => Ok(Some(ch)),
                // A selection inside a raw-source fallback block deletes literally.
                _ => match self.delete_emptied_construct(raw, original, range, command)? {
                    Some(mut ch) => {
                        ch.source_before = source_before;
                        Ok(Some(ch))
                    }
                    None => Err(e),
                },
            },
            Err(e) => match self.delete_emptied_construct(raw, original, range, command)? {
                Some(mut ch) => {
                    ch.source_before = source_before;
                    Ok(Some(ch))
                }
                None => Err(e),
            },
        }
    }

    /// Select-all, or a selection that fully covers two or more adjacent
    /// supported roots, deletes those roots in one source transaction.
    fn delete_complete_roots(
        &self,
        raw: &str,
        original: (usize, usize),
        range: Range<usize>,
        proposed: &str,
    ) -> Result<Option<StructuralChange>, Refusal> {
        let (a, b) = (range.start, range.end);
        if a >= b {
            return Ok(None);
        }
        let mut expected = self.visible.clone();
        expected.replace_range(a..b, "");
        if expected != proposed {
            return Ok(None);
        }
        // Entire visible selection → empty the authoritative source.
        if a == 0 && b == self.visible.len() {
            let want = String::new();
            let next = self.reproject(&want)?;
            if !next.visible.is_empty() {
                return Err(Refusal::Structural);
            }
            let after = next.caret(0).unwrap_or(0);
            return Ok(Some(self.finish(raw, original, want, next, (after, after))?));
        }
        let touched: Vec<usize> = self
            .roots
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                r.supported
                    && self
                        .body(raw, r)
                        .is_some_and(|v| v.start < b && a < v.end.max(v.start.saturating_add(1)).max(v.start))
            })
            .map(|(i, _)| i)
            .collect();
        if touched.len() < 2 || touched.windows(2).any(|w| w[1] != w[0] + 1) {
            return Ok(None);
        }
        use crate::live_edit::RawKind;
        use super::RootKind;
        for &i in &touched {
            let r = &self.roots[i];
            if matches!(
                r.kind,
                RootKind::Other(
                    RawKind::Code
                        | RawKind::Table
                        | RawKind::Image
                        | RawKind::Math
                        | RawKind::Mermaid
                        | RawKind::Html
                )
            ) {
                return Ok(None);
            }
        }
        let first = touched[0];
        let last = *touched.last().unwrap();
        let first_body = self.body(raw, &self.roots[first]).ok_or(Refusal::Stale)?;
        let last_body = self.body(raw, &self.roots[last]).ok_or(Refusal::Stale)?;
        if a > first_body.start || b < last_body.end {
            return Ok(None);
        }
        let src_lo = if a == 0 {
            0
        } else {
            self.roots[first].source.start
        };
        let src_hi = if b == self.visible.len() {
            raw.len()
        } else {
            self.roots[last].source.end
        };
        if src_lo >= src_hi {
            return Ok(None);
        }
        let edits = [Splice {
            source: src_lo..src_hi,
            insert: String::new(),
        }];
        let want = candidate(raw, &edits)?;
        let next = self.reproject(&want)?;
        if next.visible != *proposed {
            return Ok(None);
        }
        let skip: BTreeSet<_> = touched.iter().copied().collect();
        for (i, old) in self.roots.iter().enumerate() {
            if skip.contains(&i) {
                continue;
            }
            let mapped = map_span(&edits, &old.source).ok_or(Refusal::Structural)?;
            if !next
                .roots
                .iter()
                .any(|n| n.source == mapped && n.kind == old.kind && n.supported == old.supported)
            {
                return Err(Refusal::Structural);
            }
        }
        self.verify_code_regions(raw, &want, &next, &edits, None)?;
        self.verify_table_regions(raw, &want, &next, &edits, None)?;
        self.verify_image_regions(raw, &want, &next, &edits, None)?;
        self.verify_body_regions(raw, &want, &next, &edits)?;
        let after = next.caret(a.min(next.visible.len()))?;
        Ok(Some(self.finish(raw, original, want, next, (after, after))?))
    }

    fn delete_complete_inline(
        &self, raw:&str, original:(usize,usize), range:Range<usize>, proposed:&str,
    )->Result<StructuralChange,Refusal>{
        let (a,b)=(range.start,range.end);
        if a==b||self.visible[range.clone()].contains(['\r','\n'])
            ||self.touches_embedded_object(a,b)||self.code_selection(a,b)?.is_some()
            ||self.raw_blocks.iter().any(|r|intersects(&r.range,&range)){
            return Err(Refusal::Structural)
        }
        let mut complete=BTreeSet::new();
        let mut marker_ranges=Vec::new();
        for (i,m) in self.inline_marks.iter().enumerate(){
            let l=self.to_display(m.source.start);
            let r=self.to_display(m.source.end);
            if l>=r{return Err(Refusal::Structural)}
            if a<=l&&r<=b{
                complete.insert(i);
                marker_ranges.extend([m.open.clone(),m.close.clone()]);
            }
        }
        if complete.is_empty(){return Err(Refusal::Structural)}
        let mut slices=Vec::new();
        let (mut src,mut vis,mut total)=(0usize,0usize,0usize);
        let mut direct=|s:Range<usize>,v:Range<usize>|->Result<(),Refusal>{
            if s.len()!=v.len()||raw.get(s.clone())!=self.visible.get(v.clone()){
                return Err(Refusal::Structural)
            }
            let l=range.start.max(v.start);let r=range.end.min(v.end);
            if l<r{
                let begin=s.start+l-v.start;let end=s.start+r-v.start;
                slices.push(begin..end);total+=r-l;
            }
            Ok(())
        };
        for h in &self.hidden{
            if h.source.start<src||h.at<vis{return Err(Refusal::Structural)}
            direct(src..h.source.start,vis..h.at)?;
            src=h.source.end;vis=h.at;
        }
        direct(src..raw.len(),vis..self.visible.len())?;
        if total!=range.len(){return Err(Refusal::Structural)}
        slices.extend(marker_ranges.iter().cloned());
        slices.sort_unstable_by_key(|r|(r.start,r.end));
        let mut merged:Vec<Range<usize>>=Vec::new();
        for r in slices{
            let text=raw.get(r.clone()).ok_or(Refusal::Boundary)?;
            if r.is_empty()||text.contains(['\r','\n']){return Err(Refusal::Structural)}
            if let Some(last)=merged.last_mut(){
                if r.start<last.end{return Err(Refusal::Structural)}
                if last.end==r.start{last.end=r.end;continue}
            }
            merged.push(r);
        }
        let edits:Vec<_>=merged.into_iter().map(|source|Splice{source,insert:String::new()}).collect();
        let first=edits.first().ok_or(Refusal::Structural)?.source.start;
        let last=edits.last().ok_or(Refusal::Structural)?.source.end;
        let root=self.roots.iter().position(|r|r.supported&&r.source.start<=first&&last<=r.source.end)
            .ok_or(Refusal::Structural)?;
        let want=candidate(raw,&edits)?;
        let next=self.reproject(&want)?;
        if next.visible!=proposed{return Err(Refusal::Structural)}
        let display=|p:usize|if p<=a{p}else if p>=b{p-(b-a)}else{a};
        // Concealed delimiters of every other feature retain byte spelling and
        // order, with exact translated source and display coordinates.
        let mut expected_hidden=Vec::new();
        for h in &self.hidden{
            if marker_ranges.contains(&h.source){continue}
            let s=map_span(&edits,&h.source).ok_or(Refusal::Structural)?;
            if raw.get(h.source.clone())!=want.get(s.clone()){return Err(Refusal::Structural)}
            expected_hidden.push(crate::live_edit::Hidden{source:s,at:display(h.at),open:h.open});
        }
        if expected_hidden!=next.hidden{return Err(Refusal::Structural)}
        let mut expected_marks=Vec::new();
        for (i,m) in self.inline_marks.iter().enumerate(){
            if complete.contains(&i){continue}
            let open=map_span(&edits,&m.open).ok_or(Refusal::Structural)?;
            let close=map_span(&edits,&m.close).ok_or(Refusal::Structural)?;
            expected_marks.push(InlineMark{source:open.start..close.end,open,close,style:m.style});
        }
        if expected_marks!=next.inline_marks{return Err(Refusal::Structural)}
        let expected_runs:Vec<_>=self.runs.iter().filter_map(|r|{
            let start=display(r.range.start);let end=display(r.range.end);
            (start<end).then_some(Run{range:start..end,style:r.style})
        }).collect();
        if expected_runs!=next.runs{return Err(Refusal::Structural)}
        let expected_raw:Vec<_>=self.raw_blocks.iter().map(|r|{
            let mut n=r.clone();n.range=display(r.range.start)..display(r.range.end);n
        }).collect();
        if expected_raw!=next.raw_blocks||self.lines.len()!=next.lines.len(){return Err(Refusal::Structural)}
        for (old,actual) in self.lines.iter().zip(&next.lines){
            let mut expected=old.clone();
            expected.prefix=map_span(&edits,&old.prefix).ok_or(Refusal::Structural)?;
            expected.body_start=display(old.body_start);expected.body_end=display(old.body_end);
            if let LineKind::Task{state,..}=&mut expected.kind{
                *state=map_pos(&edits,*state,true).ok_or(Refusal::Structural)?;
            }
            if &expected!=actual{return Err(Refusal::Structural)}
        }
        self.verify_rich_delete_root(&want,&next,&edits,root)?;
        self.verify_items(raw,&want,&next,&edits,&BTreeSet::new(),&[],None)?;
        self.verify_table_regions(raw,&want,&next,&edits,None)?;
        self.verify_image_regions(raw,&want,&next,&edits,None)?;
        self.verify_body_regions(raw,&want,&next,&edits)?;
        self.verify_code_regions(raw,&want,&next,&edits,None)?;
        let caret=next.caret(a)?;
        if next.to_display(caret)!=a||next.source_selection(a,a)?!=(caret,caret){
            return Err(Refusal::Structural)
        }
        self.finish(raw,original,want,next,(caret,caret))
    }

    /// Deleting the complete first/last inline run of a soft multiline
    /// paragraph can leave its original EOL as an unassigned blank line.
    /// Preserve those bytes, and permit only whitespace-edge changes in this
    /// affected paragraph's parser range; all other roots remain exact.
    fn verify_rich_delete_root(&self,want:&str,next:&Projection,edits:&[Splice],index:usize)->Result<(),Refusal>{
        if self.verify_roots(want,next,edits,index..index+1).is_ok(){return Ok(())}
        let old=self.roots.get(index).ok_or(Refusal::Stale)?;
        if old.kind!=super::RootKind::Paragraph||!old.supported||self.roots.len()!=next.roots.len(){
            return Err(Refusal::Structural)
        }
        let mapped=map_pos(edits,old.source.start,false).ok_or(Refusal::Structural)?
            ..map_pos(edits,old.source.end,true).ok_or(Refusal::Structural)?;
        for (i,(r,n)) in self.roots.iter().zip(&next.roots).enumerate(){
            if r.kind!=n.kind||r.supported!=n.supported{return Err(Refusal::Structural)}
            if i!=index{
                if map_span(edits,&r.source).as_ref()!=Some(&n.source){return Err(Refusal::Structural)}
                continue
            }
            if n.source.start<mapped.start||n.source.end>mapped.end||n.source.start>n.source.end{
                return Err(Refusal::Structural)
            }
            let left=want.get(mapped.start..n.source.start).ok_or(Refusal::Boundary)?;
            let right=want.get(n.source.end..mapped.end).ok_or(Refusal::Boundary)?;
            // These are already-existing bytes; no newline/indent insertion
            // or unselected trimming is authorized by this proof.
            if !left.bytes().chain(right.bytes()).all(|b|matches!(b,b' '|b'\t'|b'\r'|b'\n'))
                || (!left.is_empty()&&!left.contains('\n')&&!left.bytes().all(|b|matches!(b,b' '|b'\t')))
                || (!right.is_empty()&&!right.contains('\n')&&!right.bytes().all(|b|matches!(b,b' '|b'\t'))){
                return Err(Refusal::Structural)
            }
        }
        Ok(())
    }
}
