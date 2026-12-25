//! Explicit native prose/list Return. The display remains a disposable lens;
//! every accepted command carries one exact source transaction certificate.
use super::{LineKind, Projection, Refusal, RootKind, Splice, StructuralChange, candidate, map_pos, map_span, valid_endpoint};
use std::{collections::{BTreeMap, BTreeSet}, ops::Range};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineBreakKind { Plain, Shift, ListContinue, ListExit, QuoteContinue, QuoteExit }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineEnding { Lf, CrLf }
impl LineEnding {
    pub fn spelling(self) -> &'static str { match self { Self::Lf => "\n", Self::CrLf => "\r\n" } }
}
#[derive(Debug)]
pub struct LineBreak {
    pub kind: LineBreakKind,
    pub eol: LineEnding,
    pub change: StructuralChange,
}

fn local_eol(raw: &str, at: usize) -> LineEnding {
    let lf = raw[at..].find('\n').map(|i| at+i).or_else(|| raw[..at].rfind('\n'));
    if lf.is_some_and(|i| i>0 && raw.as_bytes()[i-1]==b'\r') { LineEnding::CrLf }
    else { LineEnding::Lf }
}
fn leading_eol(s: &str) -> Option<usize> {
    if s.starts_with("\r\n") { Some(2) } else if s.starts_with('\n') { Some(1) } else { None }
}
fn blank_slot(raw: &str, at: usize) -> bool {
    raw.is_char_boundary(at) && (at==0 || raw.as_bytes()[at-1]==b'\n')
        && (at==raw.len() || leading_eol(&raw[at..]).is_some())
}

impl Projection {
    /// Prefer the structural outer edge of a wholly opening/closing marker.
    /// Ordinary typing still inherits the style via caret; Return must not
    /// insert an EOL inside a concealed closing marker.
    fn break_caret(&self, v:usize)->Result<usize,Refusal>{
        let (lo,hi)=self.edges(v)?;
        if lo==hi{return Ok(lo)}
        let i=self.hidden.partition_point(|h|h.at<v);
        let j=self.hidden.partition_point(|h|h.at<=v);
        if self.hidden[i..j].iter().all(|h|h.open){Ok(lo)}
        else if self.hidden[i..j].iter().all(|h|!h.open){Ok(hi)}
        else{Err(Refusal::Structural)}
    }

    pub fn line_break(&self,raw:&str,selection:(usize,usize),shift:bool)->Result<LineBreak,Refusal>{
        self.require_current(raw)?;
        let (a,b)=(selection.0.min(selection.1),selection.0.max(selection.1));
        if !valid_endpoint(&self.visible,a)||!valid_endpoint(&self.visible,b){return Err(Refusal::Boundary)}
        if self.touches_embedded_object(a,b)||self.code_selection(a,b)?.is_some(){return Err(Refusal::Structural)}
        let mapped=self.source_selection(selection.0,selection.1)?;
        if !valid_endpoint(raw,mapped.0)||!valid_endpoint(raw,mapped.1){return Err(Refusal::Boundary)}
        if a==b&&!shift{
            // Retain the existing list grammar/number/task/indent planner, not
            // an independent implementation based on visible marker strings.
            if let Some(p)=crate::formatting::plan_list_enter(raw,mapped.0){
                let item=self.item_at(a).ok_or(Refusal::Structural)?;
                if p.replacement.is_empty(){
                    return match self.exit_empty_list_item(raw,selection,item,p.range){
                        Err(Refusal::Structural) => self.exit_empty_task_item(raw,selection,item).and_then(|o| o.ok_or(Refusal::Structural)),
                        other => other,
                    }
                }
                return self.continue_list_item(raw,selection,item,p.range,p.replacement,p.selection);
            }
            if self.item_at(a).is_some(){return Err(Refusal::Structural)}
        }
        let touches_list=(0..self.items.len()).any(|i|self.item_body(i).is_some_and(|r|
            if a==b{r.start<=a&&a<=r.end}else{r.start<b&&a<=r.end}));
        if touches_list{
            // W2's original native list proof owns one physical body row.
            // Shift cannot silently create an uneditable lazy continuation.
            // A plain nonempty selection in one row can use a pure deletion
            // proof and the existing collapsed list planner, with no
            // intermediate source write, Undo point or editor model.
            if shift||a==b||self.item_at(a).is_none()||self.item_at(a)!=self.item_at(b){return Err(Refusal::Structural)}
            let mut shown=self.visible.clone();shown.replace_range(a..b,"");
            let erased=self.plan(raw,selection,&shown,a)?;
            if !erased.replacement.is_empty(){return Err(Refusal::Structural)}
            let mut temporary=raw.to_owned();temporary.replace_range(erased.source,"");
            let mut plan=erased.next.line_break(&temporary,(a,a),false)?;
            if !matches!(plan.kind,LineBreakKind::ListContinue|LineBreakKind::ListExit){return Err(Refusal::Structural)}
            plan.change.expected=raw.to_owned();plan.change.source_before=mapped;
            return Ok(plan)
        }
        if let Some(line)=self.lines.iter().find(|l|matches!(l.kind,LineKind::Quote)&&l.body_start<=a&&b<=l.body_end){
            let marker=line.prefix.clone();
            let root=self.roots.iter().position(|r|r.source.contains(&marker.end.saturating_sub(1))).ok_or(Refusal::Structural)?;
            if a==b&&a==line.body_start&&a==line.body_end&&!shift{
                let group=BTreeSet::new();
                return self.exit_empty_line(raw,selection,marker,None,&group,&BTreeSet::from([root]),LineBreakKind::QuoteExit)
            }
            return self.continue_quote_line(raw,selection,mapped,line,root)
        }
        let (sa,sb)=if a==b{let at=self.break_caret(a)?;(at,at)}else{(mapped.0.min(mapped.1),mapped.0.max(mapped.1))};
        if !valid_endpoint(raw,sa)||!valid_endpoint(raw,sb)||self.hidden.iter().any(|h|a<h.at&&h.at<b){return Err(Refusal::Structural)}
        let eol=local_eol(raw,sa);let spelling=eol.spelling();
        // A source with a legacy lone CR may be shown verbatim. Inserting
        // LF immediately after it would silently reclassify that existing
        // byte as half of a CRLF, rather than creating a separate line.
        if eol==LineEnding::Lf&&sa>0&&raw.as_bytes()[sa-1]==b'\r'{return Err(Refusal::Boundary)}
        let mut visible=self.visible.clone(); visible.replace_range(a..b,spelling);
        let c=self.certify_field_splice(raw,sa..sb,spelling,&visible,None)?;
        let edits=[Splice{source:sa..sb,insert:spelling.to_owned()}];
        let want=candidate(raw,&edits)?;
        // A plain line break cannot silently move another list item/parent.
        self.verify_items(raw,&want,&c.next,&edits,&BTreeSet::new(),&[],None)?;
        let after_visible=a+spelling.len();
        let after=c.next.caret(after_visible)?;
        if c.next.to_display(sa+spelling.len())!=after_visible||c.next.to_display(after)!=after_visible{return Err(Refusal::Structural)}
        let change=if want==raw{
            // Replacing an already selected exact physical EOL is only a
            // directed selection collapse, not a write or an Undo point.
            if a==b||raw.get(sa..sb)!=Some(spelling){return Err(Refusal::Structural)}
            StructuralChange{expected:raw.to_owned(),source_before:mapped,candidate:want,source_after:(after,after),next:c.next}
        }else{self.finish(raw,selection,want,c.next,(after,after))?};
        Ok(LineBreak{kind:if shift{LineBreakKind::Shift}else{LineBreakKind::Plain},eol,change})
    }

    // Every old hidden token outside the exact empty-item removal remains at
    // its translated range and spelling. Only an explicit list continuation
    // is allowed to add a marker, entirely within that inserted byte span.
    fn protected_tokens(&self,raw:&str,want:&str,next:&Self,edits:&[Splice],removed:Option<&Range<usize>>,added:Option<&Range<usize>>)->Result<(),Refusal>{
        let mut expected=BTreeMap::new();
        for old in &self.hidden{
            if removed.is_some_and(|r|r.start<=old.source.start&&old.source.end<=r.end){continue}
            let span=map_span(edits,&old.source).ok_or(Refusal::Structural)?;
            if raw.get(old.source.clone())!=want.get(span.clone()){return Err(Refusal::Structural)}
            if expected.insert(span.start,(span.end,old.open)).is_some(){return Err(Refusal::Structural)}
        }
        for token in &next.hidden{
            match expected.remove(&token.source.start) {
                Some(v) if v==(token.source.end,token.open)=>continue,
                Some(_)=>return Err(Refusal::Structural),
                None=>{}
            }
            if !added.is_some_and(|r|r.start<=token.source.start&&token.source.end<=r.end){return Err(Refusal::Structural)}
        }
        if !expected.is_empty(){return Err(Refusal::Structural)}
        Ok(())
    }

    /// Old item markers and parents are identities, not body text or row ids.
    /// For an empty-item exit, only the old sibling group can split/re-root
    /// its group identity (the first item may have been removed). Parent
    /// identity, indentation width and every surviving marker byte stay exact.
    fn list_survivors(&self,raw:&str,want:&str,next:&Self,edits:&[Splice],removed:Option<usize>,added:Option<(Range<usize>,usize)>,group:&BTreeSet<usize>)->Result<(),Refusal>{
        let mut mapped_group=BTreeSet::new();
        for item in &self.items{
            if removed==Some(item.marker.start){continue}
            if group.contains(&item.marker.start){mapped_group.insert(map_span(edits,&item.marker).ok_or(Refusal::Structural)?.start);}
        }
        let mut seen=BTreeSet::new();
        let by_marker:BTreeMap<_,_>=next.items.iter().map(|i|(i.marker.start,i)).collect();
        for old in &self.items{
            if removed==Some(old.marker.start){continue}
            let marker=map_span(edits,&old.marker).ok_or(Refusal::Structural)?;
            let prefix=map_span(edits,&old.prefix).ok_or(Refusal::Structural)?;
            let item=by_marker.get(&marker.start).ok_or(Refusal::Structural)?;
            let parent=old.parent.map(|p|map_pos(edits,p,true).ok_or(Refusal::Structural)).transpose()?;
            if item.marker!=marker||item.prefix!=prefix||raw.get(old.prefix.clone())!=want.get(prefix)
                ||item.content_width!=old.content_width||item.parent!=parent||!seen.insert(marker.start){return Err(Refusal::Structural)}
            let expected_list=map_pos(edits,old.list,true);
            if expected_list!=Some(item.list)&&!(group.contains(&old.marker.start)&&mapped_group.contains(&item.list)){return Err(Refusal::Structural)}
        }
        let mut extra=next.items.iter().filter(|i|!seen.contains(&i.marker.start));
        if let Some((r,old_index))=added{
            let i=extra.next().ok_or(Refusal::Structural)?;let old=self.items.get(old_index).ok_or(Refusal::Stale)?;
            let parent=old.parent.map(|p|map_pos(edits,p,true).ok_or(Refusal::Structural)).transpose()?;
            if i.marker.start<r.start||i.marker.end>r.end||i.prefix.start<r.start||i.prefix.end>r.end
                ||i.parent!=parent||Some(i.list)!=map_pos(edits,old.list,true){return Err(Refusal::Structural)}
        }
        if extra.next().is_some(){return Err(Refusal::Structural)}
        Ok(())
    }

    fn all_other_roots(&self,raw:&str,want:&str,next:&Self,edits:&[Splice],skip:&BTreeSet<usize>)->Result<(),Refusal>{
        // Parser roots can include terminal physical EOLs; compare the exact
        // authored root content span, not placement of trailing blank layout.
        let content=|s:&str,r:&Range<usize>|s.get(r.clone()).map(|t|r.start..r.start+t.trim_end_matches(['\r','\n']).len());
        for (n,old) in self.roots.iter().enumerate(){
            if skip.contains(&n){continue}
            let span=map_span(edits,&content(raw,&old.source).ok_or(Refusal::Stale)?).ok_or(Refusal::Structural)?;
            let found=next.roots.binary_search_by_key(&span.start,|r|r.source.start).ok().and_then(|i|next.roots.get(i));
            if !found.is_some_and(|new|new.kind==old.kind&&new.supported==old.supported&&content(want,&new.source)==Some(span.clone())){return Err(Refusal::Structural)}
        }
        Ok(())
    }
    fn line_objects(&self,raw:&str,want:&str,next:&Self,edits:&[Splice])->Result<(),Refusal>{
        self.verify_table_regions(raw,want,next,edits,None)?;
        self.verify_image_regions(raw,want,next,edits,None)?;
        self.verify_body_regions(raw,want,next,edits)?;
        self.verify_code_regions(raw,want,next,edits,None)?;
        Ok(())
    }
    fn continue_list_item(&self,raw:&str,selection:(usize,usize),item:usize,range:Range<usize>,replacement:String,after:[usize;2])->Result<LineBreak,Refusal>{
        if !range.is_empty()||!valid_endpoint(raw,range.start){return Err(Refusal::Structural)}
        let eol=if replacement.starts_with("\r\n"){LineEnding::CrLf}else if replacement.starts_with('\n'){LineEnding::Lf}else{return Err(Refusal::Structural)};
        // The existing source list planner preserves a suffix beginning with
        // ASCII spaces. CommonMark can classify up to four immediate spaces
        // as part of the newly inserted marker's separator. Certify that
        // exact bounded affinity, never discard or normalize those bytes.
        let insertion_end=range.start+replacement.len();
        let suffix_spaces=raw[range.end..].bytes().take_while(|b|*b==b' ').take(4).count();
        let inserted=range.start..insertion_end+suffix_spaces;
        let allowed_end=inserted.end;
        let edits=[Splice{source:range,insert:replacement}];let want=candidate(raw,&edits)?;let next=self.reproject(&want)?;
        self.protected_tokens(raw,&want,&next,&edits,None,Some(&inserted))?;
        self.list_survivors(raw,&want,&next,&edits,None,Some((inserted,item)),&BTreeSet::new())?;
        self.line_objects(raw,&want,&next,&edits)?;
        self.all_other_roots(raw,&want,&next,&edits,&BTreeSet::from([self.root_of_item(item).ok_or(Refusal::Stale)?]))?;
        if after[0]!=after[1]||after[0]!=insertion_end{return Err(Refusal::Structural)}
        let mapped=next.caret(next.to_display(insertion_end))?;
        if mapped<insertion_end||mapped>allowed_end||!want.get(insertion_end..mapped).is_some_and(|s|s.bytes().all(|b|b==b' ')){return Err(Refusal::Structural)}
        let change=self.finish(raw,selection,want,next,(mapped,mapped))?;
        Ok(LineBreak{kind:LineBreakKind::ListContinue,eol,change})
    }
    fn exit_empty_list_item(&self,raw:&str,selection:(usize,usize),index:usize,range:Range<usize>)->Result<LineBreak,Refusal>{
        let item=self.items.get(index).ok_or(Refusal::Stale)?;
        if range.start!=item.prefix.start||range.end<item.prefix.end
            ||!raw.get(item.prefix.end..range.end).is_some_and(|s|s.trim().is_empty())
            ||self.items.iter().any(|i|i.parent==Some(item.marker.start)) {return Err(Refusal::Structural)}
        let group:BTreeSet<_>=self.items.iter().filter(|i|i.list==item.list&&i.parent==item.parent).map(|i|i.marker.start).collect();
        let skip=BTreeSet::from([self.root_of_item(index).ok_or(Refusal::Stale)?]);
        self.exit_empty_line(raw,selection,range,Some(item.marker.start),&group,&skip,LineBreakKind::ListExit)
    }
    fn continue_quote_line(&self,raw:&str,selection:(usize,usize),mapped:(usize,usize),line:&super::super::StructuralLine,root:usize)->Result<LineBreak,Refusal>{
        let (a,b)=(selection.0.min(selection.1),selection.0.max(selection.1));
        let (sa,sb)=if a==b{let at=self.break_caret(a)?.max(line.prefix.end);(at,at)}
            else{(mapped.0.min(mapped.1),mapped.0.max(mapped.1))};
        if sa<line.prefix.end||!valid_endpoint(raw,sa)||!valid_endpoint(raw,sb)
            ||self.hidden.iter().any(|h|a<h.at&&h.at<b){return Err(Refusal::Structural)}
        let old_prefix=raw.get(line.prefix.clone()).ok_or(Refusal::Stale)?;
        // A certified explicit quote row, never a guessed prefix for a lazy
        // continuation. The lone empty '>' marker's next line gets the
        // conventional one separator space for usable subsequent typing.
        let prefix=if old_prefix.ends_with('>'){format!("{old_prefix} ")}else{old_prefix.to_owned()};
        let eol=local_eol(raw,sa);let lf=eol.spelling();
        let replacement=format!("{lf}{prefix}");let added=sa..sa+replacement.len();
        let edits=[Splice{source:sa..sb,insert:replacement}];let want=candidate(raw,&edits)?;let next=self.reproject(&want)?;
        let mut visible=self.visible.clone();visible.replace_range(a..b,lf);
        if next.visible!=visible{return Err(Refusal::Structural)}
        self.protected_tokens(raw,&want,&next,&edits,None,Some(&added))?;
        self.verify_items(raw,&want,&next,&edits,&BTreeSet::new(),&[],None)?;
        self.line_objects(raw,&want,&next,&edits)?;
        self.all_other_roots(raw,&want,&next,&edits,&BTreeSet::from([root]))?;
        let old_count=self.lines.iter().filter(|l|matches!(l.kind,LineKind::Quote)).count();
        if next.lines.iter().filter(|l|matches!(l.kind,LineKind::Quote)).count()!=old_count+1
            ||!next.lines.iter().any(|l|matches!(l.kind,LineKind::Quote)&&l.prefix==(sa+lf.len()..added.end))
        {return Err(Refusal::Structural)}
        let after_visible=a+lf.len();let after=next.caret(after_visible)?;
        if next.to_display(added.end)!=after_visible||next.to_display(after)!=after_visible{return Err(Refusal::Structural)}
        let change=self.finish(raw,selection,want,next,(after,after))?;
        Ok(LineBreak{kind:LineBreakKind::QuoteContinue,eol,change})
    }

    // Both explicit empty list and quote rows use the identical proof of a
    // usable paragraph insertion target. Caller supplied exact removal and
    // affected structural root identity; no secondary editor/grammar.
    fn exit_empty_line(&self,raw:&str,selection:(usize,usize),range:Range<usize>,removed:Option<usize>,group:&BTreeSet<usize>,skip:&BTreeSet<usize>,kind:LineBreakKind)->Result<LineBreak,Refusal>{
        let eol=local_eol(raw,range.start);let lf=eol.spelling();
        // The old removal is candidate #1. Reuse an already available spare
        // blank row next, before adding a minimal separator (one/two EOLs).
        let mut choices=vec![(String::new(),range.start)];
        if let Some(n)=leading_eol(&raw[range.end..]){choices.push((String::new(),range.start+n));}
        choices.push((lf.to_owned(),range.start+lf.len()));
        choices.push((lf.to_owned(),range.start));
        choices.push((lf.repeat(2),range.start+lf.len()));
        for (replacement,caret) in choices{
            let edits=[Splice{source:range.clone(),insert:replacement}];
            let Ok(want)=candidate(raw,&edits) else{continue};
            if !blank_slot(&want,caret){continue}
            let Ok(next)=self.reproject(&want)else{continue};
            if self.protected_tokens(raw,&want,&next,&edits,Some(&range),None).is_err()
                ||self.list_survivors(raw,&want,&next,&edits,removed,None,group).is_err()
                ||self.line_objects(raw,&want,&next,&edits).is_err()
                ||self.all_other_roots(raw,&want,&next,&edits,skip).is_err(){continue}
            let v=next.to_display(caret);
            if next.caret(v)!=Ok(caret){continue}
            // Prove a *real* independent paragraph target, not merely an empty
            // visible row. A first blank line after a list can become a lazy
            // continuation when typed; that is exactly the reported failure.
            let mut visible=next.visible.clone();visible.insert(v,'x');
            let Ok(proposed)=next.plan(&want,(v,v),&visible,v+1)else{continue};
            if proposed.source!=(caret..caret)||proposed.replacement!="x"{continue}
            let after_probe=[Splice{source:caret..caret,insert:"x".to_owned()}];
            let Ok(probe)=candidate(&want,&after_probe)else{continue};
            if !proposed.next.roots.iter().any(|r|r.kind==RootKind::Paragraph&&r.supported&&r.source.start==caret&&r.source.end>caret){continue}
            let mapped_group:BTreeSet<_>=self.items.iter().filter(|i|Some(i.marker.start)!=removed&&group.contains(&i.marker.start))
                .filter_map(|i|map_span(&edits,&i.marker).map(|m|m.start)).collect();
            let active_roots:BTreeSet<_>=next.roots.iter().enumerate().filter(|(_,r)|mapped_group.range(r.source.start..r.source.end).next().is_some()).map(|(i,_)|i).collect();
            if next.list_survivors(&want,&probe,&proposed.next,&after_probe,None,None,&mapped_group).is_err()
                ||next.all_other_roots(&want,&probe,&proposed.next,&after_probe,&active_roots).is_err(){continue}
            let change=self.finish(raw,selection,want,next,(caret,caret))?;
            return Ok(LineBreak{kind,eol,change});
        }
        Err(Refusal::Structural)
    }
}

impl Projection {
    /// Enter on an empty task item that the ordinary exit proof refuses (for
    /// example a nested empty task followed by siblings): remove exactly that
    /// empty item's physical line, leaving the caret on a usable blank row or
    /// on the following surviving row.
    fn exit_empty_task_item(&self, raw: &str, selection: (usize, usize), index: usize) -> Result<Option<LineBreak>, Refusal> {
        let Some(item) = self.items.get(index) else { return Ok(None) };
        let Some(line) = self.item_line(index) else { return Ok(None) };
        if !matches!(line.kind, super::super::LineKind::Task { .. }) || line.body_start != line.body_end {
            return Ok(None);
        }
        if self.items.iter().any(|i| i.parent == Some(item.marker.start)) {
            return self.lift_children_of_empty_task(raw, selection, index);
        }
        let mut end = item.extent.end.min(raw.len());
        // Include the line's own EOL.
        if end < raw.len() && raw.as_bytes()[end] == b'\n' { end += 1; }
        let range = item.prefix.start..end;
        if raw.get(range.clone()).is_none() || !raw[range.clone()].trim_start_matches(' ').starts_with(['-', '*', '+']) {
            return Ok(None);
        }
        let edits = [Splice { source: range.clone(), insert: String::new() }];
        let want = candidate(raw, &edits)?;
        let next = self.reproject(&want)?;
        if next.roots.iter().any(|r| !r.supported) {
            return Ok(None);
        }
        // Every surviving item keeps its marker spelling and nesting depth.
        let survivors: Vec<_> = self.items.iter().filter(|i| i.marker.start != item.marker.start).collect();
        if survivors.len() != next.items.len() {
            return Ok(None);
        }
        let depth = |p: &Projection, marker: usize| {
            let mut d = 0;
            let mut cur = p.items.iter().find(|i| i.marker.start == marker).and_then(|i| i.parent);
            while let Some(at) = cur {
                d += 1;
                cur = p.items.iter().find(|i| i.marker.start == at).and_then(|i| i.parent);
            }
            d
        };
        for (old, new) in survivors.iter().zip(&next.items) {
            let mapped = map_span(&edits, &old.marker).ok_or(Refusal::Structural)?;
            if new.marker != mapped || raw.get(old.marker.clone()) != want.get(mapped.clone()) {
                return Ok(None);
            }
            if depth(self, old.marker.start) != depth(&next, new.marker.start) {
                return Ok(None);
            }
        }
        self.verify_code_regions(raw, &want, &next, &edits, None)?;
        self.verify_table_regions(raw, &want, &next, &edits, None)?;
        self.verify_image_regions(raw, &want, &next, &edits, None)?;
        self.verify_body_regions(raw, &want, &next, &edits)?;
        // Caret: the start of the following surviving row, else the blank row.
        let v = next.to_display(range.start);
        let caret = next.caret(v).or_else(|_| next.source_selection(v, v).map(|s| s.0))?;
        let change = self.finish(raw, selection, want, next, (caret, caret))?;
        Ok(Some(LineBreak { kind: LineBreakKind::ListExit, eol: local_eol(raw, range.start), change }))
    }

    /// Enter on an empty task item that owns children: remove the empty
    /// parent line and lift its child subtree to the parent's own level.
    fn lift_children_of_empty_task(&self, raw: &str, selection: (usize, usize), index: usize) -> Result<Option<LineBreak>, Refusal> {
        let Some(edits) = self.lift_empty_task_edits(raw, index) else { return Ok(None) };
        let want = candidate(raw, &edits)?;
        let next = self.reproject(&want)?;
        if next.roots.iter().any(|r| !r.supported) || next.items.len() + 1 != self.items.len() {
            return Ok(None);
        }
        self.verify_code_regions(raw, &want, &next, &edits, None)?;
        self.verify_table_regions(raw, &want, &next, &edits, None)?;
        self.verify_image_regions(raw, &want, &next, &edits, None)?;
        self.verify_body_regions(raw, &want, &next, &edits)?;
        let at = edits.first().map(|e| e.source.start).unwrap_or(0);
        let v = next.to_display(at);
        let caret = next.caret(v).or_else(|_| next.source_selection(v, v).map(|s| s.0))?;
        let change = self.finish(raw, selection, want, next, (caret, caret))?;
        Ok(Some(LineBreak { kind: LineBreakKind::ListExit, eol: local_eol(raw, at), change }))
    }

    pub(super) fn lift_empty_task_edits(&self, raw: &str, index: usize) -> Option<Vec<Splice>> {
        let item = self.items.get(index)?;
        let line_end = raw[item.prefix.start..].find('\n').map(|n| item.prefix.start + n + 1)?;
        let parent_indent = item.marker.start - item.prefix.start;
        let first_child = self.items.iter().find(|i| i.parent == Some(item.marker.start))?;
        let child_indent = first_child.marker.start - first_child.prefix.start;
        if child_indent <= parent_indent {
            return None;
        }
        let shift = child_indent - parent_indent;
        let mut edits = vec![Splice { source: item.prefix.start..line_end, insert: String::new() }];
        // Every line of the subtree after the parent line loses `shift` spaces.
        let subtree_end = item.extent.end;
        let mut pos = line_end;
        while pos < subtree_end {
            let line_stop = raw[pos..].find('\n').map(|n| pos + n + 1).unwrap_or(raw.len());
            let text = &raw[pos..line_stop];
            if !text.trim().is_empty() {
                let lead = text.bytes().take_while(|&b| b == b' ').count();
                if lead < shift {
                    return None;
                }
                edits.push(Splice { source: pos..pos + shift, insert: String::new() });
            }
            pos = line_stop;
        }
        Some(edits)
    }
}
