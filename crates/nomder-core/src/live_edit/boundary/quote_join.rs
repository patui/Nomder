//! Joining two physical rows of one blockquote paragraph in Live Edit (#148).
//!
//! A collapsed Backspace at the start of a quoted row, or Delete at the end of
//! the previous quoted row, removes exactly that row break and the following
//! row's hidden `>` prefix (same spelling, same parser root). Nothing else in
//! the source changes, and the reprojection must show exactly the requested
//! visible deletion with the quote root kept.
use super::{Projection, Refusal, Splice, StructuralChange, StructuralEdit, candidate, valid_endpoint};
use crate::live_edit::{LineKind, RawKind, RootKind};
use std::ops::Range;

impl Projection {
    pub(super) fn delete_quote_join(
        &self,
        raw: &str,
        original: (usize, usize),
        source_before: (usize, usize),
        range: Range<usize>,
        command: StructuralEdit,
    ) -> Result<Option<StructuralChange>, Refusal> {
        let (lo, hi) = (original.0.min(original.1), original.0.max(original.1));
        if lo != hi || !matches!(command, StructuralEdit::Backspace | StructuralEdit::Delete) {
            return Ok(None);
        }
        let removed = &self.visible[range.clone()];
        if removed != "\n" && removed != "\r\n" {
            return Ok(None);
        }
        // Nested quotes carry one structural line per level; the row break and
        // every `>` prefix of the following row (all of them hidden) go.
        let firsts: Vec<_> = self.lines.iter().filter(|l| l.kind == LineKind::Quote && l.body_end == range.start).collect();
        let seconds: Vec<_> = self.lines.iter().filter(|l| l.kind == LineKind::Quote && l.body_start == range.end).collect();
        let (Some(first), Some(second)) = (firsts.iter().max_by_key(|l| l.level), seconds.iter().max_by_key(|l| l.level)) else {
            return Ok(None);
        };
        let prefix_start = seconds.iter().map(|l| l.prefix.start).min().unwrap_or(second.prefix.start);
        let prefix_end = seconds.iter().map(|l| l.prefix.end).max().unwrap_or(second.prefix.end);
        let spelling = |ls: &[&crate::live_edit::StructuralLine]| -> Option<String> {
            let lo = ls.iter().map(|l| l.prefix.start).min()?;
            let hi = ls.iter().map(|l| l.prefix.end).max()?;
            raw.get(lo..hi).map(str::to_owned)
        };
        if first.level != second.level || firsts.len() != seconds.len() || spelling(&firsts) != spelling(&seconds) {
            return Ok(None);
        }
        let Some(root) = self.roots.iter().find(|r| {
            r.source.start <= first.prefix.start && prefix_end <= r.source.end
        }) else {
            return Ok(None);
        };
        if !root.supported || root.kind != RootKind::Other(RawKind::Quote) {
            return Ok(None);
        }
        // Keep any closing delimiter that ends the first row; the edit starts
        // at the row break itself.
        let start = self.edges(range.start)?.1;
        let end = prefix_end;
        if start >= end || prefix_start < start || !valid_endpoint(raw, start) || !valid_endpoint(raw, end)
            || !raw[start..prefix_start].chars().all(|c| matches!(c, '\r' | '\n'))
        {
            return Ok(None);
        }
        let edits = [Splice { source: start..end, insert: String::new() }];
        let want = candidate(raw, &edits)?;
        let next = self.reproject(&want)?;
        let mut proposed = self.visible.clone();
        proposed.replace_range(range.clone(), "");
        if next.visible != proposed
            || self.verify_object_removal(raw, &want, &next, &edits).is_err()
            || !next.roots.iter().any(|r| r.source.start == root.source.start && r.kind == root.kind && r.supported)
            || next.to_display(start) != range.start
        {
            return Ok(None);
        }
        Ok(Some(StructuralChange {
            expected: raw.to_owned(),
            source_before,
            candidate: want,
            source_after: (start, start),
            next,
        }))
    }
}
