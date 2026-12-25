//! Selected sibling subtree movement using actual parser parent and marker width.
use super::{Projection, Refusal, RootKind, Splice, StructuralChange, candidate, map_span};
use crate::live_edit::MAX_SOURCE_BYTES;
use std::collections::BTreeSet;
impl Projection {
    pub(super) fn indent(
        &self,
        raw: &str,
        selection: (usize, usize),
        outdent: bool,
    ) -> Result<StructuralChange, Refusal> {
        let (a, b) = (selection.0.min(selection.1), selection.0.max(selection.1));
        let first = self.item_at(a).ok_or(Refusal::Structural)?;
        let last = self.item_at(b).ok_or(Refusal::Structural)?;
        let root = self.root_of_item(first).ok_or(Refusal::Structural)?;
        if self.root_of_item(last) != Some(root)
            || self.roots[root].kind != RootKind::List
            || !self.roots[root].supported
        {
            return Err(Refusal::Structural);
        }
        let selected: Vec<usize> = if a == b {
            vec![first]
        } else {
            (first..=last)
                .filter(|&i| self.item_body(i).is_some_and(|v| v.start < b && a <= v.end))
                .collect()
        };
        if selected.is_empty() {
            return Err(Refusal::Structural);
        }
        let selected_markers: BTreeSet<usize> = selected
            .iter()
            .map(|&i| self.items[i].marker.start)
            .collect();
        let parent_index = |at| {
            self.items
                .binary_search_by_key(&at, |i| i.marker.start)
                .ok()
        };
        let has_selected_ancestor = |i: usize| -> bool {
            let mut p = self.items[i].parent;
            while let Some(at) = p {
                if selected_markers.contains(&at) {
                    return true;
                }
                p = parent_index(at).and_then(|n| self.items[n].parent);
            }
            false
        };
        let roots: Vec<_> = selected
            .into_iter()
            .filter(|&i| !has_selected_ancestor(i))
            .collect();
        let first_idx = *roots.first().ok_or(Refusal::Structural)?;
        let owner = &self.items[first_idx];
        let current_indent = owner.marker.start - owner.prefix.start;
        if roots.iter().any(|&i| {
            self.items[i].parent != owner.parent
                || self.items[i].list != owner.list
                || self.items[i].marker.start - self.items[i].prefix.start != current_indent
        }) {
            return Err(Refusal::Structural);
        }
        let siblings: Vec<_> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, it)| it.parent == owner.parent && it.list == owner.list)
            .map(|(i, _)| i)
            .collect();
        let index = siblings
            .iter()
            .position(|&i| i == first_idx)
            .ok_or(Refusal::Stale)?;
        if siblings.get(index..index + roots.len()) != Some(roots.as_slice()) {
            return Err(Refusal::Structural);
        }
        let (target_indent, parent) = if outdent {
            let parent =
                parent_index(owner.parent.ok_or(Refusal::Structural)?).ok_or(Refusal::Stale)?;
            // Remaining children of the old parent may NOT be adopted by an
            // outdented sibling. The parser postcondition additionally checks
            // other nested lists in that parent, not just this container.
            if index + roots.len() != siblings.len() {
                return Err(Refusal::Structural);
            }
            let p = &self.items[parent];
            (p.marker.start - p.prefix.start, p.parent)
        } else {
            let prev = siblings
                .get(index.checked_sub(1).ok_or(Refusal::Structural)?)
                .ok_or(Refusal::Stale)?;
            let p = &self.items[*prev];
            (
                p.marker.start - p.prefix.start + p.content_width,
                Some(p.marker.start),
            )
        };
        let delta = target_indent as isize - current_indent as isize;
        if delta == 0 || (outdent && delta >= 0) || (!outdent && delta <= 0) {
            return Err(Refusal::Structural);
        }
        let moves: Vec<usize> = roots.iter().map(|&i| self.items[i].marker.start).collect();
        let moved: Vec<_> = self
            .items
            .iter()
            .filter(|it| {
                roots
                    .iter()
                    .any(|&i| self.items[i].extent.contains(&it.marker.start))
            })
            .collect();
        if moved.is_empty() {
            return Err(Refusal::Structural);
        }
        if delta > 0
            && (delta as usize)
                .checked_mul(moved.len())
                .and_then(|n| raw.len().checked_add(n))
                .is_none_or(|n| n > MAX_SOURCE_BYTES)
        {
            return Err(Refusal::Limit);
        }
        let mut edits = vec![];
        for it in &moved {
            let indent = it.prefix.start..it.marker.start;
            let content = raw.get(indent.clone()).ok_or(Refusal::Stale)?;
            if !content.bytes().all(|b| b == b' ') {
                return Err(Refusal::Structural);
            }
            let width = content
                .len()
                .checked_add_signed(delta)
                .ok_or(Refusal::Structural)?;
            edits.push(Splice {
                source: indent,
                insert: " ".repeat(width),
            });
        }
        let want = candidate(raw, &edits)?;
        let next = self.reproject(&want)?;
        if next.visible != self.visible
            || next.runs != self.runs
            || next.raw_blocks != self.raw_blocks
        {
            return Err(Refusal::Structural);
        }
        self.verify_code_regions(raw, &want, &next, &edits, None)?;
        self.verify_table_regions(raw, &want, &next, &edits, None)?;
        self.verify_image_regions(raw,&want,&next,&edits,None)?;
        self.verify_body_regions(raw,&want,&next,&edits)?;
        self.verify_items(raw, &want, &next, &edits, &BTreeSet::new(), &moves, parent)?;
        self.verify_roots(&want, &next, &edits, root..root + 1)?;
        // Compare every hidden token, excluding only the explicitly shifted
        // leading indent part of a moved item's prefix. The rest of that
        // marker has already been compared byte-for-byte above.
        let mut expected = vec![];
        for h in &self.hidden {
            let source = if let Some(it) = moved.iter().find(|i| i.prefix == h.source) {
                let indent = (it.marker.start - it.prefix.start)
                    .checked_add_signed(delta)
                    .ok_or(Refusal::Structural)?;
                let new_marker = map_span(&edits, &it.marker).ok_or(Refusal::Structural)?;
                new_marker
                    .start
                    .checked_sub(indent)
                    .ok_or(Refusal::Structural)?..new_marker.end
            } else {
                let s = map_span(&edits, &h.source).ok_or(Refusal::Structural)?;
                if raw.get(h.source.clone()) != want.get(s.clone()) {
                    return Err(Refusal::Structural);
                }
                s
            };
            expected.push((source, h.open));
        }
        if expected
            != next
                .hidden
                .iter()
                .map(|h| (h.source.clone(), h.open))
                .collect::<Vec<_>>()
        {
            return Err(Refusal::Structural);
        }
        let after = next.source_selection(selection.0, selection.1)?;
        self.finish(raw, selection, want, next, after)
    }
}
