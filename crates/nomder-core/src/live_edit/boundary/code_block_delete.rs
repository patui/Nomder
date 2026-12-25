//! Deleting an empty fenced code block in Live Edit (#145).
//!
//! A collapsed Backspace/Delete inside an empty fenced code block removes that
//! empty fence. Wholly selected code blocks (and every other block object) are
//! deleted by the unified object planner in `object_delete` (#148).
use super::{Projection, Refusal, Splice, StructuralChange, StructuralEdit, candidate};
use std::ops::Range;

impl Projection {
    /// Collapsed Backspace/Delete whose caret is inside an empty fenced code
    /// block removes that empty fence and keeps the surrounding blank rows.
    pub(super) fn delete_empty_code_block(
        &self,
        raw: &str,
        original: (usize, usize),
        range: Range<usize>,
        command: StructuralEdit,
    ) -> Result<Option<StructuralChange>, Refusal> {
        let (lo, hi) = (original.0.min(original.1), original.0.max(original.1));
        if lo != hi || !matches!(command, StructuralEdit::Backspace | StructuralEdit::Delete) {
            return Ok(None);
        }
        let Some(index) = self
            .code_blocks
            .iter()
            .position(|c| c.visible.is_empty() && c.visible.start == lo)
        else {
            return Ok(None);
        };
        // Only the plain adjacent gesture (or an empty range) removes the fence;
        // a word deletion that reaches further is not this gesture.
        let adjacent = range.is_empty()
            || (range.end == lo
                && self.visible[..lo].chars().next_back().is_some_and(|ch| ch == '\n')
                && range.start == lo - self.visible[..lo].chars().next_back().map_or(0, char::len_utf8)
                && command == StructuralEdit::Backspace)
            || (range.start == lo
                && self.visible[lo..].starts_with('\n')
                && range.end == lo + 1
                && command == StructuralEdit::Delete);
        let crlf_back = command == StructuralEdit::Backspace
            && range.end == lo
            && lo >= 2
            && &self.visible[range.start.min(lo)..lo] == "\r\n";
        let crlf_del = command == StructuralEdit::Delete
            && range.start == lo
            && self.visible[lo..].starts_with("\r\n")
            && range.end == lo + 2;
        if !(adjacent || crlf_back || crlf_del) {
            return Ok(None);
        }
        let code = &self.code_blocks[index];
        if !code.body.is_empty() {
            return Ok(None);
        }
        let edits = [Splice { source: code.root.clone(), insert: String::new() }];
        let want = candidate(raw, &edits)?;
        let next = self.reproject(&want)?;
        if next.visible != self.visible {
            return Ok(None);
        }
        self.verify_code_regions_after_removal(raw, &want, &next, &edits, &[index])?;
        self.verify_table_regions(raw, &want, &next, &edits, None)?;
        self.verify_image_regions(raw, &want, &next, &edits, None)?;
        self.verify_body_regions(raw, &want, &next, &edits)?;
        let after = next.caret(lo)?;
        Ok(Some(self.finish(raw, original, want, next, (after, after))?))
    }

    /// Like `verify_code_regions`, but the code blocks in `removed` are
    /// authorized to disappear: each must be wholly contained in deleted
    /// source, and every other code block must survive unchanged.
    fn verify_code_regions_after_removal(
        &self,
        raw: &str,
        want: &str,
        next: &Projection,
        edits: &[Splice],
        removed: &[usize],
    ) -> Result<(), Refusal> {
        let deleted = |r: &Range<usize>| {
            edits.iter().any(|e| e.insert.is_empty() && e.source.start <= r.start && r.end <= e.source.end)
        };
        for &i in removed {
            let c = self.code_blocks.get(i).ok_or(Refusal::Stale)?;
            if !deleted(&c.root) {
                return Err(Refusal::Structural);
            }
        }
        let survivors: Vec<_> = self
            .code_blocks
            .iter()
            .enumerate()
            .filter(|(i, _)| !removed.contains(i))
            .map(|(_, c)| c)
            .collect();
        if survivors.len() != next.code_blocks.len() {
            return Err(Refusal::Structural);
        }
        let edits_only_deletions = edits.iter().all(|e| e.insert.is_empty());
        if !edits_only_deletions {
            return Err(Refusal::Structural);
        }
        for (old, new) in survivors.iter().zip(&next.code_blocks) {
            let map = |r: &Range<usize>| -> Option<Range<usize>> {
                let shift = |p: usize, end: bool| -> Option<usize> {
                    let mut delta = 0;
                    for e in edits {
                        if e.source.end <= p || (end && e.source.end == p) {
                            delta += e.source.end - e.source.start;
                        } else if e.source.start < p {
                            return None;
                        }
                    }
                    Some(p - delta)
                };
                Some(shift(r.start, false)?..shift(r.end, true)?)
            };
            let body = map(&old.body).ok_or(Refusal::Structural)?;
            let opener = map(&old.opener).ok_or(Refusal::Structural)?;
            let closer = map(&old.closer).ok_or(Refusal::Structural)?;
            if opener != new.opener
                || closer != new.closer
                || body != new.body
                || old.language != new.language
                || raw.get(old.body.clone()) != want.get(new.body.clone())
                || raw.get(old.opener.clone()) != want.get(opener)
                || raw.get(old.closer.clone()) != want.get(closer)
            {
                return Err(Refusal::Structural);
            }
        }
        Ok(())
    }
}
