//! Decode Rune's actual old/new line references into verified UTF-8 byte splices. This module
//! neither writes a document nor touches the editor; H4 must still acquire a durable restore receipt.
use rune_kit::diff::{FileDiff,Hunk,LineKind,LineRef,Side};
use std::ops::Range;

#[derive(Debug,Clone,PartialEq,Eq)]
pub(super) struct Change {
    pub id:u64,
    pub at:LineRef,
    pub current_lines:Range<usize>,
    pub within_limit:bool,
    old:Range<usize>,
    work:Range<usize>,
}

pub(super) struct Plan {
    // Stable allocations held by the same native comparison. Addresses are compared, never dereferenced.
    buffers: [(usize,usize);2],
    pub changes:Vec<Change>,
}
struct Lines<'a>{text:&'a str,start:Vec<usize>}
impl<'a> Lines<'a>{
    fn new(text:&'a str)->Self{
        // One boundary per real source line and an EOF sentinel. Empty source is [0].
        let mut start=vec![0];
        for line in text.split_inclusive('\n'){start.push(start.last().copied().unwrap()+line.len());}
        Self{text,start}
    }
    fn raw(&self,index:usize)->Option<&'a str>{
        self.text.get(*self.start.get(index)?..*self.start.get(index.checked_add(1)?)?)
    }
    fn body(raw:&str)->&str{
        match raw.strip_suffix('\n'){Some(no_lf)=>no_lf.strip_suffix('\r').unwrap_or(no_lf),None=>raw}
    }
    fn span(&self,from:usize,to:usize)->Option<Range<usize>>{
        (from<=to).then_some(())?;
        Some(*self.start.get(from)?..*self.start.get(to)?)
    }
}
fn checked_line<'t>(lines:&Lines<'t>,pos:usize,reference:Option<u32>,expected:&str)->Option<&'t str>{
    if usize::try_from(reference?).ok()?!=pos.checked_add(1)? {return None;}
    let raw=lines.raw(pos)?;
    (Lines::body(raw)==expected).then_some(raw)
}
fn add_group(out:&mut Vec<Change>,start:&mut Option<(usize,usize,LineRef)>,oi:usize,ni:usize,o:&Lines,n:&Lines)->Option<()>{
    if let Some((ob,nb,at))=start.take(){
        let old=o.span(ob,oi)?;let work=n.span(nb,ni)?;
        // A zero-width event on both sides is not a restoration target.
        if old.is_empty() && work.is_empty(){return None;}
        let id=u64::try_from(out.len()).ok()?.checked_add(1)?;
        let within_limit=true;
        out.push(Change{id,at,current_lines:nb..ni,within_limit,old,work});
    }
    Some(())
}

fn map(out:&mut Vec<Change>,h:&Hunk,o:&Lines,n:&Lines)->Option<()>{
    let ob=usize::try_from(h.first_u64(Side::Old).checked_sub(1)?).ok()?;
    let nb=usize::try_from(h.first_u64(Side::New).checked_sub(1)?).ok()?;
    let (mut oi,mut ni)=(ob,nb);let mut group=None;
    for line in &h.lines {
        match line.kind {
            LineKind::Context=>{
                add_group(out,&mut group,oi,ni,o,n)?;
                // Equal editor glyphs with different source terminators do NOT justify a byte-level action.
                if checked_line(o,oi,line.old,&line.text)?!=checked_line(n,ni,line.new,&line.text)? {return None;}
                oi+=1;ni+=1;
            }
            LineKind::Removed=>{
                if line.new.is_some(){return None;}
                checked_line(o,oi,line.old,&line.text)?;
                group.get_or_insert((oi,ni,LineRef::new(Side::Old,line.old?)));oi+=1;
            }
            LineKind::Added=>{
                if line.old.is_some(){return None;}
                checked_line(n,ni,line.new,&line.text)?;
                group.get_or_insert((oi,ni,LineRef::new(Side::New,line.new?)));ni+=1;
            }
        }
    }
    add_group(out,&mut group,oi,ni,o,n)?;
    if oi.checked_sub(ob)?!=usize::try_from(h.old_count).ok()? ||
       ni.checked_sub(nb)?!=usize::try_from(h.new_count).ok()? {return None;}
    Some(())
}

impl Plan {
    /// A mismatch rejects the entire map, not just the ambiguous row. Keep whole-version viewing available.
    pub fn from_native(diff:&FileDiff,output_budget:usize)->Result<Self,&'static str>{
        if diff.binary{return Err("The native diff treats this version as binary.")}
        let old=diff.text(Side::Old).ok_or("Complete snapshot source is unavailable.")?;
        let work=diff.text(Side::New).ok_or("Complete working source is unavailable.")?;
        if old.len().max(work.len())>1024*1024||old.lines().count().max(work.lines().count())>20_000{
            return Err("This version exceeds the interactive restore limit.");
        }
        let (o,n)=(Lines::new(old),Lines::new(work));let mut changes=Vec::new();
        for h in &diff.hunks {map(&mut changes,h,&o,&n).ok_or("Source ranges or line endings disagree with the displayed diff.")?;}
        // Prove complete, non-overlapping source coverage, including unchanged context gaps that
        // the native renderer collapses. If native diff hides an EOL-only difference, no hunk
        // operation is offered, not even one that happens to look unambiguous in this viewport.
        let (mut oi,mut ni)=(0,0);
        for c in &mut changes {
            c.within_limit=work.len()-c.work.len()+c.old.len()<=output_budget;
            let clean_old=old.get(oi..c.old.start).ok_or("Invalid or overlapping snapshot ranges.")?;
            let clean_cur=work.get(ni..c.work.start).ok_or("Invalid or overlapping working ranges.")?;
            if clean_old!=clean_cur{return Err("Unmapped changes to line endings or context.");}
            if old.get(c.old.clone())==work.get(c.work.clone()){return Err("The displayed change is not a source edit.");}
            oi=c.old.end;ni=c.work.end;
        }
        if old.get(oi..)!=work.get(ni..){return Err("Unmapped changes to line endings or context.");}
        Ok(Self{changes,buffers:[(old.as_ptr() as usize,old.len()),(work.as_ptr() as usize,work.len())]})
    }
    /// Actual old/current bytes are reverified against the immutable buffers retained by Rune's
    /// native DiffState. Store only ranges, never another pair of whole documents. This function
    /// cannot be used with another job or a different selected revision.
    pub fn replacement(&self,id:u64,diff:&FileDiff,current:&str,old:&str)->Result<String,&'static str>{
        let supplied=[Side::Old,Side::New].map(|side|diff.text(side).map(|s|(s.as_ptr() as usize,s.len())));
        if supplied!=self.buffers.map(Some)||diff.text(Side::Old)!=Some(old)||diff.text(Side::New)!=Some(current){return Err("Comparison inputs changed.");}
        let ch=self.changes.get(id.checked_sub(1).and_then(|i|usize::try_from(i).ok()).ok_or("Unknown change.")?)
            .filter(|c|c.id==id).ok_or("Unknown change.")?;
        if !ch.within_limit{return Err("The restored document would exceed the interactive size limit.");}
        let component=old.get(ch.old.clone()).ok_or("Invalid snapshot range.")?;
        current.get(ch.work.clone()).ok_or("Invalid working range.")?;
        let mut next=String::with_capacity(current.len()-ch.work.len()+component.len());
        next.push_str(&current[..ch.work.start]); next.push_str(component);next.push_str(&current[ch.work.end..]); Ok(next)
    }
}

#[cfg(test)]mod tests{
    use super::*;
    fn plan(a:&str,b:&str)->(FileDiff,Plan){
        let d=FileDiff::from_texts_with_context("A.md",a,b,3);let p=Plan::from_native(&d,1<<20).unwrap();(d,p)
    }
    #[test]fn actual_rune_changes_only_the_selected_span(){
        let old="α\r\n旧中文\r\nrepeat\r\nuntouched\r\nrepeat\r\nold tail";
        let current="α\r\n新中文\r\nrepeat\r\nuntouched\r\nrepeat\r\nnew tail";
        let (d,p)=plan(old,current);assert_eq!(d.hunks.len(),1);assert_eq!(p.changes.len(),2);
        assert_eq!(p.replacement(1,&d,current,old).unwrap(),"α\r\n旧中文\r\nrepeat\r\nuntouched\r\nrepeat\r\nnew tail");
        assert_eq!(p.replacement(2,&d,current,old).unwrap(),"α\r\n新中文\r\nrepeat\r\nuntouched\r\nrepeat\r\nold tail");
        assert!(p.replacement(1,&d,"different",old).is_err());assert!(p.replacement(1,&d,current,"different").is_err());
        assert!(p.replacement(u64::MAX,&d,current,old).is_err());assert!(p.replacement(0,&d,current,old).is_err());
    }
    #[test]fn empty_one_sided_eof_and_native_no_newline_cases(){
        for (a,b) in [("","x\n"),("x\n",""),("left\nright\n","left\ninsert\nright\n"),("left\ndelete\nright\n","left\nright\n"),("x","y"),("🌙","🌕"),("a","a\n"),("a\n","a")]{
            let (d,p)=plan(a,b);assert_eq!(p.changes.len(),1,"{a:?} -> {b:?}");assert_eq!(p.replacement(1,&d,b,a).unwrap(),a);
        }
    }
    #[test]fn all_verified_spans_reconstruct_the_source_and_leave_unselected_bytes_untouched(){
        let fragments=["","repeat\n","中😀\n","no final LF","left\r\n","α\nα\n"];
        for a in fragments{for b in fragments{for x in fragments{for y in fragments{
            let old=format!("heading\n{a}anchor\n{x}tail");let work=format!("heading\n{b}anchor\n{y}tail");
            let (d,p)=plan(&old,&work);let mut all=work.clone();
            for c in p.changes.iter().rev(){
                let partial=p.replacement(c.id,&d,&work,&old).unwrap();
                assert_eq!(&partial[..c.work.start],&work[..c.work.start]);
                assert_eq!(&partial[c.work.start+c.old.len()..],&work[c.work.end..]);
                all.replace_range(c.work.clone(),&old[c.old.clone()]);
            }
            assert_eq!(all,old);
        }}}}
    }
    #[test]fn display_mismatch_hidden_eol_and_binary_disable_all_partial_actions(){
        let d=FileDiff::from_texts("A","abc\nold\nxyz\n","abc\r\nnew\nxyz\n");assert!(Plan::from_native(&d,1<<20).is_err());
        let d=FileDiff::from_texts("A","a\nb\nc\nd\ne\nf\nx","a\r\nb\nc\nd\ne\nf\ny");assert!(Plan::from_native(&d,1<<20).is_err());
        let d=FileDiff::from_texts("A","\0x","\0y");assert!(Plan::from_native(&d,1<<20).is_err());
        let mut d=FileDiff::from_texts("A","abc\nold","abc\nnew");d.hunks[0].lines[1].old=Some(9);assert!(Plan::from_native(&d,1<<20).is_err());
    }
    #[test]fn budget_and_another_comparison_fail_closed(){
        let d=FileDiff::from_texts("A","long old line\n","x\n");
        let old=d.text(Side::Old).unwrap();let current=d.text(Side::New).unwrap();
        let p=Plan::from_native(&d,old.len()-1).unwrap();
        assert!(!p.changes[0].within_limit);assert!(p.replacement(1,&d,current,old).is_err());
        let p=Plan::from_native(&d,old.len()).unwrap();assert_eq!(p.replacement(1,&d,current,old).unwrap(),old);
        let other=FileDiff::from_texts("A",old,current);
        assert!(p.replacement(1,&other,current,old).is_err());
    }
}
