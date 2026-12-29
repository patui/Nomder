//! Pure-Rust transactional multi-caret Markdown editing engine (#225).
//!
//! Coordinates are canonical UTF-8 byte offsets into the single source buffer.
//! Every edit batch is validated atomically against the original source bytes
//! before anything is applied: invalid offsets, mid-UTF-8 / mid-CRLF splits,
//! overlapping edits, or read-only/IME/guarded states reject the entire batch
//! with zero partial mutations.

mod ops;
mod plan;

#[cfg(test)]
mod tests;

pub use ops::{
    add_caret_above, add_caret_below, add_next_occurrence, plan_backspace, plan_delete_forward,
    plan_indent, plan_insert, plan_outdent, plan_paste,
};
pub use plan::{apply_batch, validate_and_sort_edits};

/// One caret or selection expressed as original-document UTF-8 byte offsets.
/// When `anchor == focus` this is a collapsed caret; when `anchor > focus` it is
/// a reversed selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Selection {
    pub anchor: usize,
    pub focus: usize,
}

impl Selection {
    #[inline]
    pub const fn caret(at: usize) -> Self {
        Self { anchor: at, focus: at }
    }

    #[inline]
    pub const fn selection(anchor: usize, focus: usize) -> Self {
        Self { anchor, focus }
    }

    #[inline]
    pub const fn start(self) -> usize {
        if self.anchor <= self.focus { self.anchor } else { self.focus }
    }

    #[inline]
    pub const fn end(self) -> usize {
        if self.anchor <= self.focus { self.focus } else { self.anchor }
    }

    #[inline]
    pub const fn range(self) -> (usize, usize) {
        (self.start(), self.end())
    }

    #[inline]
    pub const fn is_empty(self) -> bool {
        self.anchor == self.focus
    }

    #[inline]
    pub const fn is_reversed(self) -> bool {
        self.anchor > self.focus
    }

    #[inline]
    pub const fn len(self) -> usize {
        self.end() - self.start()
    }
}

/// One original-coordinate replacement `start..end -> replacement`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEdit {
    pub start: usize,
    pub end: usize,
    pub replacement: String,
}

impl TextEdit {
    pub fn new(start: usize, end: usize, replacement: impl Into<String>) -> Self {
        Self { start, end, replacement: replacement.into() }
    }
}

/// Safety guards evaluated atomically before any multi-caret edit batch runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EditGuards {
    pub read_only: bool,
    pub composing: bool,
    pub guarded: bool,
}

impl EditGuards {
    pub const OPEN: Self = Self { read_only: false, composing: false, guarded: false };

    pub const fn check(self) -> Result<(), BatchRejectReason> {
        if self.read_only {
            return Err(BatchRejectReason::ReadOnly);
        }
        if self.composing {
            return Err(BatchRejectReason::Composing);
        }
        if self.guarded {
            return Err(BatchRejectReason::Guarded);
        }
        Ok(())
    }
}

/// Reason a transactional multi-caret batch was atomically rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatchRejectReason {
    ReadOnly,
    Composing,
    Guarded,
    EmptySelectionSet,
    OutOfBounds,
    InvalidRange,
    NonCharBoundary,
    MidCrlfBoundary,
    OverlappingEdits,
    UnsupportedStructure,
}

impl BatchRejectReason {
    /// Stable privacy-safe diagnostic code (never contains source/IME/clipboard text).
    pub const fn code(self) -> &'static str {
        match self {
            Self::ReadOnly => "read_only",
            Self::Composing => "ime_composing",
            Self::Guarded => "guarded",
            Self::EmptySelectionSet => "empty_selection_set",
            Self::OutOfBounds => "out_of_bounds",
            Self::InvalidRange => "invalid_range",
            Self::NonCharBoundary => "non_char_boundary",
            Self::MidCrlfBoundary => "mid_crlf_boundary",
            Self::OverlappingEdits => "overlapping_edits",
            Self::UnsupportedStructure => "unsupported_structure",
        }
    }
}

/// Validates that `offset` is within `source`, on a UTF-8 char boundary, and
/// does not split a `\r\n` pair.
pub fn validate_offset(source: &str, offset: usize) -> Result<(), BatchRejectReason> {
    if offset > source.len() {
        return Err(BatchRejectReason::OutOfBounds);
    }
    if !source.is_char_boundary(offset) {
        return Err(BatchRejectReason::NonCharBoundary);
    }
    let bytes = source.as_bytes();
    if offset > 0 && bytes[offset - 1] == b'\r' && bytes.get(offset) == Some(&b'\n') {
        return Err(BatchRejectReason::MidCrlfBoundary);
    }
    Ok(())
}

/// Canonical sorted, merged, non-overlapping selection set with a tracked primary caret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectionSet {
    selections: Vec<Selection>,
    primary: usize,
}

impl SelectionSet {
    /// Validates and normalizes `primary` + `secondary` against `source`.
    ///
    /// Rules:
    /// - Every offset must be a valid UTF-8, non-mid-CRLF offset in `source`.
    /// - Sorted in document order by `(start, end)`.
    /// - Duplicate collapsed carets merge into one.
    /// - Overlapping non-empty selections merge into their union.
    /// - A collapsed caret inside or touching a non-empty selection is absorbed by it.
    /// - Abutting non-empty selections `(a, b)` and `(b, c)` stay distinct.
    /// - The primary caret identity is preserved through sorting and merging.
    pub fn new(
        source: &str,
        primary: Selection,
        secondary: impl IntoIterator<Item = Selection>,
    ) -> Result<Self, BatchRejectReason> {
        validate_offset(source, primary.anchor)?;
        validate_offset(source, primary.focus)?;

        let mut tagged: Vec<(Selection, bool)> = Vec::new();
        tagged.push((primary, true));
        for sel in secondary {
            validate_offset(source, sel.anchor)?;
            validate_offset(source, sel.focus)?;
            tagged.push((sel, false));
        }
        Self::normalize_tagged(tagged)
    }

    pub fn from_slice(
        source: &str,
        selections: &[Selection],
        primary: usize,
    ) -> Result<Self, BatchRejectReason> {
        if selections.is_empty() || primary >= selections.len() {
            return Err(BatchRejectReason::EmptySelectionSet);
        }
        let mut tagged = Vec::with_capacity(selections.len());
        for (i, &sel) in selections.iter().enumerate() {
            validate_offset(source, sel.anchor)?;
            validate_offset(source, sel.focus)?;
            tagged.push((sel, i == primary));
        }
        Self::normalize_tagged(tagged)
    }

    fn normalize_tagged(mut tagged: Vec<(Selection, bool)>) -> Result<Self, BatchRejectReason> {
        if tagged.is_empty() {
            return Err(BatchRejectReason::EmptySelectionSet);
        }
        tagged.sort_by(|(a, a_pri), (b, b_pri)| {
            a.start()
                .cmp(&b.start())
                .then_with(|| a.end().cmp(&b.end()))
                .then_with(|| b_pri.cmp(a_pri))
        });

        let mut merged: Vec<(Selection, bool)> = Vec::with_capacity(tagged.len());
        for (sel, is_pri) in tagged {
            if let Some((last, last_pri)) = merged.last_mut() {
                let (ls, le) = last.range();
                let (cs, ce) = sel.range();
                let should_merge = if last.is_empty() && sel.is_empty() {
                    ls == cs
                } else if last.is_empty() {
                    // Collapsed caret at cs == ls touches or sits at start of non-empty sel.
                    ls >= cs && ls <= ce
                } else if sel.is_empty() {
                    // Collapsed caret inside or touching non-empty last.
                    cs >= ls && cs <= le
                } else {
                    // Two non-empty ranges: merge only when strictly overlapping (abutting stays distinct).
                    cs < le
                };
                if should_merge {
                    let ns = ls.min(cs);
                    let ne = le.max(ce);
                    let reversed = if is_pri {
                        sel.is_reversed()
                    } else if *last_pri {
                        last.is_reversed()
                    } else {
                        last.is_reversed()
                    };
                    *last = if reversed {
                        Selection::selection(ne, ns)
                    } else {
                        Selection::selection(ns, ne)
                    };
                    *last_pri |= is_pri;
                    continue;
                }
            }
            merged.push((sel, is_pri));
        }

        let primary = merged.iter().position(|(_, p)| *p).unwrap_or(0);
        let selections = merged.into_iter().map(|(s, _)| s).collect();
        Ok(Self { selections, primary })
    }

    #[inline]
    pub fn primary(&self) -> Selection {
        self.selections[self.primary]
    }

    #[inline]
    pub fn primary_index(&self) -> usize {
        self.primary
    }

    #[inline]
    pub fn selections(&self) -> &[Selection] {
        &self.selections
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.selections.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.selections.is_empty()
    }

    #[inline]
    pub fn has_extra(&self) -> bool {
        self.selections.len() > 1
    }

    pub fn secondary(&self) -> impl Iterator<Item = Selection> + '_ {
        self.selections
            .iter()
            .enumerate()
            .filter_map(|(i, &s)| (i != self.primary).then_some(s))
    }

    pub fn collapse_to_primary(&self) -> Self {
        Self { selections: vec![self.primary()], primary: 0 }
    }
}

/// Result of applying a validated transactional multi-caret edit batch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatchResult {
    pub text: String,
    pub selections: SelectionSet,
    pub applied_edits: Vec<TextEdit>,
}
