//! Source/display endpoints and explicit delimiter affinity.
use super::{Projection, Refusal};
impl Projection {
    /// Return the exact single source byte for an intentional checkbox activation.
    /// The caller must also bind document/model/revision and perform one undoable change.
    pub fn task_change(
        &self,
        raw: &str,
        row: usize,
    ) -> Result<(std::ops::Range<usize>, char), Refusal> {
        let i = self
            .lines
            .binary_search_by_key(&row, |v| v.row)
            .map_err(|_| Refusal::Stale)?;
        let line = &self.lines[i];
        let super::LineKind::Task { checked, state } = line.kind else {
            return Err(Refusal::Structural);
        };
        if state == 0
            || raw.as_bytes().get(state - 1) != Some(&b'[')
            || raw.as_bytes().get(state + 1) != Some(&b']')
            || !line.prefix.contains(&state)
        {
            return Err(Refusal::Stale);
        }
        match (raw.as_bytes().get(state), checked) {
            (Some(b'X' | b'x'), true) => Ok((state..state + 1, ' ')),
            (Some(b' '), false) => Ok((state..state + 1, 'x')),
            _ => Err(Refusal::Stale),
        }
    }
    pub fn raw_at(&self, visible_caret: usize) -> Option<&super::RawBlock> {
        let i = self
            .raw_blocks
            .partition_point(|b| b.range.start <= visible_caret);
        self.raw_blocks
            .get(i.checked_sub(1)?)
            .filter(|b| visible_caret <= b.range.end)
    }

    pub fn to_display(&self, offset: usize) -> usize {
        // A raw caret inside a character reference must never yield an
        // interior UTF-8 byte of its display scalar.
        let n = self.references.partition_point(|r| r.source.end <= offset);
        let offset = self.references.get(n).filter(|r| r.source.start < offset)
            .map_or(offset, |r| r.source.start);
        let i = self.hidden.partition_point(|h| h.source.start < offset);
        if i == 0 {
            return offset.min(self.visible.len());
        }
        let h = &self.hidden[i - 1];
        (h.at + offset.saturating_sub(h.source.end)).min(self.visible.len())
    }

    // An entity's hidden prefix belongs to the following glyph, not to
    // delimiter affinity. Editing at this stop must precede the whole atom.
    fn editable_hidden_end(&self, v: usize) -> usize {
        let j = self.hidden.partition_point(|h| h.at <= v);
        if let Some(h) = j.checked_sub(1).and_then(|i| self.hidden.get(i))
            && h.at == v
            && let Ok(n) = self.references.binary_search_by_key(&h.source.start, |r| r.source.start)
            && self.references[n].prefix() == h.source {
            j - 1
        } else {
            j
        }
    }

    pub(super) fn edges(&self, v: usize) -> Result<(usize, usize), Refusal> {
        if !self.visible.is_char_boundary(v) {
            return Err(Refusal::Boundary);
        }
        let i = self.hidden.partition_point(|h| h.at < v);
        let j = self.editable_hidden_end(v);
        if i != j {
            return Ok((self.hidden[i].source.start, self.hidden[j - 1].source.end));
        }
        let off = if i == 0 {
            v
        } else {
            let h = &self.hidden[i - 1];
            h.source.end + v - h.at
        };
        Ok((off, off))
    }

    pub fn caret(&self, v: usize) -> Result<usize, Refusal> {
        if self.touches_embedded_object(v, v) {
            return Err(Refusal::Structural);
        }
        // One existing empty body line is a real edit target, even when the
        // protected opener and terminator meet at its single visible caret.
        if let Some(code) = self.code_at(v).filter(|c| c.visible.is_empty()) {
            return Ok(code.body.start);
        }
        let (first, last) = self.edges(v)?;
        if first == last {
            return Ok(first);
        }
        let i = self.hidden.partition_point(|h| h.at < v);
        let j = self.editable_hidden_end(v);
        // Typing at an opening/closing boundary inherits the formatted run.
        if self.hidden[i..j].iter().all(|h| h.open) {
            Ok(last)
        } else if self.hidden[i..j].iter().all(|h| !h.open) {
            Ok(first)
        } else {
            Err(Refusal::Structural)
        }
    }

    pub fn source_selection(&self, a: usize, b: usize) -> Result<(usize, usize), Refusal> {
        if self.touches_embedded_object(a, b) {
            return Err(Refusal::Structural);
        }
        if a == b {
            let x = self.caret(a)?;
            return Ok((x, x));
        }
        let (lo, hi) = (a.min(b), a.max(b));
        let l = self.edges(lo)?.1;
        let r = self.edges(hi)?.0;
        Ok(if a < b { (l, r) } else { (r, l) })
    }
}
