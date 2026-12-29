//! Atomic validation, single-pass application, and O(S + E) selection remapping.

use super::{
    BatchRejectReason, BatchResult, EditGuards, Selection, SelectionSet, TextEdit, validate_offset,
};

/// Validates every edit against `source`, sorts canonically by `(start, end)`,
/// and atomically rejects any overlapping or colliding edits.
pub fn validate_and_sort_edits(
    source: &str,
    edits: &[TextEdit],
) -> Result<Vec<TextEdit>, BatchRejectReason> {
    let mut sorted = Vec::with_capacity(edits.len());
    for e in edits {
        if e.start > e.end {
            return Err(BatchRejectReason::InvalidRange);
        }
        validate_offset(source, e.start)?;
        validate_offset(source, e.end)?;
        sorted.push(e.clone());
    }
    sorted.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.end.cmp(&b.end)));

    for pair in sorted.windows(2) {
        let prev = &pair[0];
        let next = &pair[1];
        if prev.end > next.start {
            return Err(BatchRejectReason::OverlappingEdits);
        }
        // Two distinct insertions at the exact same byte offset have ambiguous ordering.
        if prev.start == next.start && prev.end == next.end {
            return Err(BatchRejectReason::OverlappingEdits);
        }
    }
    Ok(sorted)
}

/// Validates guards, selections, and edits atomically, applies all edits in one
/// O(N + E) pass, and remaps all selections in one O(S + E) pass.
pub fn apply_batch(
    source: &str,
    selections: &SelectionSet,
    edits: &[TextEdit],
    guards: EditGuards,
) -> Result<BatchResult, BatchRejectReason> {
    guards.check()?;
    for sel in selections.selections() {
        validate_offset(source, sel.anchor)?;
        validate_offset(source, sel.focus)?;
    }

    let sorted = validate_and_sort_edits(source, edits)?;
    let new_text = apply_sorted_edits_unchecked(source, &sorted);
    let remapped = remap_selections(selections, &sorted, &new_text)?;

    Ok(BatchResult { text: new_text, selections: remapped, applied_edits: sorted })
}

/// Applies already-validated, sorted, non-overlapping edits in a single O(N + E) pass.
pub(super) fn apply_sorted_edits_unchecked(source: &str, sorted: &[TextEdit]) -> String {
    let mut new_len: isize = source.len() as isize;
    for e in sorted {
        new_len += e.replacement.len() as isize - (e.end - e.start) as isize;
    }
    let mut out = String::with_capacity(new_len.max(0) as usize);
    let mut cursor = 0usize;
    for e in sorted {
        out.push_str(&source[cursor..e.start]);
        out.push_str(&e.replacement);
        cursor = e.end;
    }
    out.push_str(&source[cursor..]);
    out
}

/// Remaps `selections` across `sorted` non-overlapping edits in O(S + E).
///
/// For each endpoint `pos`:
/// - Strictly before an edit: shifted by cumulative delta of earlier edits.
/// - Inside or at the end of an edit `e.start..e.end`: maps to the end of `e.replacement`
///   (or start of `e.replacement` if `pos == e.start` and `e` is non-empty deletion/replacement
///   that does not start inside a selection).
fn remap_selections(
    selections: &SelectionSet,
    sorted: &[TextEdit],
    new_text: &str,
) -> Result<SelectionSet, BatchRejectReason> {
    if sorted.is_empty() {
        return Ok(selections.clone());
    }

    // Precompute cumulative byte delta after each edit so each lookup is O(1) amortized
    // or O(log E) via binary search (handles reversed selections cleanly).
    let mut prefix_delta: Vec<isize> = Vec::with_capacity(sorted.len() + 1);
    prefix_delta.push(0);
    let mut acc: isize = 0;
    for e in sorted {
        acc += e.replacement.len() as isize - (e.end - e.start) as isize;
        prefix_delta.push(acc);
    }

    let map_point = |pos: usize, bias_right_on_insert: bool| -> usize {
        // Find the first edit with e.end > pos, or e.start >= pos for collapsed insertions.
        let idx = sorted.partition_point(|e| e.end < pos || (e.end == pos && e.start < e.end));
        if idx < sorted.len() {
            let e = &sorted[idx];
            if e.start == e.end && e.start == pos {
                // Collapsed insertion right at pos.
                let base = (pos as isize + prefix_delta[idx]) as usize;
                return if bias_right_on_insert { base + e.replacement.len() } else { base };
            }
            if pos >= e.start && pos <= e.end {
                let edit_new_start = (e.start as isize + prefix_delta[idx]) as usize;
                if pos == e.start && !bias_right_on_insert {
                    return edit_new_start;
                }
                return edit_new_start + e.replacement.len();
            }
        }
        (pos as isize + prefix_delta[idx]) as usize
    };

    let mut out = Vec::with_capacity(selections.len());
    for &sel in selections.selections() {
        if sel.is_empty() {
            let p = map_point(sel.focus, true);
            out.push(Selection::caret(p));
        } else {
            let (s, e) = sel.range();
            let ns = map_point(s, false);
            let ne = map_point(e, true);
            out.push(if sel.is_reversed() {
                Selection::selection(ne, ns)
            } else {
                Selection::selection(ns, ne)
            });
        }
    }
    SelectionSet::from_slice(new_text, &out, selections.primary_index())
}
