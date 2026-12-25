//! Deleting wholly selected fenced code blocks in Live Edit (#145).
//!
//! A selection that covers the complete visible body of one or more fenced
//! code blocks removes each covered fence (opener, body and closer) together
//! with the rest of the selected visible text, in one certified source
//! transaction. A collapsed Backspace/Delete inside an empty fenced code block
//! removes that empty fence. Selections that cut into a code block without
//! covering its whole body are left to the existing paths (partial body edits
//! stay body edits; partial crossings stay refused).
use super::{Projection, Refusal, Splice, StructuralChange, StructuralEdit, candidate, valid_endpoint};
use crate::live_edit::RawKind;
use std::ops::Range;

impl Projection {
    fn covered_codes(&self, a: usize, b: usize) -> Option<Vec<usize>> {
        let mut covered = Vec::new();
        for (i, c) in self.code_blocks.iter().enumerate() {
            let (s, e) = (c.visible.start, c.visible.end);
            let intersects = if s == e { a <= s && s <= b } else { s < b && a < e };
            if !intersects {
                continue;
            }
            if a <= s && e <= b {
                covered.push(i);
            } else {
                return None;
            }
        }
        Some(covered)
    }

    pub(super) fn delete_covered_code_blocks(
        &self,
        raw: &str,
        original: (usize, usize),
        range: Range<usize>,
        proposed: &str,
    ) -> Result<Option<StructuralChange>, Refusal> {
        let (a, b) = (range.start, range.end);
        if a >= b {
            return Ok(None);
        }
        let Some(covered) = self.covered_codes(a, b) else { return Ok(None) };
        if covered.is_empty() {
            return Ok(None);
        }
        // Other embedded objects keep their existing safety boundary unless
        // the selection covers them completely.
        for root in &self.roots {
            let Some(body) = self.body(raw, root) else { continue };
            let overlaps = body.start < b && a < body.end.max(body.start + 1);
            if !overlaps {
                continue;
            }
            if !root.supported {
                return Ok(None);
            }
            if matches!(
                root.kind,
                super::RootKind::Other(
                    RawKind::Table | RawKind::Image | RawKind::Math | RawKind::Mermaid | RawKind::Html | RawKind::Rule
                )
            ) && !(a <= body.start && body.end <= b)
            {
                return Ok(None);
            }
        }

        // Start boundary (same rules as contiguous cross-block deletion).
        let (_, edge_hi) = self.edges(a)?;
        let mut src_lo = edge_hi;
        for h in self.hidden_at(a).filter(|h| h.open) {
            let owned_end = if let Some(mark) = self.inline_marks.iter().find(|m| m.open == h.source) {
                Some(self.to_display(mark.close.start))
            } else {
                self.structural_prefix_body_end(raw, a, &h.source)
            };
            if owned_end.is_some_and(|end| b >= end) {
                src_lo = src_lo.min(h.source.start);
            }
        }
        // End boundary.
        let (end_lo, _) = self.edges(b)?;
        let mut src_hi = end_lo;
        for h in self.hidden_at(b).filter(|h| !h.open) {
            if let Some(mark) = self.inline_marks.iter().find(|m| m.close == h.source)
                && self.to_display(mark.open.end) >= a
            {
                src_hi = src_hi.max(h.source.end);
            }
        }
        // Hidden fences of wholly covered code blocks go with their body.
        for &i in &covered {
            let c = &self.code_blocks[i];
            src_lo = src_lo.min(c.root.start);
            src_hi = src_hi.max(c.root.end);
        }
        if src_lo >= src_hi || !valid_endpoint(raw, src_lo) || !valid_endpoint(raw, src_hi) {
            return Ok(None);
        }
        let mut kept: Vec<Range<usize>> = self
            .inline_marks
            .iter()
            .filter(|m| {
                m.open.end <= src_lo
                    && src_lo <= m.close.start
                    && m.close.end <= src_hi
                    && self.to_display(m.open.end) < a
            })
            .map(|m| m.close.clone())
            .collect();
        kept.sort_unstable_by_key(|r| (r.start, r.end));
        kept.dedup();
        let mut edits = Vec::new();
        let mut cursor = src_lo;
        for k in kept {
            if k.start < cursor {
                return Ok(None);
            }
            if cursor < k.start {
                edits.push(Splice { source: cursor..k.start, insert: String::new() });
            }
            cursor = k.end;
        }
        if cursor < src_hi {
            edits.push(Splice { source: cursor..src_hi, insert: String::new() });
        }
        if edits.is_empty() {
            return Ok(None);
        }
        let mut want = candidate(raw, &edits)?;
        let mut next = self.reproject(&want)?;
        if next.visible != proposed
            && let Some((w, n, extra)) = self.unwrap_lazy_join(raw, &want, proposed, src_lo, &edits)?
        {
            want = w;
            next = n;
            edits.extend(extra);
            edits.sort_unstable_by_key(|e| e.source.start);
        }
        if next.visible != proposed {
            return Ok(None);
        }
        self.verify_code_regions_after_removal(raw, &want, &next, &edits, &covered)?;
        self.verify_table_regions(raw, &want, &next, &edits, None)?;
        self.verify_image_regions(raw, &want, &next, &edits, None)?;
        self.verify_body_regions(raw, &want, &next, &edits)?;
        let after = next.caret(a.min(next.visible.len()))?;
        Ok(Some(self.finish(raw, original, want, next, (after, after))?))
    }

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
