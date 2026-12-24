//! Explicit selected deletion over a parser-certified native table cell.
//! A source splice may remove hidden syntax only when its complete rendered
//! mark was actually selected, and both original delimiter ranges are known.
//! Ordinary input (paste, replacement, IME, collapsed native deletion) keeps
//! the stricter pre-existing planner; this is never an inferred style rewrite.
use super::{Projection, Refusal, Splice, table_commands::{CellChange, same_marks}};
use crate::live_edit::CellLens;
use std::ops::Range;

/// Exact selected visible slices in direct source segments. The source and
/// display text in each segment agree byte-for-byte, with hidden spans solely
/// occupying the gaps. No source endpoint can widen the selected payload.
fn selected_slices(lens: &CellLens, selection: Range<usize>) -> Result<Vec<Range<usize>>, Refusal> {
    let (mut source, mut shown) = (0, 0);
    let mut ranges = Vec::new();
    let mut total = 0usize;
    let mut direct = |src: Range<usize>, display: Range<usize>| -> Result<(), Refusal> {
        if src.start > src.end || display.start > display.end || src.len() != display.len() {
            return Err(Refusal::Structural);
        }
        let lo = selection.start.max(display.start);
        let hi = selection.end.min(display.end);
        if lo < hi {
            ranges.push(src.start + lo - display.start..src.start + hi - display.start);
            total += hi - lo;
        }
        Ok(())
    };
    for h in &lens.map.hidden {
        if h.source.start < source || h.source.end <= h.source.start || h.at < shown {
            return Err(Refusal::Structural);
        }
        direct(source..h.source.start, shown..h.at)?;
        (source, shown) = (h.source.end, h.at);
    }
    direct(source..lens.map.source_len, shown..lens.visible().len())?;
    if total != selection.len() {
        return Err(Refusal::Structural);
    }
    Ok(ranges)
}

/// Convert the independent direct and hidden deletion intervals to ordered
/// absolute empty splices; intersecting source intervals are a failed proof,
/// while adjoining intervals can be coalesced without removing extra bytes.
fn deletion_splices(raw: &str, lens: &CellLens, mut ranges: Vec<Range<usize>>) -> Result<Vec<Splice>, Refusal> {
    ranges.sort_unstable_by_key(|r| (r.start, r.end));
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for r in ranges {
        if r.start >= r.end || r.end > lens.window.len() {
            return Err(Refusal::Structural);
        }
        let abs = lens.window.start + r.start..lens.window.start + r.end;
        if raw.get(abs.clone()).is_none() {
            return Err(Refusal::Boundary);
        }
        if let Some(last) = merged.last_mut() {
            if abs.start < last.end {
                return Err(Refusal::Structural);
            }
            if abs.start == last.end {
                last.end = abs.end;
                continue;
            }
        }
        merged.push(abs);
    }
    Ok(merged.into_iter().map(|source| Splice { source, insert: String::new() }).collect())
}

impl Projection {
    /// An explicit native Delete/Cut of an actual, noncollapsed selection.
    /// No hidden bytes are removed for a merely partial rich mark. The prior
    /// directed canonical selection is preserved for one source Undo even if
    /// the authorized empty splices also consume both delimiters of a whole
    /// run (including a complete ordinary link's hidden destination/title).
    pub fn plan_cell_delete(
        &self,
        raw: &str,
        lens: &CellLens,
        directed: (usize, usize),
    ) -> Result<Option<CellChange>, Refusal> {
        self.require_current(raw)?;
        if lens.is_verbatim() || directed.0 == directed.1 {
            return Err(Refusal::Structural);
        }
        let source_before = self.cell_selection(raw, lens, directed)?;
        if self.cell_local_selection(raw, lens, source_before)? != directed {
            return Err(Refusal::Structural);
        }
        let (a, b) = (directed.0.min(directed.1), directed.0.max(directed.1));
        let visible = lens.visible();
        let mut proposed = visible.get(..a).ok_or(Refusal::Boundary)?.to_owned();
        proposed.push_str(visible.get(b..).ok_or(Refusal::Boundary)?);

        let mut complete = Vec::new();
        let mut owned_markers = Vec::new();
        for (i, m) in lens.map.marks.iter().enumerate() {
            let l = lens.map.display(m.source.start).ok_or(Refusal::Structural)?;
            let r = lens.map.display(m.source.end).ok_or(Refusal::Structural)?;
            if l >= r {
                return Err(Refusal::Structural);
            }
            if a <= l && r <= b {
                complete.push(i);
                owned_markers.extend([m.open.clone(), m.close.clone()]);
            }
        }
        if complete.is_empty() {
            // Preserve every existing ordinary deletion guard. In particular,
            // a partially selected boundary across hidden syntax stays a
            // refusal when no complete mark was explicitly selected.
            return self.plan_cell(raw, lens, directed, &proposed, (a, a));
        }
        let mut ranges = selected_slices(lens, a..b)?;
        ranges.extend(owned_markers);
        let edits = deletion_splices(raw, lens, ranges)?;
        let (want, next, n) = self.cell_candidate(raw, lens, &edits)?;
        if n.visible() != proposed || !same_marks(raw, &want, lens, &n, &edits, &complete, None) {
            return Err(Refusal::Structural);
        }
        let local_after = (a, a);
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
}
