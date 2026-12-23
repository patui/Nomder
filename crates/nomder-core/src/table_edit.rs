//! Byte-exact structure edits for a single, already proven top-level Markdown table.
//!
//! This module does not parse Markdown: the caller gets before/after structures from the
//! preview's real parser and validates the live editor identity/revision when applying a plan.
//! No application, file write, normalization, or GUI dependencies belong here.

use std::ops::Range;

pub const MAX_TABLE_BYTES: usize = 512 * 1024;
pub const MAX_ROWS: usize = 2048;
pub const MAX_COLUMNS: usize = 128;
pub const MAX_CELLS: usize = 128 * 1024;
const MAX_FOLLOWING_LINE: usize = 16 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alignment {
    Default,
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawCell {
    /// Original bytes including cell trivia; excludes structural pipes.
    pub raw: Range<usize>,
    /// The real grammar's trimmed content within raw.
    pub trimmed: Range<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawRow {
    pub content: Range<usize>,
    /// Complete physical line including its original line ending, if present.
    pub line: Range<usize>,
    pub leading_pipe: Option<usize>,
    pub trailing_pipe: Option<usize>,
    /// Physical cells (no synthetic padding, no loss of ignored extra cells).
    pub cells: Vec<RawCell>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawTable {
    pub header: RawRow,
    pub delimiter: RawRow,
    pub rows: Vec<RawRow>,
    pub alignment: Vec<Alignment>,
}

impl RawTable {
    fn range(&self) -> Range<usize> {
        self.header.line.start..self.last_line().line.end
    }

    fn last_line(&self) -> &RawRow {
        self.rows.last().unwrap_or(&self.delimiter)
    }

    fn physical_rows(&self) -> impl Iterator<Item = &RawRow> {
        [&self.header, &self.delimiter].into_iter().chain(&self.rows)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Header,
    Body(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Body insertion gap: 0 before the first body row; len appends.
    InsertRow(usize),
    DeleteRow(usize),
    MoveRow { from: usize, to: usize, column: usize },
    /// Column insertion gap, analogous to InsertRow. Preserve the chosen active row.
    InsertColumn { at: usize, active: Row },
    DeleteColumn { column: usize, active: Row },
    MoveColumn { from: usize, to: usize, active: Row },
    Align { column: usize, to: Alignment, active: Row },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub max_file_bytes: usize,
    pub bom: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The input is not proven to be one complete table or the raw ranges do not fit.
    Unproved,
    /// Physical rows have missing or extra cells, including hidden extra columns.
    Ragged,
    /// Table/result validation, cell count, or following-context budget exceeded.
    Budget,
    /// Forbidden row/column, invalid index, or removal of the last column.
    Unavailable,
    FileTooLarge,
    /// The same parser could not confirm the planned shape and preserved raw cells.
    ChangedShape,
}

#[derive(Debug, PartialEq, Eq)]
pub struct PlannedEdit {
    range: Range<usize>,
    replacement: String,
    guard: Range<usize>,
    original: String,
    pub caret: usize,
    pub row: Row,
    pub column: usize,
}

impl PlannedEdit {
    /// Pure last-moment byte preimage check. The UI must separately revalidate the document,
    /// source identity and revision; another equal-looking table cannot authorize this edit.
    pub fn guarded_replacement<'a>(&'a self, live: &str) -> Option<(Range<usize>, &'a str)> {
        (live.get(self.guard.clone())? == self.original)
            .then_some((self.range.clone(), self.replacement.as_str()))
    }
}

fn whitespace(s: &str) -> bool {
    s.bytes().all(|b| matches!(b, b' ' | b'\t'))
}

fn eol<'a>(source: &'a str, row: &RawRow) -> Option<&'a str> {
    let eol = source.get(row.content.end..row.line.end)?;
    matches!(eol, "\r\n" | "\n" | "").then_some(eol)
}

fn physical_start(source: &str, at: usize) -> bool {
    at == 0 || source.as_bytes().get(at - 1) == Some(&b'\n')
}

fn checked_row(source: &str, row: &RawRow) -> bool {
    if source.get(row.content.clone()).is_none_or(|text| text.contains(['\r', '\n']))
        || row.line.start != row.content.start
        || !physical_start(source, row.line.start)
        || eol(source, row).is_none_or(|s| s.is_empty() && row.line.end != source.len())
    {
        return false;
    }
    let bytes = source.as_bytes();
    let [first, ..] = row.cells.as_slice() else { return false };
    let last = row.cells.last().unwrap();
    let outer_left = match row.leading_pipe {
        Some(pipe) => bytes.get(pipe) == Some(&b'|')
            && pipe.checked_add(1) == Some(first.raw.start)
            && source.get(row.content.start..pipe).is_some_and(whitespace),
        None => source.get(row.content.start..first.raw.start).is_some_and(whitespace),
    };
    let outer_right = match row.trailing_pipe {
        Some(pipe) => bytes.get(pipe) == Some(&b'|') && last.raw.end == pipe
            && pipe.checked_add(1).and_then(|after| source.get(after..row.content.end)).is_some_and(whitespace),
        None => last.raw.end == row.content.end,
    };
    outer_left && outer_right && row.cells.iter().all(|cell| {
        cell.raw.start >= row.content.start && cell.raw.end <= row.content.end
            && source.get(cell.trimmed.clone()).is_some()
            && source.get(cell.raw.start..cell.trimmed.start).is_some_and(whitespace)
            && source.get(cell.trimmed.end..cell.raw.end).is_some_and(whitespace)
    }) && row.cells.windows(2).all(|win| {
        let sep = win[0].raw.end;
        bytes.get(sep) == Some(&b'|') && sep.checked_add(1) == Some(win[1].raw.start)
    })
}

fn within_budget(rows: usize, columns: usize, bytes: usize) -> bool {
    rows <= MAX_ROWS && columns > 0 && columns <= MAX_COLUMNS && bytes <= MAX_TABLE_BYTES
        && rows.checked_add(2).and_then(|n| n.checked_mul(columns)).is_some_and(|n| n <= MAX_CELLS)
}

/// Structural safety check for an already proven raw table before offering edits.
pub fn check_table(source: &str, table: &RawTable) -> Result<(), Error> {
    let span = table.range();
    let text = source.get(span.clone()).ok_or(Error::Unproved)?;
    if !within_budget(table.rows.len(), table.alignment.len(), text.len()) {
        return Err(Error::Budget);
    }
    let mut at = span.start;
    for row in table.physical_rows() {
        if row.cells.len() != table.alignment.len() {
            return Err(Error::Ragged);
        }
        if row.line.start != at || !checked_row(source, row) {
            return Err(Error::Unproved);
        }
        at = row.line.end;
    }
    if at != span.end {
        return Err(Error::Unproved);
    }
    Ok(())
}

#[derive(Debug)]
struct Splice {
    span: Range<usize>,
    replacement: String,
}

impl Splice {
    fn at(at: usize, text: impl Into<String>) -> Self {
        Self { span: at..at, replacement: text.into() }
    }

    fn new(span: Range<usize>, text: impl Into<String>) -> Self {
        Self { span, replacement: text.into() }
    }
}

fn insert_column(row: &RawRow, at: usize, delimiter: bool) -> Splice {
    let cell = if delimiter { " --- " } else { " " };
    match row.cells.get(at) {
        Some(next) => {
            let outer = if at == 0 && row.leading_pipe.is_none() { "|" } else { "" };
            Splice::at(next.raw.start, format!("{outer}{cell}|"))
        }
        None => {
            let last = row.cells.last().expect("validated row");
            let outer = if row.trailing_pipe.is_none() { "|" } else { "" };
            Splice::at(last.raw.end, format!("|{cell}{outer}"))
        }
    }
}

fn delete_column(row: &RawRow, column: usize) -> Splice {
    if let Some(next) = row.cells.get(column + 1) {
        // A physical outer marker keeps the next cell's original, now edge, whitespace data.
        let outer = if column == 0 && row.leading_pipe.is_none() { "|" } else { "" };
        Splice::new(row.cells[column].raw.start..next.raw.start, outer)
    } else {
        let outer = if row.trailing_pipe.is_none() { "|" } else { "" };
        Splice::new(row.cells[column - 1].raw.end..row.cells[column].raw.end, outer)
    }
}

fn moved_column(source: &str, row: &RawRow, left: usize, right: usize) -> Option<[Splice; 2]> {
    let a = &row.cells[left];
    let b = &row.cells[right];
    let a_text = &source[a.raw.clone()];
    let b_text = &source[b.raw.clone()];
    if a_text == b_text {
        return None;
    }
    // Add an exterior structural pipe only if an incoming edge cell would otherwise
    // lose authored trivia, or the last empty cell would collapse into the outer pipe.
    let open = left == 0 && row.leading_pipe.is_none()
        && (b_text.is_empty() || b_text.starts_with([' ', '\t']));
    let close = right + 1 == row.cells.len() && row.trailing_pipe.is_none() && a.trimmed.is_empty();
    Some([
        Splice::new(a.raw.clone(), if open { format!("|{b_text}") } else { b_text.to_owned() }),
        Splice::new(b.raw.clone(), if close { format!("{a_text}|") } else { a_text.to_owned() }),
    ])
}

fn swap_index(i: usize, first: usize, second: usize) -> usize {
    if i == first { second } else if i == second { first } else { i }
}

fn delimiter_alignment(s: &str, to: Alignment) -> Option<String> {
    let left = s.starts_with(':');
    let right = s.ends_with(':');
    let dash = s.get(usize::from(left)..s.len().checked_sub(usize::from(right))?)?;
    if dash.is_empty() || !dash.bytes().all(|b| b == b'-') {
        return None;
    }
    let left = if matches!(to, Alignment::Left | Alignment::Center) { ":" } else { "" };
    let right = if matches!(to, Alignment::Right | Alignment::Center) { ":" } else { "" };
    Some(format!("{left}{dash}{right}"))
}

fn inserted_row(source: &str, table: &RawTable, index: usize, columns: usize) -> Splice {
    let previous = index.checked_sub(1).and_then(|n| table.rows.get(n)).unwrap_or(&table.delimiter);
    let next = table.rows.get(index);
    let sample = next.unwrap_or(previous);
    let indent = source[sample.content.clone()].bytes().take_while(|&b| b == b' ').count();
    // Never turn the newly inserted top-level line into indented code.
    let indent = if indent <= 3 { "   ".get(..indent).unwrap() } else { "" };
    let newline = [next, Some(previous), Some(&table.delimiter), Some(&table.header)]
        .into_iter().flatten().find_map(|row| eol(source, row).filter(|s| !s.is_empty()))
        .unwrap_or("\n");
    let mut content = String::from(indent);
    content.push('|');
    for _ in 0..columns {
        content.push_str(" |");
    }
    if let Some(next) = next {
        content.push_str(newline);
        Splice::at(next.line.start, content)
    } else if previous.line.end == source.len() && previous.content.end == previous.line.end {
        Splice::at(previous.line.end, format!("{newline}{content}"))
    } else {
        content.push_str(newline);
        Splice::at(previous.line.end, content)
    }
}

fn deleted_row(source: &str, table: &RawTable, index: usize) -> Splice {
    let row = &table.rows[index];
    if row.line.end == source.len() && row.content.end == row.line.end {
        // Remove the preceding physical line's terminator only when necessary to keep EOF
        // nonterminated. Never eat a neighboring block or half of a CRLF pair.
        let previous = index.checked_sub(1).and_then(|n| table.rows.get(n)).unwrap_or(&table.delimiter);
        Splice::new(previous.content.end..row.line.end, "")
    } else {
        Splice::new(row.line.clone(), "")
    }
}

fn following_line(source: &str, at: usize) -> Option<&str> {
    let suffix = source.get(at..)?;
    for (index, byte) in suffix.bytes().take(MAX_FOLLOWING_LINE).enumerate() {
        match byte {
            b'\n' => return suffix.get(..index + 1),
            b'\r' => {
                let tail = 1 + usize::from(suffix.as_bytes().get(index + 1) == Some(&b'\n'));
                return suffix.get(..index + tail);
            }
            _ => {}
        }
    }
    (suffix.len() <= MAX_FOLLOWING_LINE).then_some(suffix)
}

fn after_row(rows: usize, active: Row) -> Result<Row, Error> {
    match active {
        Row::Header => Ok(active),
        Row::Body(i) if i < rows => Ok(active),
        _ => Err(Error::Unavailable),
    }
}

fn column_before(action: Action, col: usize) -> Option<usize> {
    match action {
        Action::InsertColumn { at, .. } if col == at => None,
        Action::InsertColumn { at, .. } => Some(col - usize::from(col > at)),
        Action::DeleteColumn { column, .. } => Some(col + usize::from(col >= column)),
        Action::MoveColumn { from, to, .. } => Some(swap_index(col, from, to)),
        _ => Some(col),
    }
}

fn body_before(action: Action, row: usize) -> Option<usize> {
    match action {
        Action::InsertRow(at) if row == at => None,
        Action::InsertRow(at) => Some(row - usize::from(row > at)),
        Action::DeleteRow(at) => Some(row + usize::from(row >= at)),
        Action::MoveRow { from, to, .. } => Some(swap_index(row, from, to)),
        _ => Some(row),
    }
}

fn preserved_cells(old: &str, before: &RawRow, new: &str, after: &RawRow, action: Action, delimiter: bool) -> bool {
    after.cells.iter().enumerate().all(|(i, cell)| {
        let actual = &new[cell.raw.clone()];
        match column_before(action, i) {
            None => actual == if delimiter { " --- " } else { " " },
            Some(previous) => delimiter && matches!(action, Action::Align { column, .. } if column == i)
                || before.cells.get(previous).is_some_and(|c| &old[c.raw.clone()] == actual),
        }
    })
}

/// Plan a single local structural edit. Before-shape proof must come from the actual document
/// parser; a caller may not promote a matching substring or display AST to a source proof.
/// The verification callback uses the same parser on the local table plus its following line
/// (when present). The exact content length prevents accidentally swallowing adjacent text.
/// The application still validates the original revision on commit.
///
/// This function never rewrites the complete document nor normalizes existing bytes.
pub fn plan(
    source: &str,
    raw: &RawTable,
    action: Action,
    limits: Limits,
    verify: impl FnOnce(&str) -> Option<RawTable>,
) -> Result<Option<PlannedEdit>, Error> {
    // The saved BOM is separate metadata. Don't mistake an unstripped file BOM for
    // a byte in the first row, which an otherwise legal first-column edit could remove.
    if source.starts_with('\u{feff}') {
        return Err(Error::Unproved);
    }
    check_table(source, raw)?;
    let span = raw.range();
    let columns = raw.alignment.len();
    let rows = raw.rows.len();
    let check_len = |len: usize| {
        if len.checked_add(usize::from(limits.bom) * 3).is_none_or(|n| n > limits.max_file_bytes) {
            Err(Error::FileTooLarge)
        } else {
            Ok(())
        }
    };
    check_len(source.len())?;
    let mut alignment = raw.alignment.clone();
    let (edits, row, column, row_count) = match action {
        Action::InsertRow(i) if i <= rows => (
            vec![inserted_row(source, raw, i, columns)], Row::Body(i), 0, rows + 1,
        ),
        Action::DeleteRow(i) if i < rows => (
            vec![deleted_row(source, raw, i)],
            rows.checked_sub(2).map_or(Row::Header, |last| Row::Body(i.min(last))),
            0,
            rows - 1,
        ),
        Action::MoveRow { from, to, column } if from < rows && to < rows
            && from.abs_diff(to) == 1 && column < columns => {
            let left = &raw.rows[from.min(to)];
            let right = &raw.rows[from.max(to)];
            // Move content, leave per-position LF/CRLF and EOF termination byte-exact.
            (
                vec![
                    Splice::new(left.content.clone(), &source[right.content.clone()]),
                    Splice::new(right.content.clone(), &source[left.content.clone()]),
                ],
                Row::Body(to),
                column,
                rows,
            )
        }
        Action::InsertColumn { at, active } if at <= columns => {
            let active = after_row(rows, active)?;
            alignment.insert(at, Alignment::Default);
            (raw.physical_rows().enumerate().map(|(i, r)| insert_column(r, at, i == 1)).collect(), active, at, rows)
        }
        Action::DeleteColumn { column, active } if columns > 1 && column < columns => {
            let active = after_row(rows, active)?;
            alignment.remove(column);
            (raw.physical_rows().map(|r| delete_column(r, column)).collect(), active, column.min(columns - 2), rows)
        }
        Action::MoveColumn { from, to, active } if from < columns && to < columns
            && from.abs_diff(to) == 1 => {
            let active = after_row(rows, active)?;
            alignment.swap(from, to);
            let left = from.min(to);
            let right = from.max(to);
            let edits = raw.physical_rows().filter_map(|r| moved_column(source, r, left, right)).flatten().collect();
            (edits, active, to, rows)
        }
        Action::Align { column, to, active } if column < columns => {
            let active = after_row(rows, active)?;
            if alignment[column] == to {
                return Ok(None);
            }
            alignment[column] = to;
            let target = raw.delimiter.cells[column].trimmed.clone();
            let replacement = delimiter_alignment(&source[target.clone()], to).ok_or(Error::Unproved)?;
            (vec![Splice::new(target, replacement)], active, column, rows)
        }
        _ => return Err(Error::Unavailable),
    };
    if edits.is_empty() { return Ok(None); }
    let len = edits.iter().try_fold(span.len(), |len, op| {
        len.checked_sub(op.span.len())?.checked_add(op.replacement.len())
    }).ok_or(Error::Budget)?;
    if !within_budget(row_count, alignment.len(), len) {
        return Err(Error::Budget);
    }
    check_len(source.len().checked_sub(span.len()).and_then(|n| n.checked_add(len)).ok_or(Error::FileTooLarge)?)?;

    let following = following_line(source, span.end).ok_or(Error::Budget)?;
    let first = edits.first().ok_or(Error::Unproved)?.span.start;
    let last = edits.last().ok_or(Error::Unproved)?.span.end;
    let mut candidate = String::with_capacity(len + following.len());
    let mut cursor = span.start;
    for edit in edits {
        candidate.push_str(source.get(cursor..edit.span.start).ok_or(Error::Unproved)?);
        candidate.push_str(&edit.replacement);
        cursor = edit.span.end;
    }
    candidate.push_str(source.get(cursor..span.end).ok_or(Error::Unproved)?);
    if candidate.as_str() == &source[span.clone()] {
        return Ok(None);
    }
    candidate.push_str(following);

    let next = verify(&candidate).ok_or(Error::ChangedShape)?;
    check_table(&candidate, &next).map_err(|_| Error::ChangedShape)?;
    if next.range() != (0..len) || next.alignment != alignment || next.rows.len() != row_count
        || !preserved_cells(source, &raw.header, &candidate, &next.header, action, false)
        || !preserved_cells(source, &raw.delimiter, &candidate, &next.delimiter, action, true)
        || !next.rows.iter().enumerate().all(|(i, new_row)| match body_before(action, i) {
            Some(previous) => raw.rows.get(previous).is_some_and(|old| preserved_cells(source, old, &candidate, new_row, action, false)),
            None => new_row.cells.iter().all(|cell| cell.trimmed.is_empty()),
        })
    {
        return Err(Error::ChangedShape);
    }

    let row_on_screen = match row {
        Row::Header => &next.header,
        Row::Body(i) => &next.rows[i],
    };
    let caret = span.start + row_on_screen.cells[column].trimmed.start;
    let replacement = candidate.get(first - span.start..len - (span.end - last)).ok_or(Error::Unproved)?.to_owned();
    let guard = span.start..span.end + following.len();
    Ok(Some(PlannedEdit { range: first..last, replacement, guard: guard.clone(), original: source[guard].into(), caret, row, column }))
}

#[cfg(test)]
#[path = "table_edit/tests.rs"]
mod tests;
