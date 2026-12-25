//! Cell and outside-object source permission. No UI mutation or normalized
//! table serialization is performed here.
use super::{Projection, Refusal, Splice, candidate, map_pos, map_span};
use crate::live_edit::{CellAddress, CellLens, TableObject, Style};
use crate::formatting::Action;
use crate::table_edit::{RawCell, RawRow, Row};
use std::{collections::BTreeSet, ops::Range};

#[derive(Debug)]
pub struct CellChange {
    pub expected: String,
    pub candidate: String,
    pub source_before: (usize, usize),
    pub source_after: (usize, usize),
    pub next: Projection,
    pub lens: CellLens,
    pub local_after: (usize, usize),
}

fn rows(t: &TableObject) -> impl Iterator<Item = (Option<Row>, &RawRow)> {
    t.rows()
        .map(|(r, x)| (Some(r), x))
        .chain(std::iter::once((None, &t.raw.delimiter)))
}
fn span(edits: &[Splice], r: &Range<usize>, active: bool) -> Option<Range<usize>> {
    if active {
        Some(map_pos(edits, r.start, false)?..map_pos(edits, r.end, true)?)
    } else {
        map_span(edits, r)
    }
}
fn pipe(edits: &[Splice], p: Option<usize>) -> Option<Option<usize>> {
    match p {
        None => Some(None),
        Some(p) => Some(Some(map_pos(edits, p, true)?)),
    }
}
fn unchanged_cell(raw: &str, want: &str, edits: &[Splice], a: &RawCell, b: &RawCell) -> Option<()> {
    (map_span(edits, &a.raw)? == b.raw
        && map_span(edits, &a.trimmed)? == b.trimmed
        && raw.get(a.raw.clone())? == want.get(b.raw.clone())?
        && raw.get(a.trimmed.clone())? == want.get(b.trimmed.clone())?)
    .then_some(())
}
pub(super) fn same_rows(
    raw: &str,
    want: &str,
    edits: &[Splice],
    a: &TableObject,
    b: &TableObject,
    active: Option<CellAddress>,
) -> Option<()> {
    if raw.get(a.source.clone())? != a.expected
        || want.get(b.source.clone())? != b.expected
        || a.raw.alignment != b.raw.alignment
        || a.raw.rows.len() != b.raw.rows.len()
        || span(edits, &a.source, active.is_some())? != b.source
        || span(edits, &a.hidden, active.is_some())? != b.hidden
    {
        return None;
    }
    for ((ra, old), (rb, new)) in rows(a).zip(rows(b)) {
        if ra != rb || old.cells.len() != new.cells.len() {
            return None;
        }
        let touched = active.is_some_and(|x| Some(x.row) == ra);
        if span(edits, &old.line, touched)? != new.line
            || span(edits, &old.content, touched)? != new.content
            || pipe(edits, old.leading_pipe)? != new.leading_pipe
            || pipe(edits, old.trailing_pipe)? != new.trailing_pipe
        {
            return None;
        }
        if !touched && raw.get(old.line.clone())? != want.get(new.line.clone())? {
            return None;
        }
        for (col, (oc, nc)) in old.cells.iter().zip(&new.cells).enumerate() {
            if active.is_some_and(|x| Some(x.row) == ra && x.column == col) {
                if span(edits, &oc.raw, true)? != nc.raw {
                    return None;
                }
            } else {
                unchanged_cell(raw, want, edits, oc, nc)?;
                // The physical raw bytes are necessary, but the actual
                // parsed relative inline proof is independently required.
                if let Some(row) = ra {
                    if a.inline_map(row, col)? != b.inline_map(row, col)? {
                        return None;
                    }
                }
            }
        }
    }
    Some(())
}
impl Projection {
    pub(in crate::live_edit) fn verify_table_regions(
        &self,
        raw: &str,
        want: &str,
        next: &Self,
        edits: &[Splice],
        active: Option<CellAddress>,
    ) -> Result<(), Refusal> {
        if self.tables.len() != next.tables.len() {
            return Err(Refusal::Structural);
        }
        for (a, b) in self.tables.iter().zip(&next.tables) {
            let cell = active.filter(|x| x.table_start == a.source.start);
            if cell.is_none()
                && (raw.get(a.source.clone()) != want.get(b.source.clone())
                    || edits.iter().any(|e| {
                        e.source.start < a.source.end && a.source.start < e.source.end
                            || (e.source.is_empty()
                                && a.source.start <= e.source.start
                                && e.source.start < a.source.end)
                    }))
            {
                return Err(Refusal::Structural);
            }
            same_rows(raw, want, edits, a, b, cell).ok_or(Refusal::Structural)?;
        }
        Ok(())
    }
    // Final whole-document proof shared by ordinary inline edits and explicit
    // style commands. A target address does not authorize any other cell.
    pub(super) fn cell_candidate(&self,raw:&str,lens:&CellLens,edits:&[Splice])->Result<(String,Projection,CellLens),Refusal>{
        let want=candidate(raw,edits)?;
        let next=self.reproject(&want)?;
        let w=span(edits,&lens.window,true).ok_or(Refusal::Structural)?;
        let n=next.cell_lens_window(&want,lens.address,w,false).ok_or(Refusal::Structural)?;
        if !self.equivalent_outer_coordinates(&next){return Err(Refusal::Structural)}
        self.verify_table_regions(raw,&want,&next,edits,Some(lens.address))?;
        self.verify_image_regions(raw,&want,&next,edits,None)?;
        self.verify_body_regions(raw,&want,&next,edits)?;
        self.verify_code_regions(raw,&want,&next,edits,None)?;
        let i=self.roots.iter().position(|r|r.source.start==lens.address.table_start).ok_or(Refusal::Stale)?;
        self.verify_roots(&want,&next,edits,i..i+1)?;
        self.verify_items(raw,&want,&next,edits,&BTreeSet::new(),&[],None)?;
        Ok((want,next,n))
    }
    pub fn plan_cell(
        &self,raw:&str,lens:&CellLens,local_before:(usize,usize),proposed:&str,local_after:(usize,usize),
    )->Result<Option<CellChange>,Refusal>{
        self.require_current(raw)?;
        let source_before=self.cell_selection(raw,lens,local_before)?;
        if lens.is_verbatim()||proposed.contains(['\r','\n'])
            ||!proposed.is_char_boundary(local_after.0)||!proposed.is_char_boundary(local_after.1){
            return Err(Refusal::Structural)
        }
        let before=lens.visible();
        if before==proposed{return Ok(None)}
        let(a,b)=(local_before.0.min(local_before.1),local_before.0.max(local_before.1));
        let(start,end,after)=if a!=b{
            let inserted=proposed.len().checked_sub(before.len()-(b-a)).ok_or(Refusal::Structural)?;
            (a,b,a+inserted)
        }else{
            if local_after.0!=local_after.1{return Err(Refusal::Structural)}
            let after=local_after.1;
            let suffix=proposed.get(after..).ok_or(Refusal::Boundary)?;
            if !before.ends_with(suffix){return Err(Refusal::Structural)}
            let end=before.len()-suffix.len();
            let start=a.min(after);
            if a>end||start>after{return Err(Refusal::Structural)}
            // A collapsed native event inserts at the caret or deletes to
            // one side. It cannot replace unrelated unselected text.
            if after>start && (start!=a||end!=a){return Err(Refusal::Structural)}
            if after==start && !(start==a||end==a){return Err(Refusal::Structural)}
            (start,end,after)
        };
        if start>end||!before.is_char_boundary(start)||!before.is_char_boundary(end)
          ||!proposed.is_char_boundary(start)||!proposed.is_char_boundary(after)
          ||before.get(..start)!=proposed.get(..start)||before.get(end..)!=proposed.get(after..)
          ||lens.map.hidden.iter().any(|h|!h.escape&&start<h.at&&h.at<end){
            return Err(Refusal::Structural)
        }
        let(mut sa,mut sb)=self.cell_selection(raw,lens,(start,end))?;
        if sa>sb{return Err(Refusal::Structural)}
        let insert=proposed.get(start..after).ok_or(Refusal::Boundary)?.to_owned();
        // A newly typed pipe is certified (escaped) by literal_cell_input.
        // Pipes already present as escaped literal pipes stay in the proposal.
        if insert.contains('|') { return Err(Refusal::Structural) }
        // Whitespace typed at the right edge of a concealed inline span exits it.
        if start==end && sa==sb {
            let exit=self.cell_inline_exit_insertion(lens,sa,&insert);
            sa=exit; sb=exit;
        }
        let edits=[Splice{source:sa..sb,insert}];
        let(want,next,n)=self.cell_candidate(raw,lens,&edits)?;
        if n.visible()!=proposed||!same_marks(raw,&want,lens,&n,&edits,&[],None){
            return Err(Refusal::Structural)
        }
        let source_after=next.cell_selection(&want,&n,local_after)?;
        if next.cell_local_selection(&want,&n,source_after)?!=local_after{return Err(Refusal::Structural)}
        Ok(Some(CellChange{expected:raw.to_owned(),candidate:want,source_before,source_after,next,lens:n,local_after}))
    }

    fn finish_cell_format(
        &self,
        raw: &str,
        lens: &CellLens,
        source_before: (usize, usize),
        edits: &[Splice],
        proposed: &str,
        local_after: (usize, usize),
        removed: Option<usize>,
        added: Option<(Range<usize>, Style)>,
    ) -> Result<Option<CellChange>, Refusal> {
        let (want, next, n) = self.cell_candidate(raw, lens, edits)?;
        if n.visible() != proposed || !same_marks(raw, &want, lens, &n, edits, removed.as_slice(), added) {
            return Err(Refusal::Structural);
        }
        let source_after = next.cell_selection(&want, &n, local_after)?;
        if next.cell_local_selection(&want, &n, source_after)? != local_after {
            return Err(Refusal::Structural);
        }
        Ok(Some(CellChange {
            expected: raw.to_owned(),
            candidate: want,
            source_before,
            source_after,
            next,
            lens: n,
            local_after,
        }))
    }

    /// Explicit four-style toggle. Removal discovers one certified mark by
    /// rendered coordinates, not by the innermost source delimiter affinity.
    /// Addition tries only explicit equivalent Markdown delimiter spellings;
    /// both paths require the complete current grammar witness.
    pub fn plan_cell_format(
        &self,
        raw: &str,
        lens: &CellLens,
        prior: (usize, usize),
        selected: (usize, usize),
        action: Action,
    ) -> Result<Option<CellChange>, Refusal> {
        self.require_current(raw)?;
        let source_before = self.cell_selection(raw, lens, prior)?;
        if lens.is_verbatim() {
            return Err(Refusal::Structural);
        }
        let style = match action {
            Action::Bold => Style::Strong,
            Action::Italic => Style::Emphasis,
            Action::Strike => Style::Strike,
            Action::Code => Style::Code,
            _ => return Err(Refusal::Structural),
        };
        let (a, b) = (selected.0.min(selected.1), selected.0.max(selected.1));
        let (sa, sb) = self.cell_selection(raw, lens, (a, b))?;
        if sa > sb {
            return Err(Refusal::Structural);
        }
        // The selection comes either from the active field itself, or an
        // explicit word-at-caret expansion that contains that same caret.
        if prior.0 != prior.1 && selected != prior
            || prior.0 == prior.1 && !(a <= prior.0 && prior.0 <= b)
        {
            return Err(Refusal::Structural);
        }
        let abs = |r: &Range<usize>| r.start + lens.window.start..r.end + lens.window.start;
        let mut existing = None;
        let mut overlapping_same_style = false;
        for (index, mark) in lens.map.marks.iter().enumerate() {
            if mark.style != style {
                continue;
            }
            let l = lens.map.display(mark.source.start).ok_or(Refusal::Structural)?;
            let r = lens.map.display(mark.source.end).ok_or(Refusal::Structural)?;
            let matches = if prior.0 == prior.1 {
                l <= prior.0 && prior.0 <= r
            } else {
                (l, r) == (a, b)
            };
            if matches && existing.replace((index, mark)).is_some() {
                // At an adjacent same-style seam (or identical nested style
                // ranges) there is no unique run to toggle.
                return Err(Refusal::Structural);
            }
            overlapping_same_style |= l < b && a < r;
        }
        if let Some((index, mark)) = existing {
            let open = abs(&mark.open);
            let close = abs(&mark.close);
            if prior.0 == prior.1
                && !(open.end <= source_before.0 && source_before.0 <= close.start)
            {
                // A neutral caret between adjacent distinct marks is not
                // actually inside either marked source payload.
                return Err(Refusal::Structural);
            }
            let edits = [
                Splice { source: open, insert: String::new() },
                Splice { source: close, insert: String::new() },
            ];
            return self.finish_cell_format(
                raw, lens, source_before, &edits, lens.visible(), prior, Some(index), None,
            );
        }
        if overlapping_same_style || lens.map.hidden.iter().any(|h| a < h.at && h.at < b) {
            return Err(Refusal::Structural);
        }
        let payload = lens.visible().get(a..b).ok_or(Refusal::Boundary)?;
        let text = if a == b { "text" } else { payload };
        if text.is_empty() || text.starts_with(char::is_whitespace) || text.ends_with(char::is_whitespace) {
            return Err(Refusal::Structural);
        }
        // With adjacent nested marks, a different spelling may preserve
        // parser ownership of the existing marker. Never change old markers.
        let markers = match style {
            Style::Strong => vec!["**".to_owned(), "__".to_owned()],
            Style::Emphasis => vec!["*".to_owned(), "_".to_owned()],
            Style::Strike => vec!["~~".to_owned()],
            Style::Code => {
                let max = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
                if text.starts_with('`') || text.ends_with('`') {
                    return Err(Refusal::Structural);
                }
                vec!["`".repeat(max + 1)]
            }
            _ => return Err(Refusal::Structural),
        };
        let mut failure = Refusal::Structural;
        for marker in markers {
            let mut proposed = lens.visible().to_owned();
            let (edits, added, local_after) = if a == b {
                proposed.insert_str(a, text);
                (
                    vec![Splice { source: sa..sa, insert: format!("{marker}{text}{marker}") }],
                    sa..sa + marker.len() * 2 + text.len(),
                    (a, a + text.len()),
                )
            } else {
                (
                    vec![
                        Splice { source: sa..sa, insert: marker.clone() },
                        Splice { source: sb..sb, insert: marker.clone() },
                    ],
                    sa..sb + 2 * marker.len(),
                    selected,
                )
            };
            match self.finish_cell_format(
                raw, lens, source_before, &edits, &proposed, local_after, None, Some((added, style)),
            ) {
                Ok(change) => return Ok(change),
                Err(e) => {
                    // Retrying a grammar refusal with a distinct explicit
                    // delimiter spelling is safe. Stale/over-limit inputs
                    // remain refused without speculating.
                    if !matches!(e, Refusal::Structural | Refusal::Boundary) {
                        return Err(e);
                    }
                    failure = e;
                }
            }
        }
        Err(failure)
    }

}

// Compare real protected marker ranges and exact original bytes, not just
// style names or rendered text. Format may add/remove one pair; explicit
// selected deletion may remove multiple *certified* pairs. Every removed
// pair must have both delimiter ranges fully covered by empty replacements.
pub(super) fn same_marks(
    raw: &str,
    want: &str,
    old: &CellLens,
    new: &CellLens,
    edits: &[Splice],
    removed: &[usize],
    added: Option<(Range<usize>, Style)>,
) -> bool {
    let old_abs = |r: &Range<usize>| r.start + old.window.start..r.end + old.window.start;
    let new_abs = |r: &Range<usize>| r.start + new.window.start..r.end + new.window.start;
    if removed.windows(2).any(|w| w[0] >= w[1])
        || removed.iter().any(|&i| i >= old.map.marks.len())
    {
        return false;
    }
    let expected = old.map.marks.len() - removed.len() + usize::from(added.is_some());
    if new.map.marks.len() != expected {
        return false;
    }
    let covered = |r: &Range<usize>| {
        edits.iter().any(|e| {
            e.insert.is_empty() && e.source.start <= r.start && r.end <= e.source.end
        })
    };
    let mut seen = vec![false; new.map.marks.len()];
    for (i, m) in old.map.marks.iter().enumerate() {
        let a = old_abs(&m.open);
        let b = old_abs(&m.close);
        if removed.binary_search(&i).is_ok() {
            if !covered(&a) || !covered(&b) {
                return false;
            }
            continue;
        }
        let Some(op)=map_span(edits,&a)else{return false};
        let Some(cl)=map_span(edits,&b)else{return false};
        if raw.get(a)!=want.get(op.clone())||raw.get(b)!=want.get(cl.clone()){return false}
        let Some((j,_))=new.map.marks.iter().enumerate().find(|(j,n)|!seen[*j]&&n.style==m.style
           &&new_abs(&n.open)==op&&new_abs(&n.close)==cl&&new_abs(&n.source)==(op.start..cl.end))
           else{return false};
        seen[j]=true;
    }
    if let Some((range,style))=added{
        let Some((j,_))=new.map.marks.iter().enumerate().find(|(j,n)|!seen[*j]&&n.style==style&&new_abs(&n.source)==range)
            else{return false};
        seen[j]=true;
    }
    seen.into_iter().all(|x|x)
}
