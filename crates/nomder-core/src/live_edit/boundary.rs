//! Structural editor commands for a lossless, parser-certified Live lens.
//! A transaction is built from the current source: no marker reserialization,
//! label matching, intermediate document writes, or clipboard side effects.
use super::{
    BlockRoot, LineKind, Projection, Refusal, RootKind, Run, StructuralChange, StructuralEdit,
};
use std::ops::Range;
mod code_commands;
mod indentation;
mod image_commands;
mod body_commands;
mod joins;
mod blank_trim;
mod unwrap;
mod newline;
mod delete;
mod cross_block_delete;
mod canonical_delete;
pub use canonical_delete::DeleteBlocker;
mod code_block_delete;
pub(super) mod object_delete;
mod quote_join;
mod emptied_construct;
#[cfg(test)]
pub(super) use object_delete::ObjectKind;
pub use newline::{LineBreak, LineBreakKind, LineEnding};
mod proof;
mod table_commands;
mod table_delete;
mod table_structure;
pub(crate) mod cell_literal;
pub use table_commands::CellChange;
pub use table_structure::TableActionChange;

#[derive(Clone, Debug)]
pub(super) struct Splice {
    pub(super) source: Range<usize>,
    pub(super) insert: String,
}

/// In ascending source coordinates. Verify all edges and the total byte limit
/// before producing a single exact candidate. Never mutate a canonical editor.
fn candidate(raw: &str, edits: &[Splice]) -> Result<String, Refusal> {
    let mut size = raw.len();
    for e in edits {
        size = size
            .checked_sub(e.source.len())
            .and_then(|n| n.checked_add(e.insert.len()))
            .ok_or(Refusal::Limit)?;
    }
    if size > super::MAX_SOURCE_BYTES {
        return Err(Refusal::Limit);
    }
    let mut result = String::with_capacity(size);
    let mut prev = 0;
    for e in edits {
        if e.source.start < prev || e.source.start > e.source.end {
            return Err(Refusal::Structural);
        }
        result.push_str(raw.get(prev..e.source.start).ok_or(Refusal::Boundary)?);
        result.push_str(&e.insert);
        prev = e.source.end;
    }
    result.push_str(raw.get(prev..).ok_or(Refusal::Boundary)?);
    if result.len() > super::MAX_SOURCE_BYTES {
        return Err(Refusal::Limit);
    }
    Ok(result)
}

// Endpoints at insertion sites have explicit affinity. Existing tokens start
// *after* an inserted indent and end *before* an insertion belonging to a new token.
fn map_pos(edits: &[Splice], pos: usize, after: bool) -> Option<usize> {
    let mut delta = 0isize;
    for e in edits {
        if pos < e.source.start {
            break;
        }
        if pos == e.source.start && e.source.is_empty() {
            if !after {
                break;
            }
            delta += e.insert.len() as isize;
            continue;
        }
        if pos >= e.source.end {
            delta += e.insert.len() as isize - e.source.len() as isize;
            continue;
        }
        if pos == e.source.start {
            return pos.checked_add_signed(delta)?.checked_add(if after {
                e.insert.len()
            } else {
                0
            });
        }
        return None;
    }
    pos.checked_add_signed(delta)
}
fn map_span(edits: &[Splice], span: &Range<usize>) -> Option<Range<usize>> {
    Some(map_pos(edits, span.start, true)?..map_pos(edits, span.end, false)?)
}
fn intersects(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}
pub(super) fn valid_endpoint(text: &str, pos: usize) -> bool {
    text.is_char_boundary(pos)
        && !(pos > 0
            && text.as_bytes().get(pos - 1) == Some(&b'\r')
            && text.as_bytes().get(pos) == Some(&b'\n'))
}
fn contains_caret(range: &Range<usize>, pos: usize) -> bool {
    range.start <= pos && pos <= range.end
}
fn separator(s: &str, n: usize) -> bool {
    // Do not eat extra empty lines, spaces, soft-wrapped continuations, or lone CR.
    let mut remaining = s;
    for _ in 0..n {
        remaining = if let Some(tail) = remaining.strip_prefix("\r\n") {
            tail
        } else if let Some(tail) = remaining.strip_prefix('\n') {
            tail
        } else {
            return false;
        };
    }
    remaining.is_empty()
}

#[derive(Clone, Copy)]
enum Join {
    Items(usize, usize),
    Paragraphs(usize, usize),
}
impl Projection {
    fn body(&self, raw: &str, b: &BlockRoot) -> Option<Range<usize>> {
        let span = raw.get(b.source.clone())?;
        let end = b.source.start + span.trim_end_matches(['\r', '\n']).len();
        Some(self.to_display(b.source.start)..self.to_display(end))
    }
    fn item_line(&self, i: usize) -> Option<&super::StructuralLine> {
        let item = self.items.get(i)?;
        let idx = self.lines.binary_search_by_key(&item.row, |l| l.row).ok()?;
        self.lines.get(idx)
    }
    fn item_body(&self, i: usize) -> Option<Range<usize>> {
        let l = self.item_line(i)?;
        Some(l.body_start..l.body_end)
    }
    fn compatible_peers(&self, a: usize, b: usize) -> bool {
        match (
            self.item_line(a).map(|l| &l.kind),
            self.item_line(b).map(|l| &l.kind),
        ) {
            (Some(LineKind::Bullet), Some(LineKind::Bullet))
            | (Some(LineKind::Numbered { .. }), Some(LineKind::Numbered { .. })) => true,
            (Some(LineKind::Task { checked: a, .. }), Some(LineKind::Task { checked: b, .. })) => {
                a == b
            }
            _ => false,
        }
    }
    fn item_at(&self, pos: usize) -> Option<usize> {
        (0..self.items.len()).find(|&i| self.item_body(i).is_some_and(|b| contains_caret(&b, pos)))
    }
    fn root_at(&self, raw: &str, pos: usize) -> Option<usize> {
        self.roots
            .iter()
            .position(|b| self.body(raw, b).is_some_and(|r| contains_caret(&r, pos)))
    }
    fn root_of_item(&self, i: usize) -> Option<usize> {
        let at = self.items.get(i)?.marker.start;
        self.roots.iter().position(|r| r.source.contains(&at))
    }

    /// Tri-state command dispatch: Some is a certified operation, Err consumes a
    /// recognized but unsafe structural intent, None allows ordinary field input.
    /// Caller must supply its *current* bound canonical source (never a cached
    /// plan), including its real directed selection and input epoch.
    pub fn structural_edit(
        &self,
        raw: &str,
        selection: (usize, usize),
        command: StructuralEdit,
    ) -> Result<Option<StructuralChange>, Refusal> {
        let (a, b) = (selection.0.min(selection.1), selection.0.max(selection.1));
        if self.touches_embedded_object(a, b) {
            return Err(Refusal::Structural);
        }
        if !valid_endpoint(&self.visible, a) || !valid_endpoint(&self.visible, b) {
            return Err(Refusal::Boundary);
        }
        if let Some(i) = self.code_selection(a, b)? {
            // Do not let a literal list marker inside code reach the list/
            // paragraph planner or the Source Markdown formatting key path.
            if a == b
                && ((command == StructuralEdit::Backspace
                    && a == self.code_blocks[i].visible.start)
                    || (command == StructuralEdit::Delete && b == self.code_blocks[i].visible.end))
            {
                return Err(Refusal::Structural);
            }
            if matches!(
                command,
                StructuralEdit::Enter | StructuralEdit::Indent | StructuralEdit::Outdent
            ) {
                self.require_current(raw)?;
                return self.code_key(raw, i, selection, command).map(Some);
            }
            return Ok(None);
        }
        if command == StructuralEdit::Enter {
            return Ok(None);
        }
        if matches!(command, StructuralEdit::Indent | StructuralEdit::Outdent) {
            self.require_current(raw)?;
            return self
                .indent(raw, selection, command == StructuralEdit::Outdent)
                .map(Some)
                .or_else(|e| {
                    // Native Tab traversal outside list regions is unchanged.
                    let touches_list = self.items.iter().enumerate().any(|(i, _)| {
                        self.item_body(i).is_some_and(|r| {
                            if a == b {
                                contains_caret(&r, a)
                            } else {
                                r.start < b && a <= r.end
                            }
                        })
                    }) || self.raw_blocks.iter().any(|r| {
                        if a == b {
                            contains_caret(&r.range, a)
                        } else {
                            intersects(&r.range, &(a..b))
                        }
                    });
                    if !touches_list { Ok(None) } else { Err(e) }
                });
        }

        // #117/#120: collapsed Backspace at a structured content start may
        // trim an extra blank separator, outdent a nested list item, or unwrap
        // a heading/quote/list marker through the shared source transaction.
        if a == b && command == StructuralEdit::Backspace {
            if let Some(change) = self.boundary_backspace(raw, selection, a)? {
                return Ok(Some(change));
            }
        }

        // Most Backspace/Delete events are ordinary glyph edits. Only an EOL
        // or a selected multi-row range can carry a structural join intent.
        // (Inline-syntax crossing remains guarded by the ordinary W1 planner.)
        let saw_eol = if a == b {
            let at = if command == StructuralEdit::Backspace {
                a.checked_sub(1)
            } else {
                Some(a)
            };
            at.and_then(|i| self.visible.as_bytes().get(i))
                .is_some_and(|c| matches!(c, b'\r' | b'\n'))
        } else {
            self.visible[a..b].contains(['\r', '\n'])
        };
        if !saw_eol {
            return Ok(None);
        }
        let mut visible = a..b;
        let mut join = None;
        if a == b {
            if command == StructuralEdit::Cut {
                return Ok(None);
            }
            // A collapsed peer boundary has a precise semantic join. Native
            // deletion would otherwise remove only an EOL or swallow a marker.
            for i in 0..self.items.len().saturating_sub(1) {
                let l = self.item_body(i).ok_or(Refusal::Stale)?;
                let r = self.item_body(i + 1).ok_or(Refusal::Stale)?;
                if (command == StructuralEdit::Delete && l.end == a)
                    || (command == StructuralEdit::Backspace && r.start == a)
                {
                    join = Some(Join::Items(i, i + 1));
                    visible = l.end..r.start;
                    break;
                }
            }
            if join.is_none() {
                for i in 0..self.roots.len().saturating_sub(1) {
                    let l = self.body(raw, &self.roots[i]).ok_or(Refusal::Stale)?;
                    let r = self.body(raw, &self.roots[i + 1]).ok_or(Refusal::Stale)?;
                    if (command == StructuralEdit::Delete && l.end == a)
                        || (command == StructuralEdit::Backspace && r.start == a)
                    {
                        join = Some(Join::Paragraphs(i, i + 1));
                        visible = l.end..r.start;
                        break;
                    }
                }
            }
            // An ordinary character deletion (including soft lines inside a
            // root) still uses the native field delta with W1 delimiter guards.
            if join.is_none() {
                return Ok(None);
            }
        } else {
            if let (Some(i), Some(j)) = (self.item_at(a), self.item_at(b))
                && i != j
            {
                join = Some(Join::Items(i, j));
            }
            if join.is_none()
                && let (Some(i), Some(j)) = (self.root_at(raw, a), self.root_at(raw, b))
                && i != j
            {
                join = Some(Join::Paragraphs(i, j));
            }
            // If an endpoint landed in a gap/blank row, don't guess a target
            // for removal of another item's delimiter, or partially consume a
            // raw source object. Same-root body edits remain normal.
            if join.is_none() {
                let touched: Vec<_> = self
                    .roots
                    .iter()
                    .filter(|r| self.body(raw, r).is_some_and(|v| intersects(&v, &visible)))
                    .collect();
                let overlaps = touched.len();
                let marker_cross = self
                    .lines
                    .iter()
                    .any(|l| a < l.body_start && l.body_start < b);
                let raw_cross = self.raw_blocks.iter().any(|r| {
                    intersects(&r.range, &visible) && !(r.range.start <= a && b <= r.range.end)
                });
                // Don't regress W1 plain-document Select All → Delete/Cut,
                // including its leading/trailing blank lines. No structural
                // marker or raw object is involved; W1 already proves the exact
                // selected text splice and unchanged hidden delimiters.
                let plain_only = touched
                    .iter()
                    .all(|r| r.supported && r.kind == RootKind::Paragraph)
                    && !self.hidden.iter().any(|h| a < h.at && h.at < b);
                if marker_cross || raw_cross || (overlaps > 1 && !plain_only) {
                    return Err(Refusal::Structural);
                }
                return Ok(None);
            }
        }
        if visible.is_empty() || visible.start > visible.end {
            return Err(Refusal::Structural);
        }
        // #117: more than the ordinary separator → peel one EOL before joining.
        if a == b {
            if let Some(j) = join {
                if let Some(change) =
                    self.trim_extra_blank(raw, selection, visible.clone(), j, command)?
                {
                    return Ok(Some(change));
                }
            }
        }
        self.require_current(raw)?;
        self.join(raw, selection, visible, join.ok_or(Refusal::Structural)?)
            .map(Some)
    }

    pub(super) fn require_current(&self, raw: &str) -> Result<(), Refusal> {
        // Recheck derived parser relationships from the actual source snapshot.
        let now = self.reproject(raw)?;
        if now.visible != self.visible
            || now.hidden != self.hidden
            || now.references != self.references
            || now.inline_marks != self.inline_marks
            || now.runs != self.runs
            || now.lines != self.lines
            || now.raw_blocks != self.raw_blocks
            || now.items != self.items
            || now.code_blocks != self.code_blocks
            || now.roots != self.roots
            || now.tables != self.tables
            || now.images != self.images
            || now.math_objects != self.math_objects
            || now.diagram_objects != self.diagram_objects
        {
            return Err(Refusal::Stale);
        }
        Ok(())
    }
}

#[cfg(test)]
mod emptied_construct_tests;
