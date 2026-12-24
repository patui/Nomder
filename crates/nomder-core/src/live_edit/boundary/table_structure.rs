//! Certified structural table actions. The existing physical table planner
//! authorizes the local byte splice; the full Live projection authorizes the
//! new table topology and every unchanged surrounding object.
use super::{Projection, Refusal, Splice, candidate, map_pos, map_span, valid_endpoint};
use crate::live_edit::structures::SourceLines;
use crate::live_edit::{
    CellAddress, CellLens, LineKind, MAX_SOURCE_BYTES, MAX_TABLE_NATIVE_CELLS,
    MAX_TABLE_NATIVE_COLUMNS, TableObject,
};
use crate::table_edit::{self, Action, Limits, RawRow, RawTable, Row};
use std::{collections::BTreeSet, ops::Range};

/// A shape-changing source transaction, deliberately distinct from CellChange:
/// retaining mounted outer or child coordinate tickets is never authorized.
#[derive(Debug)]
pub struct TableActionChange {
    pub expected: String,
    pub candidate: String,
    pub source_before: (usize, usize),
    pub source_after: (usize, usize),
    pub next: Projection,
    pub lens: CellLens,
    pub local_after: (usize, usize),
}

/// A menu command is a capability for one physical row/column, not any cell
/// with the same label. Enforce native limits before calling the local planner.
fn action_cells(t: &TableObject, address: CellAddress, action: Action) -> Option<usize> {
    if t.source.start != address.table_start || t.cell(address.row, address.column).is_none() {
        return None;
    }
    let rows = t.raw.rows.len();
    let cols = t.raw.alignment.len();
    let row = address.row;
    let col = address.column;
    let body = match row {
        Row::Header => None,
        Row::Body(r) => Some(r),
    };
    let dimensions = match action {
        Action::InsertRow(i)
            if i <= rows
                && (i == rows
                    || match body {
                        None => i == 0,
                        Some(r) => i == r || i == r + 1,
                    }) =>
        {
            (rows + 1, cols)
        }
        Action::DeleteRow(i) if body == Some(i) => (rows - 1, cols),
        Action::MoveRow { from, to, column }
            if body == Some(from) && column == col && to < rows && from.abs_diff(to) == 1 =>
        {
            (rows, cols)
        }
        Action::InsertColumn { at, active } if active == row && (at == col || at == col + 1) => {
            (rows, cols + 1)
        }
        Action::DeleteColumn { column, active } if active == row && column == col && cols > 1 => {
            (rows, cols - 1)
        }
        Action::MoveColumn { from, to, active }
            if active == row && from == col && to < cols && from.abs_diff(to) == 1 =>
        {
            (rows, cols)
        }
        Action::Align { column, active, .. } if active == row && column == col => (rows, cols),
        _ => return None,
    };
    let (r, c) = dimensions;
    let n = (r + 1).checked_mul(c)?;
    (c <= MAX_TABLE_NATIVE_COLUMNS && n <= MAX_TABLE_NATIVE_CELLS).then_some(n)
}

fn span(t: &RawTable) -> Range<usize> {
    t.header.line.start..t.rows.last().unwrap_or(&t.delimiter).line.end
}

fn row_matches(local: &RawRow, full: &RawRow, offset: usize) -> bool {
    let translate = |r: &Range<usize>| r.start + offset..r.end + offset;
    translate(&local.content) == full.content
        && translate(&local.line) == full.line
        && local.leading_pipe.and_then(|p| p.checked_add(offset)) == full.leading_pipe
        && local.trailing_pipe.and_then(|p| p.checked_add(offset)) == full.trailing_pipe
        && local.cells.len() == full.cells.len()
        && local
            .cells
            .iter()
            .zip(&full.cells)
            .all(|(a, b)| translate(&a.raw) == b.raw && translate(&a.trimmed) == b.trimmed)
}
fn witness_matches(local: &RawTable, full: &RawTable, offset: usize) -> bool {
    local.alignment == full.alignment
        && local.rows.len() == full.rows.len()
        && row_matches(&local.header, &full.header, offset)
        && row_matches(&local.delimiter, &full.delimiter, offset)
        && local
            .rows
            .iter()
            .zip(&full.rows)
            .all(|(a, b)| row_matches(a, b, offset))
}

// Shape planner preserves the raw bytes of every moved/surviving cell.
// The full-document inline parse must also preserve its relative proof.
fn inline_witness(old:&TableObject,new:&TableObject,action:Action)->bool{
    let swap=|i,a,b|if i==a{b}else if i==b{a}else{i};
    for(row,r) in new.rows(){
        let prior=match(row,action){
            (Row::Body(i),Action::InsertRow(at)) if i==at=>None,
            (Row::Body(i),Action::InsertRow(at))=>Some(Row::Body(i-usize::from(i>at))),
            (Row::Body(i),Action::DeleteRow(at))=>Some(Row::Body(i+usize::from(i>=at))),
            (Row::Body(i),Action::MoveRow{from,to,..})=>Some(Row::Body(swap(i,from,to))),
            _=>Some(row)
        };
        for col in 0..r.cells.len(){
            let before=match action{
                Action::InsertColumn{at,..} if col==at=>None,
                Action::InsertColumn{at,..}=>Some(col-usize::from(col>at)),
                Action::DeleteColumn{column,..}=>Some(col+usize::from(col>=column)),
                Action::MoveColumn{from,to,..}=>Some(swap(col,from,to)),
                _=>Some(col)
            };
            let Some(map)=new.inline_map(row,col)else{return false};
            match prior.zip(before){
                Some((r,c)) if old.inline_map(r,c)==Some(map)=>{},
                None if map.visible.is_empty()&&map.hidden.is_empty()=>{},
                _=>return false
            }
        }
    }
    true
}

impl Projection {
    /// The only legitimate visible-text difference of a plain table
    /// structural edit is the preserved final line terminator of the table.
    /// For example deleting the last CRLF row may expose the previous LF.
    /// Revalidate the entire outer view using that precise displayed splice,
    /// separately from source coordinates. A matching display string alone
    /// is not a mapping certificate.
    fn verify_table_action_view(
        &self,
        raw: &str,
        want: &str,
        next: &Self,
        edits: &[Splice],
        old: &TableObject,
        new: &TableObject,
    ) -> Result<(), Refusal> {
        let old_eol = raw
            .get(old.hidden.end..old.source.end)
            .ok_or(Refusal::Structural)?;
        let new_eol = want
            .get(new.hidden.end..new.source.end)
            .ok_or(Refusal::Structural)?;
        if !matches!(old_eol, "" | "\r\n" | "\n")
            || !matches!(new_eol, "" | "\r\n" | "\n")
            || old.anchor != new.anchor
            || old.display_row != new.display_row
            || self.visible.get(old.anchor..old.anchor + old_eol.len()) != Some(old_eol)
            || next.visible.get(new.anchor..new.anchor + new_eol.len()) != Some(new_eol)
            || old_eol.is_empty() != new_eol.is_empty()
            || self.row_mode != next.row_mode
        {
            return Err(Refusal::Structural);
        }
        let display_edits = if old_eol == new_eol {
            vec![]
        } else {
            vec![Splice {
                source: old.anchor..old.anchor + old_eol.len(),
                insert: new_eol.to_owned(),
            }]
        };
        if candidate(&self.visible, &display_edits)? != next.visible {
            return Err(Refusal::Structural);
        }
        if self.runs.len() != next.runs.len()
            || self.raw_blocks.len() != next.raw_blocks.len()
            || !self.runs.iter().zip(&next.runs).all(|(a, b)| {
                map_span(&display_edits, &a.range).as_ref() == Some(&b.range) && a.style == b.style
            })
            || !self.raw_blocks.iter().zip(&next.raw_blocks).all(|(a, b)| {
                map_span(&display_edits, &a.range).as_ref() == Some(&b.range) && a.kind == b.kind
            })
            || self.hidden.len() != next.hidden.len()
        {
            return Err(Refusal::Structural);
        }
        let mut own = 0;
        for (a, b) in self.hidden.iter().zip(&next.hidden) {
            if a.source == old.hidden {
                own += 1;
                if b.source != new.hidden
                    || a.at != old.anchor
                    || b.at != new.anchor
                    || a.open != b.open
                {
                    return Err(Refusal::Structural);
                }
            } else {
                let after = if a.source.end <= old.source.start {
                    false
                } else if a.source.start >= old.source.end {
                    true
                } else {
                    return Err(Refusal::Structural);
                };
                if map_span(edits, &a.source).as_ref() != Some(&b.source)
                    || raw.get(a.source.clone()) != want.get(b.source.clone())
                    || map_pos(&display_edits, a.at, after) != Some(b.at)
                    || a.open != b.open
                {
                    return Err(Refusal::Structural);
                }
            }
        }
        if own != 1
            || self.lines.len() != next.lines.len()
            || self.code_blocks.len() != next.code_blocks.len()
            || self.tables.len() != next.tables.len()
        {
            return Err(Refusal::Structural);
        }
        let source_rows = SourceLines::new(want);
        for (a, b) in self.lines.iter().zip(&next.lines) {
            let kind = match (&a.kind, &b.kind) {
                (
                    LineKind::Task {
                        checked: x,
                        state: p,
                    },
                    LineKind::Task {
                        checked: y,
                        state: q,
                    },
                ) => x == y && map_pos(edits, *p, true) == Some(*q),
                (x, y) => x == y,
            };
            if map_span(edits, &a.prefix).as_ref() != Some(&b.prefix)
                || raw.get(a.prefix.clone()) != want.get(b.prefix.clone())
                || source_rows.row(b.prefix.start) != b.row
                || a.display_row != b.display_row
                || map_span(&display_edits, &(a.body_start..a.body_end)).as_ref()
                    != Some(&(b.body_start..b.body_end))
                || a.level != b.level
                || !kind
            {
                return Err(Refusal::Structural);
            }
        }
        // Exact source bodies/opener/closer already checked by verify_code_regions.
        for (a, b) in self.code_blocks.iter().zip(&next.code_blocks) {
            if map_span(&display_edits, &a.visible).as_ref() != Some(&b.visible)
                || a.display_rows != b.display_rows
                || source_rows.row(b.opener.start) != b.source_row
            {
                return Err(Refusal::Structural);
            }
        }
        for (a, b) in self.tables.iter().zip(&next.tables) {
            if a.source == old.source {
                if b.source != new.source {
                    return Err(Refusal::Structural);
                }
            } else {
                // A change may only authorize this one exact table. Preserve
                // neighboring hidden cells, all their trivia and identity.
                super::table_commands::same_rows(raw, want, edits, a, b, None)
                    .ok_or(Refusal::Structural)?;
                if map_pos(&display_edits, a.anchor, a.source.start >= old.source.end)
                    != Some(b.anchor)
                    || a.display_row != b.display_row
                {
                    return Err(Refusal::Structural);
                }
            }
        }
        Ok(())
    }

    pub fn table_action_available(&self, address: CellAddress, action: Action) -> bool {
        let Some(t) = self.table(address.table_start) else {
            return false;
        };
        let Some(new_cells) = action_cells(t, address, action) else {
            return false;
        };
        self.tables
            .iter()
            .map(TableObject::cell_count)
            .sum::<usize>()
            .saturating_sub(t.cell_count())
            .saturating_add(new_cells)
            <= MAX_TABLE_NATIVE_CELLS
    }

    /// A verified context target may differ from the current source caret:
    /// opening an inactive-cell menu does not move its current selection.
    /// Source_before is the actual canonical directed selection, separately
    /// bound to the mounted owner by the app; it grants no target authority.
    pub fn plan_table_action(
        &self,
        raw: &str,
        address: CellAddress,
        source_before: (usize, usize),
        action: Action,
        bom: bool,
    ) -> Result<Option<TableActionChange>, Refusal> {
        self.require_current(raw)?;
        if !valid_endpoint(raw, source_before.0) || !valid_endpoint(raw, source_before.1) {
            return Err(Refusal::Boundary);
        }
        let t = self.table(address.table_start).ok_or(Refusal::Stale)?;
        if !self.table_action_available(address, action) {
            return Err(Refusal::Structural);
        }
        let resolve = self.table_resolver.ok_or(Refusal::Stale)?;
        let mut witness = None;
        let planned = table_edit::plan(
            raw,
            &t.raw,
            action,
            Limits {
                max_file_bytes: MAX_SOURCE_BYTES + usize::from(bom) * 3,
                bom,
            },
            |fragment| {
                let shape = resolve(fragment, 0)?;
                let spelling = fragment.get(span(&shape))?.to_owned();
                witness = Some((shape.clone(), spelling));
                Some(shape)
            },
        )
        .map_err(|error| match error {
            table_edit::Error::Budget | table_edit::Error::FileTooLarge => Refusal::Limit,
            _ => Refusal::Structural,
        })?;
        let Some(plan) = planned else { return Ok(None) };
        let (range, replacement) = plan.guarded_replacement(raw).ok_or(Refusal::Stale)?;
        if range.start < t.source.start || range.end > t.source.end {
            return Err(Refusal::Structural);
        }
        let edits = [Splice {
            source: range,
            insert: replacement.to_owned(),
        }];
        let want = candidate(raw, &edits)?;
        let next = self.reproject(&want)?;
        let n = next.table(address.table_start).ok_or(Refusal::Structural)?;
        let expected_span = map_pos(&edits, t.source.start, false).ok_or(Refusal::Structural)?
            ..map_pos(&edits, t.source.end, true).ok_or(Refusal::Structural)?;
        let (local, spelling) = witness.ok_or(Refusal::Structural)?;
        if expected_span != n.source
            || want.get(n.source.clone()) != Some(spelling.as_str())
            || !witness_matches(&local, &n.raw, n.source.start)
            || !inline_witness(t,n,action)
        {
            return Err(Refusal::Structural);
        }
        let i = self
            .roots
            .iter()
            .position(|r| r.source == t.source)
            .ok_or(Refusal::Stale)?;
        self.verify_roots(&want, &next, &edits, i..i + 1)?;
        self.verify_items(raw, &want, &next, &edits, &BTreeSet::new(), &[], None)?;
        self.verify_code_regions(raw, &want, &next, &edits, None)?;
        self.verify_image_regions(raw,&want,&next,&edits,None)?;
        self.verify_math_regions(raw,&want,&next,&edits)?;
        self.verify_table_action_view(raw, &want, &next, &edits, t, n)?;
        let dest = CellAddress {
            table_start: n.source.start,
            row: plan.row,
            column: plan.column,
        };
        let lens = next.cell_lens(dest).ok_or(Refusal::Structural)?;
        // The local physical planner returns the trimmed source start. For a
        // rich destination the first editable caret is after its opening
        // delimiters, as proved by that destination's actual inline map.
        if plan.caret!=lens.window.start{return Err(Refusal::Structural)}
        let local=(0,0);
        let after=next.cell_selection(&want,&lens,local)?;
        if next.cell_local_selection(&want,&lens,after)?!=local||!valid_endpoint(&want,after.0){
            return Err(Refusal::Structural)
        }
        Ok(Some(TableActionChange {
            expected: raw.to_owned(),
            candidate: want,
            source_before,
            source_after: after,
            next,
            lens,
            local_after: local,
        }))
    }
}
