//! Framework 1 literal input inside a rich Live Edit table cell (#119, and
//! inline syntax completed inside a cell). A refused cell edit that adds bytes
//! is certified as one canonical source splice. A typed pipe is stored as the
//! escaped `\\|` spelling so the row keeps its column structure.
use super::{CellChange, Projection, Refusal, Splice, StructuralChange, candidate};
use crate::live_edit::CellLens;

#[derive(Debug)]
pub enum CellLiteral {
    /// The edited table stays a certified rich table; keep the cell editor.
    Cell(CellChange),
    /// The literal bytes (an escaped pipe) turn the table into a raw block.
    /// The source still changes in one transaction and the main Live Edit
    /// field shows the raw table, so editing continues without a pending lock.
    Outer(StructuralChange),
}

/// Escape every pipe that is not already escaped by an odd backslash run.
/// `before` is the source preceding the insertion point.
fn escape_cell_pipes(before: &str, insert: &str) -> String {
    let mut out = String::with_capacity(insert.len() + 2);
    let mut slashes = before.bytes().rev().take_while(|&b| b == b'\\').count();
    for c in insert.chars() {
        if c == '|' && slashes % 2 == 0 {
            out.push('\\');
        }
        slashes = if c == '\\' { slashes + 1 } else { 0 };
        out.push(c);
    }
    out
}

impl Projection {
    pub fn literal_cell_input(
        &self,
        raw: &str,
        lens: &CellLens,
        local_before: (usize, usize),
        proposed: &str,
        local_after: (usize, usize),
    ) -> Result<CellLiteral, Refusal> {
        self.require_current(raw)?;
        self.validate_lens(raw, lens)?;
        if lens.is_verbatim() || proposed.contains(['\r', '\n']) {
            return Err(Refusal::Structural);
        }
        if proposed.len() > super::super::MAX_SOURCE_BYTES {
            return Err(Refusal::Limit);
        }
        let before = lens.visible();
        let (a, b) = (local_before.0.min(local_before.1), local_before.0.max(local_before.1));
        if !before.is_char_boundary(a) || !before.is_char_boundary(b) {
            return Err(Refusal::Boundary);
        }
        let (start, end, after) = if a != b {
            let inserted = proposed
                .len()
                .checked_sub(before.len() - (b - a))
                .ok_or(Refusal::Structural)?;
            (a, b, a + inserted)
        } else {
            if local_after.0 != local_after.1 {
                return Err(Refusal::Structural);
            }
            let after = local_after.1;
            let suffix = proposed.get(after..).ok_or(Refusal::Boundary)?;
            if !before.ends_with(suffix) {
                return Err(Refusal::Structural);
            }
            let end = before.len() - suffix.len();
            let start = a.min(after);
            if a > end || start > after {
                return Err(Refusal::Structural);
            }
            if after > start && (start != a || end != a) {
                return Err(Refusal::Structural);
            }
            if after == start && !(start == a || end == a) {
                return Err(Refusal::Structural);
            }
            (start, end, after)
        };
        if start > end
            || !before.is_char_boundary(start)
            || !before.is_char_boundary(end)
            || !proposed.is_char_boundary(start)
            || !proposed.is_char_boundary(after)
            || before.get(..start) != proposed.get(..start)
            || before.get(end..) != proposed.get(after..)
        {
            return Err(Refusal::Structural);
        }
        let typed = proposed.get(start..after).ok_or(Refusal::Boundary)?;
        if typed.is_empty() {
            return Err(Refusal::Structural);
        }
        let (x, y) = self.cell_selection(raw, lens, (start, end))?;
        let (sa, sb) = (x.min(y), x.max(y));
        if sa > sb || sa < lens.window.start || sb > lens.window.end {
            return Err(Refusal::Boundary);
        }
        // Whitespace typed at the right edge of a concealed inline span exits it.
        let (sa, sb) = if sa == sb && start == end {
            let exit = self.cell_inline_exit_insertion(lens, sa, typed);
            (exit, exit)
        } else {
            (sa, sb)
        };
        let insert = escape_cell_pipes(&raw[..sa], typed);
        let edits = [Splice {
            source: sa..sb,
            insert: insert.clone(),
        }];
        let source_before = self.cell_selection(raw, lens, local_before)?;
        let inserted_end = sa + insert.len();
        if let Ok((want, next, n)) = self.cell_candidate(raw, lens, &edits) {
            let d = n.to_display(inserted_end).ok_or(Refusal::Structural)?;
            let (source_after, local_after) =
                if next.cell_selection(&want, &n, (d, d)).ok() == Some((inserted_end, inserted_end)) {
                    ((inserted_end, inserted_end), (d, d))
                } else {
                    (next.cell_selection(&want, &n, (d, d))?, (d, d))
                };
            return Ok(CellLiteral::Cell(CellChange {
                expected: raw.to_owned(),
                candidate: want,
                source_before,
                source_after,
                next,
                lens: n,
                local_after,
            }));
        }
        // Only an escaped pipe may leave the rich table representation.
        if !insert.contains('|') {
            return Err(Refusal::Structural);
        }
        let want = candidate(raw, &edits)?;
        let next = self.reproject(&want)?;
        let address = lens.address;
        if next.tables.iter().any(|t| t.source.start == address.table_start) {
            return Err(Refusal::Structural);
        }
        if !next.raw_blocks.iter().any(|r| r.range.start <= sa && inserted_end <= r.range.end) {
            return Err(Refusal::Structural);
        }
        let display = next.to_display(inserted_end);
        let source_after = if next.source_selection(display, display).is_ok()
            && next.to_display(inserted_end) == display
        {
            (inserted_end, inserted_end)
        } else {
            return Err(Refusal::Structural);
        };
        Ok(CellLiteral::Outer(StructuralChange {
            expected: raw.to_owned(),
            source_before,
            candidate: want,
            source_after,
            next,
        }))
    }
}
