//! Remove one extra blank-line separator at a block boundary (#117).
//! Collapsed Backspace/Delete beside more than the ordinary Markdown separator
//! peels exactly one EOL; the final ordinary separator still joins via Join.
use super::{
    Join, Projection, Refusal, Splice, StructuralChange, StructuralEdit, candidate, map_span,
};
use std::ops::Range;

fn eol_unit(s: &str) -> Option<usize> {
    if s.starts_with("\r\n") {
        Some(2)
    } else if s.starts_with('\n') {
        Some(1)
    } else {
        None
    }
}

fn count_eols(s: &str) -> Option<usize> {
    let mut rest = s;
    let mut n = 0;
    while !rest.is_empty() {
        let Some(w) = eol_unit(rest) else {
            return None;
        };
        rest = &rest[w..];
        n += 1;
    }
    Some(n)
}

fn last_eol(s: &str) -> Option<Range<usize>> {
    let mut rest = s;
    let mut at = 0;
    let mut last = None;
    while !rest.is_empty() {
        let w = eol_unit(rest)?;
        last = Some(at..at + w);
        at += w;
        rest = &rest[w..];
    }
    last
}

impl Projection {
    /// When the gap between two peer bodies holds more than the ordinary
    /// separator, delete exactly one EOL from that gap. Never joins bodies and
    /// never touches markers.
    pub(super) fn trim_extra_blank(
        &self,
        raw: &str,
        selection: (usize, usize),
        visible_gap: Range<usize>,
        join: Join,
        command: StructuralEdit,
    ) -> Result<Option<StructuralChange>, Refusal> {
        if !matches!(command, StructuralEdit::Backspace | StructuralEdit::Delete) {
            return Ok(None);
        }
        if visible_gap.is_empty() || visible_gap.start > visible_gap.end {
            return Ok(None);
        }
        // Extra blank-line peeling is a block-root concern (#117). List peer
        // gaps keep the existing join/refusal rules (compatibility, markers).
        let min_eols = match join {
            Join::Items(_, _) => return Ok(None),
            Join::Paragraphs(_, _) => 2,
        };
        let gap_text = self
            .visible
            .get(visible_gap.clone())
            .ok_or(Refusal::Boundary)?;
        let Some(eols) = count_eols(gap_text) else {
            return Ok(None);
        };
        if eols <= min_eols {
            return Ok(None);
        }
        let lo = self.edges(visible_gap.start)?.1;
        let (hi, _) = self.edges(visible_gap.end)?;
        if lo >= hi {
            return Ok(None);
        }
        let source_gap = raw.get(lo..hi).ok_or(Refusal::Boundary)?;
        if count_eols(source_gap) != Some(eols) {
            return Err(Refusal::Structural);
        }
        // Peel the blank line adjacent to the following block. Removing the
        // first gap byte would eat the left root's own trailing EOL and break
        // parser root span mapping; the last extra EOL is the safe extra.
        let remove = last_eol(source_gap).ok_or(Refusal::Structural)?;
        let _ = command;
        let edits = [Splice {
            source: lo + remove.start..lo + remove.end,
            insert: String::new(),
        }];
        let want = candidate(raw, &edits)?;
        let next = self.reproject(&want)?;
        let mut expected_view = self.visible.clone();
        let remove_vis = last_eol(gap_text).ok_or(Refusal::Structural)?;
        let vis_start = visible_gap.start + remove_vis.start;
        let vis_end = visible_gap.start + remove_vis.end;
        expected_view.replace_range(vis_start..vis_end, "");
        if next.visible != expected_view {
            return Err(Refusal::Structural);
        }
        // Every root/item identity survives; only blank separator bytes move.
        if self.roots.len() != next.roots.len()
            || self.items.len() != next.items.len()
            || self.roots.iter().zip(&next.roots).any(|(a, b)| a.kind != b.kind || a.supported != b.supported)
        {
            return Err(Refusal::Structural);
        }
        for (old, new) in self.roots.iter().zip(&next.roots) {
            let mapped = map_span(&edits, &old.source).ok_or(Refusal::Structural)?;
            if mapped != new.source {
                return Err(Refusal::Structural);
            }
        }
        for h in &self.hidden {
            if intersects_range(&h.source, &edits[0].source) {
                return Err(Refusal::Structural);
            }
            let source = map_span(&edits, &h.source).ok_or(Refusal::Structural)?;
            if raw.get(h.source.clone()) != want.get(source.clone()) {
                return Err(Refusal::Structural);
            }
            if !next.hidden.iter().any(|n| n.source == source && n.open == h.open) {
                return Err(Refusal::Structural);
            }
        }
        self.verify_code_regions(raw, &want, &next, &edits, None)?;
        self.verify_table_regions(raw, &want, &next, &edits, None)?;
        self.verify_image_regions(raw, &want, &next, &edits, None)?;
        self.verify_body_regions(raw, &want, &next, &edits)?;
        let caret_vis = match command {
            StructuralEdit::Backspace => visible_gap.end - remove_vis.len(),
            StructuralEdit::Delete => visible_gap.start,
            _ => visible_gap.start,
        };
        let after = next.caret(caret_vis)?;
        Ok(Some(self.finish(raw, selection, want, next, (after, after))?))
    }
}

fn intersects_range(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}
