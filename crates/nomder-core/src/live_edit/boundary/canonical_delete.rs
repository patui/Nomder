//! #110 (2026-12-30): canonical span deletion, the structural last planner.
//!
//! Every other deletion planner recognizes one selection *shape*. This one
//! derives the canonical source edit for any prose selection from the
//! projection's own ownership certificates, then proves it by reprojection:
//!
//! * visible bytes inside the selection are removed;
//! * a paired inline delimiter (bold, italic, strike, code, link) is removed
//!   only when the whole run it owns is selected, otherwise it is kept, so a
//!   selection may start or end anywhere inside or at the edge of a run;
//! * a structural row prefix (list, task, quote, heading) is removed only when
//!   its row is joined into an earlier row or the selection removes its whole
//!   rows; whole-row selections ending at a row start keep the following
//!   row's own block kind;
//! * any other concealed byte (an escape) goes with the character it owns.
//!
//! It runs before the older cross-block planner so a list or quote whose last
//! row absorbs following text keeps its own markers instead of being unwrapped.
//!
//! The candidate is accepted only when the reprojected visible text is exactly
//! the visible text minus the selection, inline styling outside the selection
//! is unchanged, every untouched root is byte-for-byte intact and every
//! touched root stays supported prose. Anything else is refused and explained
//! by [Projection::delete_blocker]; it never silently rewrites Markdown.
use super::{Projection, Refusal, RootKind, Splice, StructuralChange, candidate, intersects, map_span, valid_endpoint};
use crate::live_edit::{LineKind, RawKind, Style};
use std::ops::Range;
mod seam;

/// Why a non-empty Live Edit deletion cannot be expressed as one canonical
/// source edit. Each reason is a documented, user-actionable boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeleteBlocker {
    /// The selection cuts into a table, image, math or diagram widget.
    PartialObject,
    /// The selection cuts across a fenced/indented code block boundary.
    PartialCode,
    /// The selection cuts into a block shown as raw Markdown source.
    PartialRaw,
    /// Removing it would fuse adjacent delimiters and restyle remaining text.
    Formatting,
    /// Removing it would change list, quote or heading structure that the
    /// selection does not own (e.g. an ordered item that cannot follow text).
    Structure,
}

fn inline_style(s: Style) -> bool {
    !matches!(s, Style::Heading(_))
}
fn normalized(runs: impl Iterator<Item = (Style, Range<usize>)>) -> Vec<(u8, Range<usize>)> {
    let key = |s: Style| match s {
        Style::Strong => 0u8,
        Style::Emphasis => 1,
        Style::Code => 2,
        Style::Strike => 3,
        Style::Link => 4,
        Style::Heading(_) => 5,
    };
    let mut v: Vec<(u8, Range<usize>)> = runs.filter(|(s, r)| inline_style(*s) && r.start < r.end).map(|(s, r)| (key(s), r)).collect();
    v.sort_by_key(|(k, r)| (*k, r.start, r.end));
    let mut out: Vec<(u8, Range<usize>)> = Vec::new();
    for (k, r) in v {
        if let Some((pk, pr)) = out.last_mut()
            && *pk == k
            && r.start <= pr.end
        {
            pr.end = pr.end.max(r.end);
            continue;
        }
        out.push((k, r));
    }
    out
}

/// A source position mapped through pure deletions; positions inside a
/// removed span collapse to its start.
fn clamp_pos(edits: &[Splice], pos: usize) -> usize {
    let mut delta = 0isize;
    for e in edits {
        if pos <= e.source.start {
            break;
        }
        if pos < e.source.end {
            return e.source.start.saturating_add_signed(delta);
        }
        delta += e.insert.len() as isize - e.source.len() as isize;
    }
    pos.saturating_add_signed(delta)
}

impl Projection {
    fn row_start(&self, v: usize) -> bool {
        v == 0 || self.visible.as_bytes().get(v - 1) == Some(&b'\n')
    }

    /// Source bytes the canonical deletion of visible `a..b` removes.
    fn canonical_delete_spans(&self, raw: &str, a: usize, b: usize) -> Result<Vec<Range<usize>>, Refusal> {
        let mut out: Vec<Range<usize>> = Vec::new();
        let mut push = |r: Range<usize>| {
            if r.is_empty() {
                return;
            }
            if let Some(last) = out.last_mut()
                && last.end == r.start
            {
                last.end = r.end;
                return;
            }
            out.push(r);
        };
        // Whole rows (selection from a row start to a row start) remove the
        // first row's prefix and keep the following row's block kind.
        let whole_rows = self.row_start(a) && self.row_start(b);
        // From a row start to a row end across a line break: the rows vanish
        // with every prefix they own (a complete quote, items, headings).
        let row_end = b == self.visible.len() || matches!(self.visible.as_bytes().get(b), Some(b'\n' | b'\r'));
        let to_row_end = self.row_start(a) && row_end && self.visible[a..b].contains('\n');
        let (mut src, mut vis) = (0usize, 0usize);
        for h in &self.hidden {
            if h.source.start < src || h.at < vis || h.source.start - src != h.at - vis {
                return Err(Refusal::Structural);
            }
            let (l, r) = (a.max(vis), b.min(h.at));
            if l < r {
                push(src + (l - vis)..src + (r - vis));
            }
            let at = h.at;
            let drop = if let Some(m) = self.inline_marks.iter().find(|m| m.open == h.source || m.close == h.source) {
                let (cl, cr) = (self.to_display(m.open.end), self.to_display(m.close.start));
                a <= cl && cr <= b && a < b && (a <= at && at <= b)
            } else if h.open && self.structural_prefix_body_end(raw, at, &h.source).is_some() {
                if to_row_end { a <= at && at <= b } else if whole_rows { a <= at && at < b } else { a < at && at <= b }
            } else if h.open {
                a <= at && at < b
            } else {
                a < at && at <= b
            };
            if drop {
                push(h.source.clone());
            }
            src = h.source.end;
            vis = at;
        }
        if raw.len() - src != self.visible.len() - vis {
            return Err(Refusal::Structural);
        }
        let (l, r) = (a.max(vis), b);
        if l < r {
            push(src + (l - vis)..src + (r - vis));
        }
        Ok(out)
    }

    /// The structural, shape-independent last planner. `Ok(None)` leaves the
    /// decision (and its explanation) to [Projection::delete_blocker].
    pub(super) fn delete_canonical_span(
        &self, raw: &str, original: (usize, usize), range: Range<usize>, proposed: &str,
    ) -> Result<Option<StructuralChange>, Refusal> {
        let (a, b) = (range.start, range.end);
        if a >= b || self.touches_embedded_object(a, b) || self.code_selection(a, b)?.is_some()
            || self.raw_blocks.iter().any(|r| intersects(&r.range, &range) || (r.range.is_empty() && a < r.range.start && r.range.start < b))
        {
            return Ok(None);
        }
        let spans = self.canonical_delete_spans(raw, a, b)?;
        if spans.is_empty() || !spans.iter().all(|s| valid_endpoint(raw, s.start) && valid_endpoint(raw, s.end)) {
            return Ok(None);
        }
        let base: Vec<Splice> = spans.iter().map(|s| Splice { source: s.clone(), insert: String::new() }).collect();
        // Kept delimiters that end up adjacent to a removed span may fuse with
        // a neighbor (`**le***omega*`). Their equivalent CommonMark spelling
        // (`*`/`_`, `**`/`__`) is the only other canonical candidate, and is
        // accepted only under the same proof.
        let mut variants: Vec<Vec<Splice>> = vec![vec![]];
        for m in self.inline_marks.iter().filter(|m| {
            spans.iter().any(|s| s.end == m.open.start || s.start == m.close.end || s.start == m.open.end || s.end == m.close.start)
                && !spans.iter().any(|s| s.start <= m.open.start && m.open.end <= s.end)
        }) {
            let alt = |r: &Range<usize>| -> Option<String> {
                let t = raw.get(r.clone())?;
                match t { "*" => Some("_".into()), "_" => Some("*".into()), "**" => Some("__".into()), "__" => Some("**".into()), _ => None }
            };
            if let (Some(o), Some(c)) = (alt(&m.open), alt(&m.close)) {
                variants.push(vec![Splice { source: m.open.clone(), insert: o }, Splice { source: m.close.clone(), insert: c }]);
            }
            if variants.len() > 8 {
                break;
            }
        }
        // Joining the next block's text onto a new row right after a quote or
        // list row (the blank row between them was selected) keeps that row in
        // the container: it gets the container's continuation prefix instead
        // of becoming a lazy continuation that would unwrap the container.
        if self.row_start(a) && a > 0 && let Some(at) = spans.last().map(|s| s.end) {
            let prev_end = a - if self.visible[..a].ends_with("\r\n") { 2 } else { 1 };
            if let Some(prev) = self.lines.iter().find(|l| l.body_end == prev_end)
                && let Some(spelling) = raw.get(prev.prefix.clone())
            {
                let insert = match prev.kind {
                    LineKind::Quote => Some(spelling.to_owned()),
                    LineKind::Bullet | LineKind::Numbered { .. } | LineKind::Task { .. } => {
                        let lead = spelling.len() - spelling.trim_start().len();
                        let marker = spelling.trim_start().find(' ').map(|m| lead + m + 1);
                        marker.map(|w| " ".repeat(w))
                    }
                    LineKind::Rule => None,
                };
                if let Some(insert) = insert {
                    variants.push(vec![Splice { source: at..at, insert }]);
                }
            }
        }
        for extra in &variants {
            let mut edits: Vec<Splice> = base.iter().map(|s| Splice { source: s.source.clone(), insert: String::new() }).collect();
            edits.extend(extra.iter().cloned());
            edits.sort_unstable_by_key(|e| (e.source.start, e.source.end));
            if edits.windows(2).any(|w| w[1].source.start < w[0].source.end) {
                continue;
            }
            if let Some(ch) = self.canonical_attempt(raw, original, edits, a, b, proposed)? {
                return Ok(Some(ch));
            }
        }
        // No literal repair passed. Try text-equivalent spellings of the
        // surviving seam under exactly the same reprojection/structure proof.
        let choices = self.seam_references(raw, &spans, a, b);
        for mask in 1..(1usize << choices.len()) {
            for extra in &variants {
                let mut edits = base.clone();
                edits.extend(extra.iter().cloned());
                edits.extend(choices.iter().enumerate()
                    .filter(|(i, _)| mask & (1 << i) != 0)
                    .map(|(_, e)| e.clone()));
                edits.sort_unstable_by_key(|e| (e.source.start, e.source.end));
                if edits.windows(2).any(|w| w[1].source.start < w[0].source.end) {
                    continue;
                }
                if let Some(ch) = self.canonical_attempt(raw, original, edits, a, b, proposed)? {
                    return Ok(Some(ch));
                }
            }
        }
        Ok(None)
    }

    fn canonical_attempt(
        &self, raw: &str, original: (usize, usize), edits: Vec<Splice>, a: usize, b: usize, proposed: &str,
    ) -> Result<Option<StructuralChange>, Refusal> {
        let Ok(want) = candidate(raw, &edits) else { return Ok(None) };
        let Ok(next) = self.reproject(&want) else { return Ok(None) };
        if next.visible != proposed {
            return Ok(None);
        }
        if self.verify_canonical_delete(raw, &want, &next, &edits, a, b).is_err() {
            return Ok(None);
        }
        // Between a closing and an opening delimiter the caret has no
        // inherited style; it sits exactly where the removed text was.
        let at = edits.iter().find(|e| e.insert.is_empty()).map(|e| clamp_pos(&edits, e.source.start));
        let Some(after) = next.caret(a.min(next.visible.len())).ok()
            .or(at.filter(|&x| valid_endpoint(&want, x) && next.to_display(x) == a)) else { return Ok(None) };
        self.finish(raw, original, want, next, (after, after)).map(Some)
    }
    fn verify_canonical_delete(
        &self, raw: &str, want: &str, next: &Projection, edits: &[Splice], a: usize, b: usize,
    ) -> Result<(), Refusal> {
        // Inline styling outside the selection is preserved exactly.
        let display = |v: usize| if v <= a { v } else if v >= b { v - (b - a) } else { a };
        let expected = normalized(self.runs.iter().map(|r| (r.style, display(r.range.start)..display(r.range.end))));
        let actual = normalized(next.runs.iter().map(|r| (r.style, r.range.clone())));
        if expected != actual {
            return Err(Refusal::Structural);
        }
        // Untouched roots are exact; touched roots become supported prose.
        let lo = edits.first().ok_or(Refusal::Structural)?.source.start;
        let hi = edits.last().ok_or(Refusal::Structural)?.source.end;
        let prose = |k: RootKind| matches!(k, RootKind::Paragraph | RootKind::List | RootKind::Other(RawKind::Quote | RawKind::Syntax));
        let mut kept = Vec::new();
        let mut flex = Vec::new();
        let mut span: Option<Range<usize>> = None;
        for r in &self.roots {
            if r.source.end < lo || hi < r.source.start {
                kept.push((map_span(edits, &r.source).ok_or(Refusal::Structural)?, r.kind, r.supported));
                continue;
            }
            let touching = r.source.end == lo || r.source.start == hi;
            if !r.supported || !prose(r.kind) {
                // An unsupported/object root that merely touches the edit
                // must come through byte-for-byte.
                if !touching {
                    return Err(Refusal::Structural);
                }
                kept.push((map_span(edits, &r.source).ok_or(Refusal::Structural)?, r.kind, r.supported));
                continue;
            }
            if touching && let Some(m) = map_span(edits, &r.source) {
                flex.push((m, r.kind, r.supported));
            }
            let (s, e) = (clamp_pos(edits, r.source.start), clamp_pos(edits, r.source.end));
            span = Some(match span { Some(x) => x.start.min(s)..x.end.max(e), None => s..e });
        }
        for n in &next.roots {
            if let Some(i) = kept.iter().position(|k| k.0 == n.source && k.1 == n.kind && k.2 == n.supported) {
                kept.remove(i);
                continue;
            }
            if flex.iter().any(|k| k.0 == n.source && k.1 == n.kind && k.2 == n.supported) {
                continue;
            }
            let inside = span.as_ref().is_some_and(|s| s.start <= n.source.start && n.source.end <= s.end);
            if !inside || !n.supported || !prose(n.kind) {
                return Err(Refusal::Structural);
            }
        }
        if !kept.is_empty() {
            return Err(Refusal::Structural);
        }
        // Surviving list/quote/task rows keep their kind; joined rows' prefixes
        // are exactly the ones removed above.
        let survivors: Vec<_> = self.lines.iter().filter(|l| !edits.iter().any(|e| e.source.start <= l.prefix.start && l.prefix.end <= e.source.end && e.insert.is_empty())).collect();
        // Rows created by an inserted continuation prefix are the only new rows.
        let inserted: Vec<Range<usize>> = edits.iter().filter(|e| e.source.is_empty() && !e.insert.is_empty())
            .map(|e| { let s = clamp_pos(edits, e.source.start); s..s + e.insert.len() }).collect();
        let next_lines: Vec<_> = next.lines.iter().filter(|l| !inserted.contains(&l.prefix)).collect();
        if survivors.len() != next_lines.len() {
            return Err(Refusal::Structural);
        }
        for (old, new) in survivors.iter().zip(next_lines) {
            let same = match (&old.kind, &new.kind) {
                (LineKind::Task { checked: x, .. }, LineKind::Task { checked: y, .. }) => x == y,
                (x, y) => x == y,
            };
            if !same || map_span(edits, &old.prefix).as_ref() != Some(&new.prefix) {
                return Err(Refusal::Structural);
            }
        }
        self.verify_code_regions(raw, want, next, edits, None)?;
        self.verify_table_regions(raw, want, next, edits, None)?;
        self.verify_image_regions(raw, want, next, edits, None)?;
        self.verify_body_regions(raw, want, next, edits)?;
        Ok(())
    }

    /// The specific reason a non-empty visible deletion `a..b` was refused.
    /// Callers use it for the user notice instead of a generic message.
    pub fn delete_blocker(&self, raw: &str, a: usize, b: usize) -> DeleteBlocker {
        let (a, b) = (a.min(b), a.max(b));
        if self.touches_embedded_object(a, b) {
            return DeleteBlocker::PartialObject;
        }
        if !matches!(self.code_selection(a, b), Ok(None)) {
            return DeleteBlocker::PartialCode;
        }
        if self.raw_blocks.iter().any(|r| intersects(&r.range, &(a..b)) && !(a <= r.range.start && r.range.end <= b)) {
            return DeleteBlocker::PartialRaw;
        }
        // The canonical candidate exists but its proof failed: report whether
        // block structure (list/quote/heading rows, block kinds) or only inline
        // formatting would change.
        let Ok(spans) = self.canonical_delete_spans(raw, a, b) else { return DeleteBlocker::Structure };
        let edits: Vec<Splice> = spans.into_iter().map(|source| Splice { source, insert: String::new() }).collect();
        let Ok(want) = candidate(raw, &edits) else { return DeleteBlocker::Structure };
        let Ok(next) = self.reproject(&want) else { return DeleteBlocker::Structure };
        let survivors: Vec<&LineKind> = self.lines.iter()
            .filter(|l| !edits.iter().any(|e| e.source.start <= l.prefix.start && l.prefix.end <= e.source.end))
            .map(|l| &l.kind).collect();
        let same_rows = survivors.len() == next.lines.len()
            && survivors.iter().zip(&next.lines).all(|(o, n)| match (o, &n.kind) {
                (LineKind::Task { checked: x, .. }, LineKind::Task { checked: y, .. }) => x == y,
                (x, y) => *x == y,
            });
        let rows = |p: &Projection| p.visible.split('\n').count();
        let mut proposed = self.visible.clone();
        proposed.replace_range(a..b, "");
        if same_rows && rows(&next) == proposed.split('\n').count()
            && next.roots.iter().all(|r| r.supported)
        {
            DeleteBlocker::Formatting
        } else {
            DeleteBlocker::Structure
        }
    }
}
