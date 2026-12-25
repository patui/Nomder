//! Explicit parser peer and paragraph joins; never authorize arbitrary hidden tokens.
use super::{
    Join, Projection, Refusal, RootKind, Run, Splice, StructuralChange, candidate, contains_caret,
    intersects, map_span, separator,
};
use std::{collections::BTreeSet, ops::Range};
impl Projection {
    pub(super) fn join(
        &self,
        raw: &str,
        original: (usize, usize),
        visible: Range<usize>,
        join: Join,
    ) -> Result<StructuralChange, Refusal> {
        let lo = self.edges(visible.start)?.1;
        let (mut hi, _) = self.edges(visible.end)?;
        let mut removed = BTreeSet::new();
        let roots: Range<usize>;
        match join {
            Join::Items(i, j) => {
                let Some(items) = self.items.get(i..=j) else {
                    return Err(Refusal::Stale);
                };
                let Some(first) = items.first() else {
                    return Err(Refusal::Structural);
                };
                let last = items.last().ok_or(Refusal::Structural)?;
                // All affected items must be compatible, contiguous leaves, in
                // the *same actual parser list*. Children may not be orphaned.
                if i >= j
                    || items.iter().any(|it| {
                        it.parent != first.parent
                            || it.list != first.list
                            || self
                                .items
                                .iter()
                                .any(|ch| ch.parent == Some(it.marker.start))
                    })
                {
                    return Err(Refusal::Structural);
                }
                let root = self.root_of_item(i).ok_or(Refusal::Structural)?;
                if self.root_of_item(j) != Some(root)
                    || self.roots[root].kind != RootKind::List
                    || !self.roots[root].supported
                {
                    return Err(Refusal::Structural);
                }
                for k in i..j {
                    // A join must not silently convert a completed task into an
                    // incomplete or plain item (or assign task semantics to prose).
                    if !self.compatible_peers(i, k + 1) {
                        return Err(Refusal::Structural);
                    }
                    let l = self.item_body(k).ok_or(Refusal::Stale)?;
                    let r = self.item_body(k + 1).ok_or(Refusal::Stale)?;
                    if !self.visible.get(l.end..r.start).is_some_and(|s| {
                        separator(s, 1)
                            || (original.0 != original.1
                                && s.contains('\n')
                                && s.chars().all(|c| matches!(c, ' ' | '\r' | '\n')))
                    }) || !self
                        .item_body(i)
                        .is_some_and(|b| contains_caret(&b, visible.start))
                        || !self
                            .item_body(j)
                            .is_some_and(|b| contains_caret(&b, visible.end))
                    {
                        return Err(Refusal::Structural);
                    }
                    removed.insert(self.items[k + 1].marker.start);
                }
                // Selecting/deleting a complete peer separator is explicit
                // authority for *that* following list prefix only; not any
                // adjacent inline/link opening mark at the same display edge.
                if self.item_body(j).is_some_and(|v| v.start == visible.end) {
                    hi = last.prefix.end;
                }
                roots = root..root + 1;
            }
            Join::Paragraphs(i, j) => {
                if i >= j {
                    return Err(Refusal::Structural);
                }
                let rs = self.roots.get(i..=j).ok_or(Refusal::Stale)?;
                if rs
                    .iter()
                    .any(|b| !b.supported || b.kind != RootKind::Paragraph)
                {
                    return Err(Refusal::Structural);
                }
                for k in i..j {
                    let l = self.body(raw, &self.roots[k]).ok_or(Refusal::Stale)?;
                    let r = self.body(raw, &self.roots[k + 1]).ok_or(Refusal::Stale)?;
                    if !self.visible.get(l.end..r.start).is_some_and(|s| {
                        separator(s, 2)
                            || (original.0 != original.1
                                && s.contains('\n')
                                && s.chars().all(|c| matches!(c, ' ' | '\r' | '\n')))
                    }) {
                        return Err(Refusal::Structural);
                    }
                }
                roots = i..j + 1;
            }
        }
        if lo >= hi {
            return Err(Refusal::Structural);
        }
        let e = Splice {
            source: lo..hi,
            insert: String::new(),
        };
        let edits = [e];
        let want = candidate(raw, &edits)?;
        let next = self.reproject(&want)?;
        let mut expected_view = self.visible.clone();
        expected_view.replace_range(visible.clone(), "");
        if next.visible != expected_view {
            return Err(Refusal::Structural);
        }

        // Every protected token outside the authorized following-item prefixes
        // survives with exact source spelling and exact translated byte position.
        let removed_prefixes: BTreeSet<_> = self
            .items
            .iter()
            .filter(|it| removed.contains(&it.marker.start))
            .map(|it| (it.prefix.start, it.prefix.end))
            .collect();
        let mut hidden = vec![];
        for h in &self.hidden {
            if removed_prefixes.contains(&(h.source.start, h.source.end)) {
                if !(lo <= h.source.start && h.source.end <= hi) {
                    return Err(Refusal::Structural);
                }
                continue;
            }
            if intersects(&h.source, &edits[0].source) {
                return Err(Refusal::Structural);
            }
            let source = map_span(&edits, &h.source).ok_or(Refusal::Structural)?;
            if raw.get(h.source.clone()) != want.get(source.clone()) {
                return Err(Refusal::Structural);
            }
            hidden.push((source, h.open));
        }
        if hidden
            != next
                .hidden
                .iter()
                .map(|h| (h.source.clone(), h.open))
                .collect::<Vec<_>>()
        {
            return Err(Refusal::Structural);
        }

        let mapped_vis = |p: usize| {
            if p <= visible.start {
                p
            } else if p >= visible.end {
                p - visible.len()
            } else {
                visible.start
            }
        };
        let mut raw_expected = self.raw_blocks.clone();
        for b in &mut raw_expected {
            if intersects(&b.range, &visible) {
                return Err(Refusal::Structural);
            }
            b.range = mapped_vis(b.range.start)..mapped_vis(b.range.end);
        }
        let styles: Vec<Run> = self
            .runs
            .iter()
            .filter_map(|r| {
                let range = mapped_vis(r.range.start)..mapped_vis(r.range.end);
                (!range.is_empty()).then_some(Run {
                    range,
                    style: r.style,
                })
            })
            .collect();
        if raw_expected != next.raw_blocks || styles != next.runs {
            return Err(Refusal::Structural);
        }
        self.verify_code_regions(raw, &want, &next, &edits, None)?;
        self.verify_table_regions(raw, &want, &next, &edits, None)?;
        self.verify_image_regions(raw,&want,&next,&edits,None)?;
        self.verify_body_regions(raw,&want,&next,&edits)?;
        self.verify_items(raw, &want, &next, &edits, &removed, &[], None)?;
        self.verify_roots(&want, &next, &edits, roots)?;
        let after = next.caret(visible.start)?;
        self.finish(raw, original, want, next, (after, after))
    }
}
