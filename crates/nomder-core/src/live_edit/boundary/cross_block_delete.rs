//! Contiguous cross-block selection deletion in Live Edit.
//!
//! A selection that spans more than one block (paragraph, heading, list,
//! quote), starting or ending anywhere inside the outer blocks, deletes the
//! exact selected visible text in one certified source transaction. Hidden
//! syntax is removed only when the content it owns is wholly selected:
//! structural line prefixes of fully selected lines, and paired inline
//! delimiters of fully selected runs. Embedded objects (code, tables, images,
//! math, diagrams, HTML, rules) keep their safety boundary unless the
//! selection covers them completely.
use super::{Projection, Refusal, RootKind, Splice, StructuralChange, candidate, valid_endpoint};
use crate::live_edit::RawKind;
use std::ops::Range;

impl Projection {
    pub(super) fn hidden_at(&self, at: usize) -> impl Iterator<Item = &crate::live_edit::Hidden> {
        let i = self.hidden.partition_point(|h| h.at < at);
        let j = self.hidden.partition_point(|h| h.at <= at);
        self.hidden[i..j].iter()
    }

    /// Visible end of the content owned by a structural prefix hidden at `at`.
    pub(super) fn structural_prefix_body_end(&self, raw: &str, at: usize, source: &Range<usize>) -> Option<usize> {
        if let Some(line) = self.lines.iter().find(|l| l.prefix == *source && l.body_start == at) {
            return Some(line.body_end);
        }
        // ATX heading marker.
        let marker = raw.get(source.clone())?;
        let hashes = marker.bytes().take_while(|&b| b == b'#').count();
        if (1..=6).contains(&hashes) && marker.len() == hashes + 1 && marker.as_bytes()[hashes] == b' ' {
            let root = self.roots.iter().find(|r| {
                r.source.start == source.start
                    && r.supported
                    && matches!(r.kind, RootKind::Other(RawKind::Syntax))
            })?;
            return self.body(raw, root).map(|b| b.end);
        }
        None
    }

    fn embedded_root(kind: RootKind) -> bool {
        matches!(
            kind,
            RootKind::Other(
                RawKind::Code
                    | RawKind::Table
                    | RawKind::Image
                    | RawKind::Math
                    | RawKind::Mermaid
                    | RawKind::Html
                    | RawKind::Rule
            )
        )
    }

    pub(super) fn delete_cross_block(
        &self,
        raw: &str,
        original: (usize, usize),
        range: Range<usize>,
        proposed: &str,
    ) -> Result<Option<StructuralChange>, Refusal> {
        let (a, b) = (range.start, range.end);
        // A single-row explicit selection qualifies only when it wholly
        // selects a heading's text (#148), so its ATX marker goes with it
        // instead of leaving an unrenderable "# " behind. List/quote rows keep
        // their prefix (their empty-item gestures are separate).
        let owns_row = || {
            original.0 != original.1
                && self.hidden_at(a).filter(|h| h.open).any(|h| {
                    !self.lines.iter().any(|l| l.prefix == h.source)
                        && self.structural_prefix_body_end(raw, a, &h.source).is_some_and(|end| b >= end)
                })
        };
        if a >= b || !(self.visible[a..b].contains('\n') || owns_row()) {
            return Ok(None);
        }
        // Only prose structure: paragraphs, headings, lists and quotes.
        let mut touched = 0;
        for root in &self.roots {
            let Some(body) = self.body(raw, root) else { continue };
            let overlaps = body.start < b && a < body.end.max(body.start + 1);
            if !overlaps {
                continue;
            }
            touched += 1;
            if !root.supported {
                return Ok(None);
            }
            if Self::embedded_root(root.kind) {
                // Fully covered embedded objects are deleted with their block;
                // a selection cutting into one stays refused.
                if !(a <= body.start && body.end <= b) {
                    return Ok(None);
                }
            }
        }
        if touched < 2 && touched != 1 {
            return Ok(None);
        }
        if self.raw_blocks.iter().any(|r| {
            r.range.start < b && a < r.range.end && !(a <= r.range.start && r.range.end <= b)
        }) {
            return Ok(None);
        }

        // Start boundary.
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
            if let Some(mark) = self.inline_marks.iter().find(|m| m.close == h.source) {
                if self.to_display(mark.open.end) >= a {
                    src_hi = src_hi.max(h.source.end);
                }
            }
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
        if next.visible != proposed {
            // A remaining list/quote item directly followed by joined text
            // becomes an unsupported lazy continuation shown as raw source.
            // Unwrap the surviving prefixes of that container into paragraphs.
            if let Some((w, n, extra)) = self.unwrap_lazy_join(raw, &want, proposed, src_lo, &edits)? {
                want = w;
                next = n;
                edits.extend(extra);
                edits.sort_unstable_by_key(|e| e.source.start);
            }
        }
        if next.visible != proposed {
            return Ok(None);
        }
        self.verify_code_regions(raw, &want, &next, &edits, None)?;
        self.verify_table_regions(raw, &want, &next, &edits, None)?;
        self.verify_image_regions(raw, &want, &next, &edits, None)?;
        self.verify_body_regions(raw, &want, &next, &edits)?;
        let after = next.caret(a.min(next.visible.len()))?;
        Ok(Some(self.finish(raw, original, want, next, (after, after))?))
    }

    /// Remove the (hidden) list/quote prefixes of the container that ends
    /// right before the deleted source, when the join turned it into raw text.
    pub(super) fn unwrap_lazy_join(
        &self,
        raw: &str,
        want: &str,
        proposed: &str,
        src_lo: usize,
        edits: &[Splice],
    ) -> Result<Option<(String, Projection, Vec<Splice>)>, Refusal> {
        // Map the deletion start back to original coordinates is unnecessary:
        // surviving prefixes before src_lo keep their offsets when all edits
        // start at or after src_lo.
        if edits.iter().any(|e| e.source.start < src_lo) {
            return Ok(None);
        }
        let Some(root_index) = self.roots.iter().rposition(|r| r.source.start < src_lo && src_lo <= r.source.end) else {
            return Ok(None);
        };
        let root = &self.roots[root_index];
        if !matches!(root.kind, RootKind::List | RootKind::Other(RawKind::Quote)) {
            return Ok(None);
        }
        // #110: only a selection that starts inside the container may unwrap
        // it; one starting on the blank row after it never selected any of it.
        let content_end = root.source.start
            + raw.get(root.source.clone()).ok_or(Refusal::Boundary)?.trim_end_matches(['\r', '\n']).len();
        if src_lo > content_end {
            return Ok(None);
        }
        let prefixes: Vec<Range<usize>> = self
            .lines
            .iter()
            .filter(|l| {
                root.source.start <= l.prefix.start
                    && l.prefix.end <= src_lo
                    && matches!(l.kind, crate::live_edit::LineKind::Bullet | crate::live_edit::LineKind::Numbered { .. } | crate::live_edit::LineKind::Task { .. } | crate::live_edit::LineKind::Quote)
            })
            .map(|l| l.prefix.clone())
            .collect();
        if prefixes.is_empty() {
            return Ok(None);
        }
        let extra: Vec<Splice> = prefixes
            .into_iter()
            .map(|source| Splice { source, insert: String::new() })
            .collect();
        let mut all: Vec<Splice> = extra
            .iter()
            .map(|e| Splice { source: e.source.clone(), insert: String::new() })
            .collect();
        for e in edits {
            all.push(Splice { source: e.source.clone(), insert: String::new() });
        }
        all.sort_unstable_by_key(|e| e.source.start);
        if all.windows(2).any(|w| w[1].source.start < w[0].source.end) {
            return Ok(None);
        }
        let w = candidate(raw, &all)?;
        let n = self.reproject(&w)?;
        let _ = want;
        if n.visible != proposed {
            return Ok(None);
        }
        Ok(Some((w, n, extra)))
    }
}
