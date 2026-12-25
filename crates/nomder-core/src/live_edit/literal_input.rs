//! Framework 1 literal input: a native field edit that changes Markdown syntax
//! (completing inline delimiters, starting a block marker, filling an empty
//! heading) is still one intentional source splice. The ordinary W1 planner
//! refuses it because the rendered text no longer equals the typed field text.
//! This planner certifies the same source splice as one canonical transaction
//! whose result is the reprojected view, so the edit joins the shared source
//! Undo history instead of entering the pending-edit recovery state.
use super::{Projection, Refusal, StructuralChange, MAX_SOURCE_BYTES};

/// Visible-coordinate delta of one native field event.
pub(super) struct FieldDelta {
    pub start: usize,
    pub end: usize,
    pub after: usize,
}

impl Projection {
    /// Recover the replaced visible range and the post-event caret from the
    /// pre-event selection, exactly as the ordinary field planner does.
    pub(super) fn field_delta(
        &self,
        old: (usize, usize),
        new: &str,
        after: usize,
    ) -> Result<FieldDelta, Refusal> {
        if new.len() > MAX_SOURCE_BYTES || !new.is_char_boundary(after) {
            return Err(Refusal::Limit);
        }
        let before = &self.visible;
        let (a, b) = (old.0.min(old.1), old.0.max(old.1));
        if !before.is_char_boundary(a) || !before.is_char_boundary(b) {
            return Err(Refusal::Boundary);
        }
        let suffix = new.get(after..).ok_or(Refusal::Boundary)?;
        if !before.ends_with(suffix) {
            return Err(Refusal::Structural);
        }
        let end = before.len() - suffix.len();
        let start = if a != b {
            if b != end {
                return Err(Refusal::Structural);
            }
            a
        } else if a <= end {
            a.min(after)
        } else {
            return Err(Refusal::Structural);
        };
        if !before.is_char_boundary(start)
            || !before.is_char_boundary(end)
            || start > end
            || !new.is_char_boundary(start)
            || start > after
            || before[..start] != new[..start]
        {
            return Err(Refusal::Structural);
        }
        Ok(FieldDelta { start, end, after })
    }

    /// Certify a syntax-changing insertion or replacement as a literal source
    /// splice. Only edits that add bytes qualify: pure removals keep their
    /// dedicated deletion intents. The inserted bytes are exactly the bytes the
    /// user typed or pasted into the field.
    pub fn literal_input(
        &self,
        raw: &str,
        old: (usize, usize),
        new: &str,
        after: usize,
    ) -> Result<StructuralChange, Refusal> {
        self.require_current(raw)?;
        let delta = self.field_delta(old, new, after)?;
        let insert = new.get(delta.start..delta.after).ok_or(Refusal::Boundary)?;
        if insert.is_empty() {
            return Err(Refusal::Structural);
        }
        // Only a collapsed caret is certified here. Replacing a selection that
        // crosses concealed syntax (for example select-all paste) keeps the
        // existing refusal/pending recovery, because the visible selection does
        // not own the hidden delimiters around it.
        if old.0 != old.1 {
            return Err(Refusal::Structural);
        }
        if self.touches_embedded_object(delta.start, delta.end) {
            return Err(Refusal::Structural);
        }
        // Code bodies keep their exact literal planner; never reinterpret them.
        if self.code_selection(delta.start, delta.end)?.is_some() {
            return Err(Refusal::Structural);
        }
        let (sa, sb) = if delta.start == delta.end {
            self.source_selection(delta.start, delta.end)?
        } else {
            let (lo, hi) = self.source_selection(delta.start, delta.end)?;
            (lo.min(hi), lo.max(hi))
        };
        if sa > sb || !raw.is_char_boundary(sa) || !raw.is_char_boundary(sb) {
            return Err(Refusal::Boundary);
        }
        // Whitespace typed at the right edge of a concealed inline span exits it.
        let (sa, sb) = if sa == sb {
            let exit = self.inline_exit_insertion(sa, insert);
            (exit, exit)
        } else {
            (sa, sb)
        };
        let mut candidate = String::with_capacity(raw.len() + insert.len());
        candidate.push_str(&raw[..sa]);
        candidate.push_str(insert);
        candidate.push_str(&raw[sb..]);
        if candidate.len() > MAX_SOURCE_BYTES {
            return Err(Refusal::Limit);
        }
        let next = self.reproject(&candidate)?;
        let inserted_end = sa + insert.len();
        let source_after = Self::caret_after_literal(&next, inserted_end)?;
        let source_before = self.source_selection(old.0, old.1)?;
        Ok(StructuralChange {
            expected: raw.to_owned(),
            source_before,
            candidate,
            source_after,
            next,
        })
    }

    /// Place the caret after the inserted bytes. If that source position sits
    /// inside concealed syntax (for example just after a closing delimiter),
    /// use the canonical caret of the same visible position so the selection
    /// stays a real, reversible display caret.
    fn caret_after_literal(next: &Projection, at: usize) -> Result<(usize, usize), Refusal> {
        let display = next.to_display(at);
        if let Ok(mapped) = next.source_selection(display, display) {
            if mapped.0 == mapped.1 && next.to_display(mapped.0) == display {
                // Prefer the inserted end itself when it is already canonical.
                if next.source_selection(display, display) == Ok((at, at)) {
                    return Ok((at, at));
                }
                return Ok(mapped);
            }
        }
        if next.image_anchor_selection((at, at))
            || next.math_anchor_selection((at, at))
            || next.diagram_anchor_selection((at, at))
        {
            return Ok((at, at));
        }
        Err(Refusal::Structural)
    }
}
