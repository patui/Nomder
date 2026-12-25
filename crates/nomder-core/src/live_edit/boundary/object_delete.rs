//! Unified whole-object deletion for Live Edit (#148).
//!
//! Every block that the native lens renders as a protected object -- fenced
//! and indented code, tables, images, display math, diagrams, HTML blocks and
//! thematic breaks -- is described by one [`BlockObject`]: its complete source
//! root and its visible extent (zero-width for anchored widgets). One planner
//! handles all of them instead of a special case per widget:
//!
//! * a selection that fully covers one or more objects (alone, together with
//!   surrounding blank rows, or together with adjacent prose) deletes them with
//!   the rest of the selected visible text in one source transaction;
//! * a collapsed Backspace/Delete on an anchored widget row, Backspace right
//!   after it, or Delete right before it deletes that widget.
//!
//! A selection that cuts into an object without covering it stays refused.
//! Every candidate is proven by reprojection: the next visible text equals the
//! requested visible deletion exactly, only empty splices are used, and every
//! surviving object and untouched root keeps its exact source bytes at its
//! translated position (no lazy merge, re-parse or verbatim fallback).
use super::{Projection, Refusal, Splice, StructuralChange, StructuralEdit, candidate, valid_endpoint};
use crate::live_edit::{LineKind, RawKind, RootKind};
use std::ops::Range;

/// Domain classification for diagnostics and proofs, not user-facing text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectKind {
    Code,
    IndentedCode,
    Table,
    Image,
    Math,
    Diagram,
    Rule,
    Html,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::live_edit) struct BlockObject {
    pub(in crate::live_edit) kind: ObjectKind,
    /// Complete source token/root of the object (no trailing EOL needed).
    pub(in crate::live_edit) source: Range<usize>,
    /// Visible extent; empty for an anchored widget row.
    pub(in crate::live_edit) display: Range<usize>,
}

fn union(a: &Range<usize>, b: &Range<usize>) -> Range<usize> {
    a.start.min(b.start)..a.end.max(b.end)
}

fn eol_after(raw: &str, at: usize) -> usize {
    let tail = raw.get(at..).unwrap_or("");
    if tail.starts_with("\r\n") {
        2
    } else if tail.starts_with('\n') {
        1
    } else {
        0
    }
}

fn eol_before(raw: &str, at: usize) -> usize {
    let head = raw.get(..at).unwrap_or("");
    if head.ends_with("\r\n") {
        2
    } else if head.ends_with('\n') {
        1
    } else {
        0
    }
}

impl Projection {
    /// The single inventory of deletable Live Edit block objects.
    pub(in crate::live_edit) fn block_objects(&self) -> Vec<BlockObject> {
        let mut out = Vec::new();
        for c in &self.code_blocks {
            out.push(BlockObject { kind: ObjectKind::Code, source: c.root.clone(), display: c.visible.clone() });
        }
        for t in &self.tables {
            out.push(BlockObject { kind: ObjectKind::Table, source: union(&t.source, &t.hidden), display: t.anchor..t.anchor });
        }
        for i in &self.images {
            out.push(BlockObject { kind: ObjectKind::Image, source: union(&i.source, &i.hidden), display: i.anchor..i.anchor });
        }
        for m in &self.math_objects {
            out.push(BlockObject { kind: ObjectKind::Math, source: union(&m.source, &m.hidden), display: m.anchor..m.anchor });
        }
        for d in &self.diagram_objects {
            out.push(BlockObject { kind: ObjectKind::Diagram, source: union(&d.source, &d.hidden), display: d.anchor..d.anchor });
        }
        for l in &self.lines {
            if l.kind == LineKind::Rule {
                out.push(BlockObject { kind: ObjectKind::Rule, source: l.prefix.clone(), display: l.body_start..l.body_start });
            }
        }
        for r in &self.raw_blocks {
            let kind = match r.kind {
                RawKind::Html => ObjectKind::Html,
                RawKind::Code => ObjectKind::IndentedCode,
                _ => continue,
            };
            let (Ok((_, s)), Ok((e, _))) = (self.edges(r.range.start), self.edges(r.range.end)) else { continue };
            if s <= e {
                out.push(BlockObject { kind, source: s..e, display: r.range.clone() });
            }
        }
        out
    }

    /// Number of deletable block objects in this lens (diagnostics only:
    /// a count, never content, kinds' text or positions).
    pub fn block_object_count(&self) -> usize {
        self.block_objects().len()
    }

    /// Whether a native range touches any anchored widget row (table, image,
    /// math, diagram or thematic break) whose Markdown is not visible text.
    pub fn touches_widget_row(&self, a: usize, b: usize) -> bool {
        let (lo, hi) = (a.min(b), a.max(b));
        self.block_objects()
            .iter()
            .any(|o| o.display.is_empty() && !matches!(o.kind, ObjectKind::Code) && lo <= o.display.start && o.display.start <= hi)
    }

    fn anchored_object_at(&self, v: usize) -> bool {
        self.tables.iter().any(|t| t.anchor == v)
            || self.images.iter().any(|i| i.anchor == v)
            || self.math_objects.iter().any(|m| m.anchor == v)
            || self.diagram_objects.iter().any(|d| d.anchor == v)
    }

    /// Canonical source selection for a native selection that touches an
    /// anchored widget. Ordinary selections keep `source_selection`. An end
    /// on a widget anchor includes the widget's hidden source, so the stored
    /// Undo selection spans what the user selected.
    pub fn object_selection(&self, a: usize, b: usize) -> Result<(usize, usize), Refusal> {
        if let Ok(s) = self.source_selection(a, b) {
            return Ok(s);
        }
        if !self.touches_embedded_object(a, b) {
            return Err(Refusal::Structural);
        }
        if a == b {
            if !self.anchored_object_at(a) {
                return Err(Refusal::Structural);
            }
            let x = self.edges(a)?.0;
            return Ok((x, x));
        }
        let (lo, hi) = (a.min(b), a.max(b));
        let l = if self.anchored_object_at(lo) { self.edges(lo)?.0 } else { self.edges(lo)?.1 };
        let r = if self.anchored_object_at(hi) { self.edges(hi)?.1 } else { self.edges(hi)?.0 };
        if l > r {
            return Err(Refusal::Structural);
        }
        Ok(if a < b { (l, r) } else { (r, l) })
    }

    /// `Some(true)` covered, `Some(false)` untouched, `None` cut into.
    fn object_coverage(&self, o: &BlockObject, a: usize, b: usize, reach: bool) -> Option<bool> {
        let (s, e) = (o.display.start, o.display.end);
        if s < e {
            return if e <= a || b <= s {
                Some(false)
            } else if a <= s && e <= b {
                Some(true)
            } else {
                None
            };
        }
        if a >= b || s < a || s > b {
            return Some(false);
        }
        if s < b {
            return Some(true);
        }
        // A selection ending exactly at a widget row: only blank-row
        // separators before it do not select the widget itself.
        let only_breaks = self.visible[a..b].bytes().all(|c| c == b'\n' || c == b'\r');
        Some(reach || s == self.visible.len() || !only_breaks)
    }

    /// #148: a non-empty selection that fully covers at least one block
    /// object. With `reach`, a selection of blank separator rows that ends on
    /// a widget row also selects that widget: removing only the separator
    /// would merge two blocks, which is never a valid Markdown edit, so this
    /// is tried only after the ordinary interpretation was refused. Returns `Ok(None)` when no object is covered (other planners
    /// own the range) or when an object is only partially selected.
    pub(super) fn delete_covered_objects(
        &self,
        raw: &str,
        original: (usize, usize),
        source_before: (usize, usize),
        range: Range<usize>,
        reach: bool,
    ) -> Result<Option<StructuralChange>, Refusal> {
        let (a, b) = (range.start, range.end);
        if a >= b {
            return Ok(None);
        }
        let mut covered = Vec::new();
        for o in self.block_objects() {
            match self.object_coverage(&o, a, b, reach) {
                None => return Ok(None),
                Some(true) => covered.push(o),
                Some(false) => {}
            }
        }
        if covered.is_empty() {
            return Ok(None);
        }
        let _ = original;
        if let Some(ch) = self.delete_objects_in(raw, source_before, a..b, a, &covered)? {
            return Ok(Some(ch));
        }
        // A widget reached at the selection end owns its own row: deleting it
        // deletes that row's break too (no empty row is left behind).
        if covered.iter().any(|o| o.display.is_empty() && o.display.start == b) {
            let tail = &self.visible[b..];
            let nl = if tail.starts_with("\r\n") { 2 } else if tail.starts_with('\n') { 1 } else { 0 };
            if nl > 0 {
                return self.delete_objects_in(raw, source_before, a..b + nl, a, &covered);
            }
        }
        Ok(None)
    }

    /// #148: collapsed Backspace/Delete on an anchored widget row (table,
    /// image, math, diagram, thematic break), Backspace on the row right after
    /// it, or Delete at the end of the row right before it, deletes the widget
    /// and its row. Word deletions reaching further are not this gesture.
    pub(super) fn delete_adjacent_object(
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
        if !(removed.is_empty() || removed == "\n" || removed == "\r\n") {
            return Ok(None);
        }
        let anchored: Vec<BlockObject> = self
            .block_objects()
            .into_iter()
            .filter(|o| o.display.is_empty() && !matches!(o.kind, ObjectKind::Code))
            .collect();
        let pick = |at: usize| anchored.iter().find(|o| o.display.start == at);
        // The widget row holding the caret wins; then the widget the gesture
        // points at (Backspace: the row above; Delete: the row below).
        let target = pick(lo).or_else(|| match command {
            StructuralEdit::Backspace if range.end == lo && !removed.is_empty() => pick(range.start),
            StructuralEdit::Delete if range.start == lo && !removed.is_empty() => pick(range.end),
            _ => None,
        });
        let Some(target) = target.cloned() else { return Ok(None) };
        let at = target.display.start;
        let after = &self.visible[at..];
        let row = if after.starts_with("\r\n") {
            at..at + 2
        } else if after.starts_with('\n') {
            at..at + 1
        } else if self.visible[..at].ends_with("\r\n") {
            at - 2..at
        } else if self.visible[..at].ends_with('\n') {
            at - 1..at
        } else {
            at..at
        };
        // The caret stays where it was when the deleted row lies after it.
        let caret = lo.min(row.start);
        self.delete_objects_in(raw, source_before, row, caret, &[target])
    }

    fn delete_objects_in(
        &self,
        raw: &str,
        source_before: (usize, usize),
        range: Range<usize>,
        caret: usize,
        covered: &[BlockObject],
    ) -> Result<Option<StructuralChange>, Refusal> {
        let (a, b) = (range.start, range.end);
        if caret > a {
            return Err(Refusal::Boundary);
        }
        let mut proposed = self.visible.clone();
        proposed.replace_range(range.clone(), "");
        // Unsupported (verbatim) roots keep their existing safety boundary.
        for root in &self.roots {
            let Some(body) = self.body(raw, root) else { continue };
            let overlaps = body.start < b.max(a + 1) && a < body.end.max(body.start + 1);
            if !root.supported && overlaps && !(a <= body.start && body.end <= b) {
                return Ok(None);
            }
        }
        // Start boundary: hidden prefixes/openers whose owned content is wholly
        // selected go with it (same ownership rule as cross-block deletion).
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
        let (end_lo, _) = self.edges(b)?;
        let mut src_hi = end_lo.max(src_lo);
        for h in self.hidden_at(b).filter(|h| !h.open) {
            if let Some(mark) = self.inline_marks.iter().find(|m| m.close == h.source)
                && self.to_display(mark.open.end) >= a
            {
                src_hi = src_hi.max(h.source.end);
            }
        }
        for o in covered {
            src_lo = src_lo.min(o.source.start);
            src_hi = src_hi.max(o.source.end);
        }
        // Each variant only moves an outer edge of the empty splice over one
        // existing line break; the reprojection proof decides which (if any)
        // is exact.
        let (pre, post) = (eol_before(raw, src_lo), eol_after(raw, src_hi));
        let (lead, trail) = (eol_after(raw, src_lo), eol_before(raw, src_hi));
        let mut variants = vec![(src_lo, src_hi)];
        for (dl, dh) in [(0isize, post as isize), (-(pre as isize), 0), (-(pre as isize), post as isize), (lead as isize, 0), (0, -(trail as isize))] {
            if (dl, dh) == (0, 0) {
                continue;
            }
            let (Some(lo), Some(hi)) = (src_lo.checked_add_signed(dl), src_hi.checked_add_signed(dh)) else { continue };
            if !variants.contains(&(lo, hi)) {
                variants.push((lo, hi));
            }
        }
        // Markdown needs one blank separator between two blocks; when the
        // selection removes the separators on both sides of a widget, one
        // separator row survives at the caret instead of merging blocks.
        let mut targets = vec![proposed.clone()];
        if self.visible[a..b].contains('\n') {
            let mut kept = proposed.clone();
            kept.insert(a, '\n');
            targets.push(kept);
        }
        for target in &targets {
            for &(lo, hi) in &variants {
                if lo >= hi || !valid_endpoint(raw, lo) || !valid_endpoint(raw, hi) {
                    continue;
                }
                let Some(mut edits) = self.deletion_edits(lo, hi, a) else { continue };
                let Ok(mut want) = candidate(raw, &edits) else { continue };
                let Ok(mut next) = self.reproject(&want) else { continue };
                if next.visible != *target
                    && let Ok(Some((w, n, extra))) = self.unwrap_lazy_join(raw, &want, target, lo, &edits)
                {
                    want = w;
                    next = n;
                    edits.extend(extra);
                    edits.sort_unstable_by_key(|e| e.source.start);
                }
                if next.visible != *target || want == raw || self.verify_object_removal(raw, &want, &next, &edits).is_err() {
                    continue;
                }
                let Some(after) = Self::landing(&next, caret) else { continue };
                if !valid_endpoint(&want, after) {
                    continue;
                }
                return Ok(Some(StructuralChange {
                    expected: raw.to_owned(),
                    source_before,
                    candidate: want,
                    source_after: (after, after),
                    next,
                }));
            }
        }
        Ok(None)
    }

    /// Empty splices over [lo, hi), keeping the closing delimiters of inline
    /// marks whose opener survives before the selection.
    fn deletion_edits(&self, lo: usize, hi: usize, a: usize) -> Option<Vec<Splice>> {
        let mut kept: Vec<Range<usize>> = self
            .inline_marks
            .iter()
            .filter(|m| m.open.end <= lo && lo <= m.close.start && m.close.end <= hi && self.to_display(m.open.end) < a)
            .map(|m| m.close.clone())
            .collect();
        kept.sort_unstable_by_key(|r| (r.start, r.end));
        kept.dedup();
        let mut edits = Vec::new();
        let mut cursor = lo;
        for k in kept {
            if k.start < cursor {
                return None;
            }
            if cursor < k.start {
                edits.push(Splice { source: cursor..k.start, insert: String::new() });
            }
            cursor = k.end;
        }
        if cursor < hi {
            edits.push(Splice { source: cursor..hi, insert: String::new() });
        }
        (!edits.is_empty()).then_some(edits)
    }

    /// A caret that is a real, mapped edit position in `next`; never a widget
    /// anchor (which no plain caret may address).
    fn landing(next: &Projection, v: usize) -> Option<usize> {
        let ok = |p: usize| {
            next.caret(p).ok().filter(|&x| next.source_selection(p, p).ok() == Some((x, x)) && next.to_display(x) == p)
        };
        let v = v.min(next.visible.len());
        ok(v).or_else(|| (v > 0).then(|| ok(v - 1)).flatten()).or_else(|| ok(v + 1).filter(|_| v < next.visible.len()))
    }

    /// Proof for a deletion that may remove whole objects: only empty splices;
    /// every object is either wholly inside a splice or wholly outside every
    /// splice with identical bytes at its translated position; untouched roots
    /// survive with the same kind, support and translated source; embedded
    /// roots are never partially cut; no new object or verbatim root appears.
    pub(super) fn verify_object_removal(&self, raw: &str, want: &str, next: &Projection, edits: &[Splice]) -> Result<(), Refusal> {
        if edits.iter().any(|e| !e.insert.is_empty() || e.source.is_empty())
            || edits.windows(2).any(|w| w[1].source.start < w[0].source.end)
        {
            return Err(Refusal::Structural);
        }
        let inside = |r: &Range<usize>| edits.iter().any(|e| e.source.start <= r.start && r.end <= e.source.end);
        let clear = |r: &Range<usize>| edits.iter().all(|e| r.end <= e.source.start || e.source.end <= r.start);
        let shift = |r: &Range<usize>| {
            let d: usize = edits.iter().filter(|e| e.source.end <= r.start).map(|e| e.source.len()).sum();
            r.start - d..r.end - d
        };
        let mut expect = Vec::new();
        for o in self.block_objects() {
            if inside(&o.source) {
                continue;
            }
            if !clear(&o.source) {
                return Err(Refusal::Structural);
            }
            expect.push((o.kind, shift(&o.source), raw.get(o.source.clone()).ok_or(Refusal::Boundary)?));
        }
        let got = next.block_objects();
        if got.len() != expect.len() {
            return Err(Refusal::Structural);
        }
        for (n, (kind, src, bytes)) in got.iter().zip(&expect) {
            if n.kind != *kind || n.source != *src || want.get(n.source.clone()) != Some(*bytes) {
                return Err(Refusal::Structural);
            }
        }
        let embedded = |k: RootKind| {
            matches!(
                k,
                RootKind::Other(
                    RawKind::Code | RawKind::Table | RawKind::Image | RawKind::Math | RawKind::Mermaid | RawKind::Html | RawKind::Rule
                )
            )
        };
        let mut unsupported = 0;
        for r in &self.roots {
            if inside(&r.source) {
                continue;
            }
            if clear(&r.source) {
                let mapped = shift(&r.source);
                // A parser root may (re)claim trailing blank lines depending
                // on what follows it; its content bytes may not change.
                let trim = |s: &str| s.trim_end_matches(['\r', '\n', ' ', '\t']).len();
                let old = raw.get(r.source.clone()).ok_or(Refusal::Boundary)?;
                let same = |n: &crate::live_edit::BlockRoot| {
                    n.kind == r.kind
                        && n.supported == r.supported
                        && n.source.start == mapped.start
                        && want.get(n.source.clone()).is_some_and(|s| trim(s) == trim(old) && s[..trim(s)] == old[..trim(old)])
                };
                if !next.roots.iter().any(same) {
                    return Err(Refusal::Structural);
                }
                unsupported += usize::from(!r.supported);
            } else if embedded(r.kind) || !r.supported {
                return Err(Refusal::Structural);
            }
        }
        if next.roots.iter().filter(|n| !n.supported).count() != unsupported {
            return Err(Refusal::Structural);
        }
        Ok(())
    }
}
