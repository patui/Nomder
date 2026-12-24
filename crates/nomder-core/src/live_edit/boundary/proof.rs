//! Structural postconditions and the exact preimage/selection commit ticket.
use super::{
    BlockRoot, Projection, Refusal, RootKind, Splice, StructuralChange, map_pos, map_span,
    valid_endpoint,
};
use std::{collections::BTreeSet, ops::Range};
impl Projection {
    pub(super) fn finish(
        &self,
        raw: &str,
        selection: (usize, usize),
        candidate: String,
        next: Projection,
        after: (usize, usize),
    ) -> Result<StructuralChange, Refusal> {
        if candidate == raw
            || !valid_endpoint(&candidate, after.0)
            || !valid_endpoint(&candidate, after.1)
        {
            return Err(Refusal::Structural);
        }
        let before = self.source_selection(selection.0, selection.1)?;
        if !valid_endpoint(raw, before.0) || !valid_endpoint(raw, before.1) {
            return Err(Refusal::Boundary);
        }
        Ok(StructuralChange {
            expected: raw.to_owned(),
            source_before: before,
            candidate,
            source_after: after,
            next,
        })
    }

    // The affected parser root(s) must remain one complete root of the same
    // kind, or (plain paragraph removal only) be completely empty. Adjacent
    // untouched roots may not be silently consumed by the parser.
    pub(super) fn verify_roots(
        &self,
        want: &str,
        next: &Projection,
        edits: &[Splice],
        roots: Range<usize>,
    ) -> Result<(), Refusal> {
        let first = self.roots.get(roots.start).ok_or(Refusal::Stale)?;
        let last = self.roots.get(roots.end - 1).ok_or(Refusal::Stale)?;
        let whole = first.source.start..last.source.end;
        // A deletion may begin at the first root's start or end at its last
        // byte; the surviving outer span has both outer affinities.
        let merged = map_pos(edits, whole.start, false).ok_or(Refusal::Structural)?
            ..map_pos(edits, whole.end, true).ok_or(Refusal::Structural)?;
        let mut expected = vec![];
        for (i, r) in self.roots.iter().enumerate() {
            if i == roots.start {
                if first.kind != RootKind::Paragraph
                    || !want
                        .get(merged.clone())
                        .is_some_and(|v| v.trim().is_empty())
                {
                    expected.push(BlockRoot {
                        source: merged.clone(),
                        kind: first.kind,
                        supported: first.supported,
                    });
                }
            }
            if roots.contains(&i) {
                continue;
            }
            expected.push(BlockRoot {
                source: map_span(edits, &r.source).ok_or(Refusal::Structural)?,
                kind: r.kind,
                supported: r.supported,
            })
        }
        if expected != next.roots {
            return Err(Refusal::Structural);
        }
        Ok(())
    }

    // Compare parser identities by translated marker byte ranges, not text or
    // visual row ordinals. Only explicitly moved subtree roots may change parent.
    pub(super) fn verify_items(
        &self,
        raw: &str,
        want: &str,
        next: &Projection,
        edits: &[Splice],
        removed: &BTreeSet<usize>,
        moved_roots: &[usize],
        new_parent: Option<usize>,
    ) -> Result<(), Refusal> {
        if self.items.len().saturating_sub(removed.len()) != next.items.len() {
            return Err(Refusal::Structural);
        }
        let mut next_items = next.items.iter();
        for old in &self.items {
            if removed.contains(&old.marker.start) {
                continue;
            }
            let item = next_items.next().ok_or(Refusal::Structural)?;
            let marker = map_span(edits, &old.marker).ok_or(Refusal::Structural)?;
            let reparent = moved_roots.contains(&old.marker.start);
            let parent = if reparent { new_parent } else { old.parent };
            let parent = parent
                .map(|p| map_pos(edits, p, true).ok_or(Refusal::Structural))
                .transpose()?;
            if item.marker != marker
                || raw.get(old.marker.clone()) != want.get(marker)
                || item.parent != parent
                || item.content_width != old.content_width
            {
                return Err(Refusal::Structural);
            }
            if !reparent
                && item.list != map_pos(edits, old.list, true).ok_or(Refusal::Structural)?
            {
                return Err(Refusal::Structural);
            }
        }
        Ok(())
    }
}
