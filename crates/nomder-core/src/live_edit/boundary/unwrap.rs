//! Backspace at the content start of a heading, quote, or list item (#120).
//! Nested list items outdent; top-level markers unwrap into a paragraph.
use super::{
    LineKind, Projection, Refusal, RootKind, Splice, StructuralChange, StructuralEdit, candidate,
    map_span,
};
use crate::live_edit::RawKind;
use std::collections::BTreeSet;
use std::ops::Range;

impl Projection {
    /// Collapsed Backspace at a structured content start: trim extra blanks,
    /// outdent a nested list item, or unwrap a heading/quote/list marker.
    pub(super) fn boundary_backspace(
        &self,
        raw: &str,
        selection: (usize, usize),
        at: usize,
    ) -> Result<Option<StructuralChange>, Refusal> {
        if selection.0 != selection.1 || selection.0 != at {
            return Ok(None);
        }
        // 1) Extra blank lines before this body → peel one (#117).
        if let Some(ch) = self.trim_before_body(raw, selection, at)? {
            return Ok(Some(ch));
        }
        // 2) Nested list item → outdent through the shared indentation planner.
        // Top-level peers still join/refuse via structural_edit; only the first
        // item of a list (no previous item body ending just above) unwraps.
        if let Some(i) = self.item_at(at) {
            let line = self.item_line(i).ok_or(Refusal::Stale)?;
            if line.body_start == at {
                if self.items[i].parent.is_some() {
                    self.require_current(raw)?;
                    return self.indent(raw, selection, true).map(Some);
                }
                let has_previous_peer = i > 0
                    && self
                        .item_body(i - 1)
                        .is_some_and(|prev| prev.end <= at);
                if !has_previous_peer {
                    return self.unwrap_list_item(raw, selection, i).map(Some);
                }
            }
        }
        // 3) Quote line content start.
        if let Some(line) = self
            .lines
            .iter()
            .find(|l| matches!(l.kind, LineKind::Quote) && l.body_start == at)
        {
            return self.unwrap_prefix_marker(raw, selection, line.prefix.clone()).map(Some);
        }
        // 4) ATX heading content start (concealed "# " / "## " / …).
        if let Some(h) = self.hidden.iter().find(|h| h.at == at && h.open) {
            let marker = raw.get(h.source.clone()).ok_or(Refusal::Stale)?;
            let hashes = marker.bytes().take_while(|&b| b == b'#').count();
            if hashes >= 1
                && hashes <= 6
                && marker.len() == hashes + 1
                && marker.as_bytes().get(hashes) == Some(&b' ')
                && self.roots.iter().any(|r| {
                    r.supported
                        && matches!(r.kind, RootKind::Other(RawKind::Syntax))
                        && r.source.start == h.source.start
                })
            {
                return self.unwrap_prefix_marker(raw, selection, h.source.clone()).map(Some);
            }
        }
        Ok(None)
    }

    fn trim_before_body(
        &self,
        raw: &str,
        selection: (usize, usize),
        at: usize,
    ) -> Result<Option<StructuralChange>, Refusal> {
        // Prefer item peers, then root peers — same discovery as structural_edit.
        for i in 0..self.items.len().saturating_sub(1) {
            let l = self.item_body(i).ok_or(Refusal::Stale)?;
            let r = self.item_body(i + 1).ok_or(Refusal::Stale)?;
            if r.start == at {
                return self.trim_extra_blank(
                    raw,
                    selection,
                    l.end..r.start,
                    super::Join::Items(i, i + 1),
                    StructuralEdit::Backspace,
                );
            }
        }
        for i in 0..self.roots.len().saturating_sub(1) {
            let l = self.body(raw, &self.roots[i]).ok_or(Refusal::Stale)?;
            let r = self.body(raw, &self.roots[i + 1]).ok_or(Refusal::Stale)?;
            if r.start == at {
                return self.trim_extra_blank(
                    raw,
                    selection,
                    l.end..r.start,
                    super::Join::Paragraphs(i, i + 1),
                    StructuralEdit::Backspace,
                );
            }
        }
        Ok(None)
    }

    fn unwrap_prefix_marker(
        &self,
        raw: &str,
        selection: (usize, usize),
        marker: Range<usize>,
    ) -> Result<StructuralChange, Refusal> {
        self.require_current(raw)?;
        if marker.is_empty() || raw.get(marker.clone()).is_none() {
            return Err(Refusal::Structural);
        }
        let edits = [Splice {
            source: marker.clone(),
            insert: String::new(),
        }];
        let want = candidate(raw, &edits)?;
        let next = self.reproject(&want)?;
        // Concealed markers do not change the disposable visible lens.
        if next.visible != self.visible {
            return Err(Refusal::Structural);
        }
        // The marker itself must disappear; every other hidden token survives.
        if self.hidden.iter().any(|h| h.source == marker)
            && next.hidden.iter().any(|h| {
                map_span(&edits, &marker).is_some_and(|m| h.source == m)
            })
        {
            return Err(Refusal::Structural);
        }
        for h in &self.hidden {
            if h.source == marker {
                continue;
            }
            if intersects_range(&h.source, &marker) {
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
        // Affected root(s) may change kind (heading/quote → paragraph); untouched
        // roots keep exact translated spans.
        let affected: BTreeSet<usize> = self
            .roots
            .iter()
            .enumerate()
            .filter(|(_, r)| r.source.start < marker.end && marker.start < r.source.end)
            .map(|(i, _)| i)
            .collect();
        if affected.is_empty() {
            return Err(Refusal::Structural);
        }
        for (i, old) in self.roots.iter().enumerate() {
            if affected.contains(&i) {
                continue;
            }
            let mapped = map_span(&edits, &old.source).ok_or(Refusal::Structural)?;
            if !next.roots.iter().any(|n| n.source == mapped && n.kind == old.kind && n.supported == old.supported)
            {
                return Err(Refusal::Structural);
            }
        }
        self.verify_code_regions(raw, &want, &next, &edits, None)?;
        self.verify_table_regions(raw, &want, &next, &edits, None)?;
        self.verify_image_regions(raw, &want, &next, &edits, None)?;
        self.verify_body_regions(raw, &want, &next, &edits)?;
        let after = next.caret(selection.0.min(selection.1))?;
        self.finish(raw, selection, want, next, (after, after))
    }

    fn unwrap_list_item(
        &self,
        raw: &str,
        selection: (usize, usize),
        index: usize,
    ) -> Result<StructuralChange, Refusal> {
        self.require_current(raw)?;
        let item = self.items.get(index).ok_or(Refusal::Stale)?;
        if item.parent.is_some() {
            return Err(Refusal::Structural);
        }
        // Children would be orphaned; only leaf top-level items unwrap.
        if self
            .items
            .iter()
            .any(|ch| ch.parent == Some(item.marker.start))
        {
            return Err(Refusal::Structural);
        }
        let marker = item.prefix.clone();
        self.unwrap_prefix_marker(raw, selection, marker)
    }
}

fn intersects_range(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}
