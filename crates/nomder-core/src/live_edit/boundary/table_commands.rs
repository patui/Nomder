//! Cell and outside-object source permission. No UI mutation or normalized
//! table serialization is performed here.
use super::{Projection, Refusal, Splice, candidate, map_pos, map_span};
use crate::live_edit::{CellAddress, CellLens, TableObject};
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
                unchanged_cell(raw, want, edits, oc, nc)?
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
    pub fn plan_cell(
        &self,
        raw: &str,
        lens: &CellLens,
        local_before: (usize, usize),
        proposed: &str,
        local_after: (usize, usize),
    ) -> Result<Option<CellChange>, Refusal> {
        self.require_current(raw)?;
        let source_before = self.cell_selection(raw, lens, local_before)?;
        if proposed.contains(['\r', '\n', '|'])
            || !proposed.is_char_boundary(local_after.0)
            || !proposed.is_char_boundary(local_after.1)
        {
            return Err(Refusal::Structural);
        }
        if raw.get(lens.window.clone()).ok_or(Refusal::Stale)? == proposed {
            return Ok(None);
        }
        let edits = [Splice {
            source: lens.window.clone(),
            insert: proposed.to_owned(),
        }];
        let want = candidate(raw, &edits)?;
        let next = self.reproject(&want)?;
        let n = next
            .table(lens.address.table_start)
            .ok_or(Refusal::Structural)?;
        let c = n
            .cell(lens.address.row, lens.address.column)
            .ok_or(Refusal::Structural)?;
        let w = lens.window.start..lens.window.start + proposed.len();
        if w.start < c.raw.start
            || w.end > c.raw.end
            || want.get(w.clone()) != Some(proposed)
            || !self.equivalent_outer_coordinates(&next)
        {
            return Err(Refusal::Structural);
        }
        self.verify_table_regions(raw, &want, &next, &edits, Some(lens.address))?;
        self.verify_code_regions(raw, &want, &next, &edits, None)?;
        let i = self
            .roots
            .iter()
            .position(|r| r.source.start == lens.address.table_start)
            .ok_or(Refusal::Stale)?;
        self.verify_roots(&want, &next, &edits, i..i + 1)?;
        self.verify_items(raw, &want, &next, &edits, &BTreeSet::new(), &[], None)?;
        let next_lens = CellLens {
            address: lens.address,
            window: w,
        };
        let source_after = next.cell_selection(&want, &next_lens, local_after)?;
        Ok(Some(CellChange {
            expected: raw.to_owned(),
            candidate: want,
            source_before,
            source_after,
            next,
            lens: next_lens,
            local_after,
        }))
    }
}
