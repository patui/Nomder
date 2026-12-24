//! Source-certified, bounded native table objects. The object is display-only;
//! no cell or table string can become a second canonical document.
use super::{Projection, Refusal, structures::Token};
use crate::{
    table_edit::{self, Alignment, RawCell, RawRow, RawTable, Row},
    wysiwyg_projection::has_unmapped_spelling,
};
use pulldown_cmark::{Event, Tag, TagEnd};
use std::ops::Range;

pub const MAX_TABLE_OBJECTS: usize = 16;
pub const MAX_TABLE_NATIVE_CELLS: usize = 512;
pub const MAX_TABLE_NATIVE_COLUMNS: usize = 16;
pub type TableResolver = fn(&str, usize) -> Option<RawTable>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableObject {
    pub raw: RawTable,
    pub source: Range<usize>,
    pub hidden: Range<usize>,
    /// Exact source snapshot for revalidation even when hidden cell text
    /// was externally replaced with equal-length bytes. Disposable only.
    pub(super) expected: String,
    /// Real empty physical display row, not a source identity.
    pub anchor: usize,
    pub display_row: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellAddress {
    pub table_start: usize,
    pub row: Row,
    pub column: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellLens {
    pub address: CellAddress,
    /// Active source window may include newly typed boundary spaces; existing
    /// raw trivia outside it stays exact. This is not a normalized cell value.
    pub window: Range<usize>,
}

impl TableObject {
    /// The exact previous certificate, for explicitly read-only recovery
    /// presentation during a transient canonical source/version replacement.
    /// Never authorize an edit or read new source through this old span.
    pub fn source_snapshot(&self) -> &str {
        &self.expected
    }

    pub fn cell_count(&self) -> usize {
        (self.raw.rows.len() + 1) * self.raw.alignment.len()
    }
    pub fn cell(&self, row: Row, column: usize) -> Option<&RawCell> {
        (match row {
            Row::Header => Some(&self.raw.header),
            Row::Body(i) => self.raw.rows.get(i),
        })?
        .cells
        .get(column)
    }
    pub fn rows(&self) -> impl Iterator<Item = (Row, &RawRow)> {
        std::iter::once((Row::Header, &self.raw.header)).chain(
            self.raw
                .rows
                .iter()
                .enumerate()
                .map(|(i, r)| (Row::Body(i), r)),
        )
    }
    pub fn neighbor(&self, cell: CellAddress, backward: bool) -> Option<CellAddress> {
        if cell.table_start != self.source.start {
            return None;
        }
        self.cell(cell.row, cell.column)?;
        let cols = self.raw.alignment.len();
        let row = match cell.row {
            Row::Header => 0,
            Row::Body(i) => i.checked_add(1)?,
        };
        let n = row.checked_mul(cols)?.checked_add(cell.column)?;
        let dst = if backward {
            n.checked_sub(1)?
        } else {
            n.checked_add(1)?
        };
        if dst >= self.cell_count() {
            return None;
        }
        let r = dst / cols;
        Some(CellAddress {
            table_start: self.source.start,
            row: if r == 0 {
                Row::Header
            } else {
                Row::Body(r - 1)
            },
            column: dst % cols,
        })
    }
}

fn matching_alignment(a: Alignment, b: pulldown_cmark::Alignment) -> bool {
    matches!(
        (a, b),
        (Alignment::Default, pulldown_cmark::Alignment::None)
            | (Alignment::Left, pulldown_cmark::Alignment::Left)
            | (Alignment::Center, pulldown_cmark::Alignment::Center)
            | (Alignment::Right, pulldown_cmark::Alignment::Right)
    )
}

/// The existing Rune resolver independently proves actual raw table grammar.
/// Pulldown's root and every original cell event must match that exact
/// physical proof. The first stage admits only lossless plain cell text.
pub(super) fn certified(
    source: &str,
    tokens: &[Token<'_>],
    resolve: TableResolver,
) -> Option<TableObject> {
    let (Event::Start(Tag::Table(align)), root) = tokens.first()? else {
        return None;
    };
    let raw = resolve(source, root.start)?;
    table_edit::check_table(source, &raw).ok()?;
    let last = raw.rows.last().unwrap_or(&raw.delimiter);
    let actual = raw.header.line.start..last.line.end;
    if actual != *root
        || raw.alignment.len() != align.len()
        || align.is_empty()
        || align.len() > MAX_TABLE_NATIVE_COLUMNS
        || (raw.rows.len() + 1).checked_mul(align.len())? > MAX_TABLE_NATIVE_CELLS
        || !raw
            .alignment
            .iter()
            .zip(align)
            .all(|(&a, &b)| matching_alignment(a, b))
        || source.get(actual.clone())?.starts_with([' ', '\t'])
    {
        return None;
    }
    let mut i = 1;
    let rows = std::iter::once((&raw.header, true)).chain(raw.rows.iter().map(|r| (r, false)));
    for (row, head) in rows {
        let (e, r) = tokens.get(i)?;
        i += 1;
        if r != &row.line
            || !matches!(
                (e, head),
                (Event::Start(Tag::TableHead), true) | (Event::Start(Tag::TableRow), false)
            )
        {
            return None;
        }
        for cell in &row.cells {
            let (e, r) = tokens.get(i)?;
            i += 1;
            if !matches!(e, Event::Start(Tag::TableCell)) || r != &cell.raw {
                return None;
            }
            let text = source.get(cell.trimmed.clone())?;
            if has_unmapped_spelling(text) || text.contains(['\r', '\n', '|']) {
                return None;
            }
            let mut cursor = cell.trimmed.start;
            loop {
                let (e, r) = tokens.get(i)?;
                i += 1;
                match e {
                    Event::Text(t)
                        if r.start == cursor
                            && r.end <= cell.trimmed.end
                            && source.get(r.clone())? == t.as_ref() =>
                    {
                        cursor = r.end;
                    }
                    Event::End(TagEnd::TableCell)
                        if r == &cell.raw && cursor == cell.trimmed.end =>
                    {
                        break;
                    }
                    _ => return None,
                }
            }
        }
        let (e, r) = tokens.get(i)?;
        i += 1;
        if r != &row.line
            || !matches!(
                (e, head),
                (Event::End(TagEnd::TableHead), true) | (Event::End(TagEnd::TableRow), false)
            )
        {
            return None;
        }
    }
    let (e, r) = tokens.get(i)?;
    if i + 1 != tokens.len() || !matches!(e, Event::End(TagEnd::Table)) || r != root {
        return None;
    }
    // Keep the final original line separator in the main viewport. The
    // empty line is reserved for the actual block widget, not editable text.
    let hidden = actual.start..last.content.end;
    if hidden.is_empty() {
        return None;
    }
    Some(TableObject {
        raw,
        expected: source.get(actual.clone())?.to_owned(),
        source: actual,
        hidden,
        anchor: 0,
        display_row: 0,
    })
}

impl Projection {
    /// Logical outer-input coordinate domains must agree before a hidden
    /// cell-only transaction may retain a native outer-field callback ticket.
    /// Source coordinates are separately certified by verify_table_regions,
    /// verify_code_regions, verify_roots and verify_items in plan_cell.
    /// This does not assert the same pixel geometry: Rune owns the actual
    /// presented line/widget layout and the native hit for a pointer press.
    pub fn equivalent_outer_coordinates(&self, next: &Self) -> bool {
        fn line_kind(a: &super::LineKind, b: &super::LineKind) -> bool {
            use super::LineKind::*;
            match (a, b) {
                (Task { checked: x, .. }, Task { checked: y, .. }) => x == y,
                _ => a == b,
            }
        }
        self.visible == next.visible
            && self.runs == next.runs
            && self.raw_blocks == next.raw_blocks
            && self.row_mode == next.row_mode
            && self.hidden.len() == next.hidden.len()
            && self
                .hidden
                .iter()
                .zip(&next.hidden)
                .all(|(a, b)| a.at == b.at && a.open == b.open)
            && self.lines.len() == next.lines.len()
            && self.lines.iter().zip(&next.lines).all(|(a, b)| {
                a.row == b.row
                    && a.display_row == b.display_row
                    && a.body_start == b.body_start
                    && a.body_end == b.body_end
                    && a.level == b.level
                    && line_kind(&a.kind, &b.kind)
            })
            && self
                .list_contexts()
                .is_some_and(|v| next.list_contexts().as_ref() == Some(&v))
            && self.code_blocks.len() == next.code_blocks.len()
            && self
                .code_blocks
                .iter()
                .zip(&next.code_blocks)
                .all(|(a, b)| {
                    a.visible == b.visible
                        && a.display_rows == b.display_rows
                        && a.source_row == b.source_row
                        && a.language == b.language
                })
            && self.tables.len() == next.tables.len()
            && self.tables.iter().zip(&next.tables).all(|(a, b)| {
                a.anchor == b.anchor
                    && a.display_row == b.display_row
                    && a.raw.alignment == b.raw.alignment
                    && a.raw.rows.len() == b.raw.rows.len()
                    && a.rows()
                        .zip(b.rows())
                        .all(|((ar, aa), (br, bb))| ar == br && aa.cells.len() == bb.cells.len())
            })
    }

    pub fn table(&self, start: usize) -> Option<&TableObject> {
        self.tables
            .binary_search_by_key(&start, |x| x.source.start)
            .ok()
            .map(|i| &self.tables[i])
    }
    pub fn touches_table(&self, a: usize, b: usize) -> bool {
        let (lo, hi) = (a.min(b), a.max(b));
        self.tables.iter().any(|t| lo <= t.anchor && t.anchor <= hi)
    }
    pub fn cell_lens(&self, address: CellAddress) -> Option<CellLens> {
        let cell = self
            .table(address.table_start)?
            .cell(address.row, address.column)?;
        Some(CellLens {
            address,
            window: cell.trimmed.clone(),
        })
    }
    /// Canonical directed selection may belong to one cell interior. It
    /// cannot be guessed from the collapsed main field anchor.
    pub fn cell_lens_at(&self, raw: &str, selection: (usize, usize)) -> Option<CellLens> {
        let (lo, hi) = (selection.0.min(selection.1), selection.0.max(selection.1));
        if !raw.is_char_boundary(lo) || !raw.is_char_boundary(hi) {
            return None;
        }
        let mut found = None;
        for t in &self.tables {
            if lo < t.source.start || hi > t.hidden.end {
                continue;
            }
            for (row, r) in t.rows() {
                for (column, cell) in r.cells.iter().enumerate() {
                    if cell.raw.start <= lo && hi <= cell.raw.end {
                        if found.is_some() {
                            return None;
                        }
                        // An empty cell has no visible body. A canonical caret
                        // can be *inside* its exact original whitespace after
                        // Undo of a paste or Cut. Do not expose or absorb
                        // surrounding trivia merely to restore that caret.
                        // A deliberate selection of raw whitespace retains
                        // exactly its selected window.
                        let window = if cell.trimmed.is_empty() {
                            lo..hi
                        } else {
                            cell.trimmed.start.min(lo)..cell.trimmed.end.max(hi)
                        };
                        found = Some(CellLens {
                            address: CellAddress {
                                table_start: t.source.start,
                                row,
                                column,
                            },
                            window,
                        });
                    }
                }
            }
        }
        found
    }
    pub fn cell_selection(
        &self,
        raw: &str,
        lens: &CellLens,
        local: (usize, usize),
    ) -> Result<(usize, usize), Refusal> {
        let c = self
            .table(lens.address.table_start)
            .and_then(|t| t.cell(lens.address.row, lens.address.column))
            .ok_or(Refusal::Stale)?;
        if lens.window.start < c.raw.start
            || lens.window.end > c.raw.end
            || lens.window.start > lens.window.end
        {
            return Err(Refusal::Stale);
        }
        let text = raw.get(lens.window.clone()).ok_or(Refusal::Boundary)?;
        if !text.is_char_boundary(local.0) || !text.is_char_boundary(local.1) {
            return Err(Refusal::Boundary);
        }
        Ok((lens.window.start + local.0, lens.window.start + local.1))
    }
}
