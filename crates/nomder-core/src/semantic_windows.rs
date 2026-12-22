//! Conservative block ranges for a future read-only viewport. This is not the Markdown parser.
//!
//! Drive this from the validated source, in order, with at most one physical source page
//! per feed. No provisional result is exposed: any unsupported syntax, incomplete input
//! or resource limit leaves the caller on the existing compatibility path. In particular
//! a later reference definition cannot silently change a previously published prefix.
use crate::paging::PAGE_BYTES;
use std::{mem, ops::Range};

pub const MAX_LINE_BYTES: usize = 16 * 1024;
pub const MAX_UNIT_BYTES: usize = 128 * 1024;
pub const MAX_UNITS: usize = 32_768;
const MAX_COLUMNS: usize = 16;
const MAX_OUTLINE_HEADINGS: usize = 8_192;
const MAX_OUTLINE_TITLE_BYTES: usize = 1024;
const MAX_OUTLINE_ALL_TITLE_BYTES: usize = 512 * 1024;
const _: () = assert!(MAX_UNITS * mem::size_of::<Unit>() <= 1024 * 1024);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Paragraph,
    Heading,
    FencedCode,
    Table,
    TightList,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Unit {
    /// Original absolute UTF-8 byte offsets, not display position or an editor offset.
    pub range: Range<u64>,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fallback {
    Coverage,
    Unsupported,
    OpenFence,
    LineBudget,
    UnitBudget,
    IndexBudget,
}

#[derive(Debug, Eq, PartialEq)]
pub enum Plan {
    Ready(Vec<Unit>),
    Compatibility(Fallback),
}

/// A validated heading in the exact source whose semantic plan completed.
#[derive(Debug, Eq, PartialEq)]
pub struct HeadingRef {
    pub byte: u64,
    pub level: u8,
    pub title: Box<str>,
}

#[derive(Debug, Eq, PartialEq)]
pub enum Outline {
    Complete(Vec<HeadingRef>),
    BudgetExceeded,
}

struct OutlineBuilder {
    index: Outline,
    title_bytes: usize,
}

impl OutlineBuilder {
    fn new() -> Self {
        Self { index: Outline::Complete(Vec::new()), title_bytes: 0 }
    }

    fn heading(&mut self, byte: u64, level: u8, title: &str) {
        let Outline::Complete(items) = &mut self.index else { return };
        let title = title.trim_end();
        let next_bytes = self.title_bytes + title.len();
        if items.len() == MAX_OUTLINE_HEADINGS
            || title.len() > MAX_OUTLINE_TITLE_BYTES
            || next_bytes > MAX_OUTLINE_ALL_TITLE_BYTES
        {
            // No silently truncated table of contents, and no persistent prefix.
            self.index = Outline::BudgetExceeded;
            return;
        }
        items.push(HeadingRef { byte, level, title: title.into() });
        self.title_bytes = next_bytes;
    }
}

#[derive(Clone, Copy)]
enum Block {
    Idle,
    Body {
        start: u64,
        end: u64,
    },
    Fence {
        start: u64,
        marker: u8,
        width: usize,
    },
    NeedTableDelimiter {
        start: u64,
        columns: usize,
    },
    Table {
        start: u64,
        end: u64,
        columns: usize,
    },
    List {
        start: u64,
        end: u64,
        after_blank: bool,
    },
}

pub struct Scan {
    expected_end: u64,
    cursor: u64,
    line_start: u64,
    line: String,
    block: Block,
    units: Vec<Unit>,
    outline: Option<OutlineBuilder>,
    fallback: Option<Fallback>,
}

impl Scan {
    /// The caller must supply the *entire* validated text span (excluding optional initial BOM),
    /// not an arbitrary mid-document window lacking the leading Markdown context.
    pub fn for_range(source: Range<u64>) -> Self {
        Self {
            expected_end: source.end,
            cursor: source.start,
            line_start: source.start,
            line: String::with_capacity(MAX_LINE_BYTES),
            block: Block::Idle,
            units: Vec::new(),
            outline: None,
            fallback: (source.end < source.start).then_some(Fallback::Coverage),
        }
    }

    /// Collect Outline metadata while reading the *same* semantic source spans.
    /// Until the exact stream finishes, neither outline nor plan may be published.
    pub fn for_range_with_outline(source: Range<u64>) -> Self {
        let mut scan = Self::for_range(source);
        scan.outline = Some(OutlineBuilder::new());
        scan
    }

    pub fn push(&mut self, start: u64, text: &str) -> Result<(), Fallback> {
        if let Some(why) = self.fallback {
            return Err(why);
        }
        if let Err(why) = self.push_inner(start, text) {
            self.fallback = Some(why);
            self.units.clear();
            self.outline = None;
            self.line.clear();
            return Err(why);
        }
        Ok(())
    }

    fn push_inner(&mut self, start: u64, text: &str) -> Result<(), Fallback> {
        if start != self.cursor
            || text.len() > PAGE_BYTES
            || start
                .checked_add(text.len() as u64)
                .is_none_or(|end| end > self.expected_end)
        {
            return Err(Fallback::Coverage);
        }
        for part in text.split_inclusive('\n') {
            if self.line.len() + part.len() > MAX_LINE_BYTES {
                return Err(Fallback::LineBudget);
            }
            self.line.push_str(part);
            self.cursor += part.len() as u64;
            if part.ends_with('\n') {
                self.flush_line()?;
            }
        }
        Ok(())
    }

    fn flush_line(&mut self) -> Result<(), Fallback> {
        let mut line = mem::take(&mut self.line);
        let raw = line
            .strip_suffix('\n')
            .map_or(line.as_str(), |s| s.strip_suffix('\r').unwrap_or(s));
        let result = if raw.contains(['\r', '\0']) {
            Err(Fallback::Unsupported)
        } else {
            self.process_line(raw, self.line_start, self.cursor)
        };
        line.clear();
        self.line = line;
        self.line_start = self.cursor;
        result
    }

    fn process_line(&mut self, line: &str, at: u64, end: u64) -> Result<(), Fallback> {
        let blank = line.bytes().all(|b| matches!(b, b' ' | b'\t'));
        match self.block {
            Block::Idle => self.start_block(line, at, end),
            Block::Body { start, end: prev } => {
                if blank {
                    self.block = Block::Idle;
                    self.emit(start, prev, Kind::Paragraph)
                } else if plain_line(line) {
                    check_size(start, end)?;
                    self.block = Block::Body { start, end };
                    Ok(())
                } else {
                    // A setext underline et al. can change the preceding line. Refuse rather
                    // than guess that a different-looking line starts a separate unit.
                    Err(Fallback::Unsupported)
                }
            }
            Block::Fence {
                start,
                marker,
                width,
            } => {
                check_size(start, end)?;
                if fence_close(line, marker, width) {
                    self.block = Block::Idle;
                    self.emit(start, end, Kind::FencedCode)?;
                }
                Ok(())
            }
            Block::NeedTableDelimiter { start, columns } => {
                if table_columns(line, delimiter) != Some(columns) {
                    return Err(Fallback::Unsupported);
                }
                check_size(start, end)?;
                self.block = Block::Table {
                    start,
                    end,
                    columns,
                };
                Ok(())
            }
            Block::Table {
                start,
                end: prev,
                columns,
            } => {
                if blank {
                    self.block = Block::Idle;
                    self.emit(start, prev, Kind::Table)
                } else if table_columns(line, literal) == Some(columns) {
                    check_size(start, end)?;
                    self.block = Block::Table {
                        start,
                        end,
                        columns,
                    };
                    Ok(())
                } else {
                    // GFM may accept lazy or irregular rows. They are deliberately out of scope.
                    Err(Fallback::Unsupported)
                }
            }
            Block::List {
                start,
                end: prev,
                after_blank,
            } => {
                if blank {
                    self.block = Block::List {
                        start,
                        end: prev,
                        after_blank: true,
                    };
                } else if list_item(line) {
                    if after_blank {
                        return Err(Fallback::Unsupported); // possibly one loose list
                    }
                    check_size(start, end)?;
                    self.block = Block::List {
                        start,
                        end,
                        after_blank: false,
                    };
                } else if after_blank {
                    self.emit(start, prev, Kind::TightList)?;
                    self.block = Block::Idle;
                    return self.start_block(line, at, end);
                } else {
                    // Includes lazy continuation and indented/nested content.
                    return Err(Fallback::Unsupported);
                }
                Ok(())
            }
        }
    }

    fn start_block(&mut self, line: &str, start: u64, end: u64) -> Result<(), Fallback> {
        if line.bytes().all(|b| matches!(b, b' ' | b'\t')) {
            return Ok(());
        }
        check_size(start, end)?;
        if let Some((marker, width)) = fence_open(line) {
            self.block = Block::Fence {
                start,
                marker,
                width,
            };
        } else if let Some((level, title)) = heading(line) {
            self.emit(start, end, Kind::Heading)?;
            if let Some(outline) = &mut self.outline {
                outline.heading(start, level, title);
            }
        } else if let Some(columns) = table_columns(line, literal) {
            self.block = Block::NeedTableDelimiter { start, columns };
        } else if list_item(line) {
            self.block = Block::List {
                start,
                end,
                after_blank: false,
            };
        } else if plain_line(line) {
            self.block = Block::Body { start, end };
        } else {
            return Err(Fallback::Unsupported);
        }
        Ok(())
    }

    fn emit(&mut self, start: u64, end: u64, kind: Kind) -> Result<(), Fallback> {
        check_size(start, end)?;
        if self.units.len() == MAX_UNITS {
            return Err(Fallback::IndexBudget);
        }
        self.units.push(Unit {
            range: start..end,
            kind,
        });
        Ok(())
    }

    pub fn finish(self) -> Plan {
        self.finish_with_outline().0
    }

    /// Display metadata is optional. Its memory budget must not disable an otherwise
    /// safely planned continuous document. An incompatible source has no outline.
    pub fn finish_with_outline(mut self) -> (Plan, Option<Outline>) {
        if let Some(why) = self.fallback {
            return (Plan::Compatibility(why), None);
        }
        if self.cursor != self.expected_end {
            return (Plan::Compatibility(Fallback::Coverage), None);
        }
        if !self.line.is_empty()
            && let Err(why) = self.flush_line()
        {
            return (Plan::Compatibility(why), None);
        }
        let end = match self.block {
            Block::Idle => Ok(()),
            Block::Body { start, end } => self.emit(start, end, Kind::Paragraph),
            Block::Table { start, end, .. } => self.emit(start, end, Kind::Table),
            Block::List { start, end, .. } => self.emit(start, end, Kind::TightList),
            Block::NeedTableDelimiter { .. } => Err(Fallback::Unsupported),
            Block::Fence { .. } => Err(Fallback::OpenFence),
        };
        match end {
            Ok(()) => (Plan::Ready(self.units), self.outline.map(|outline| outline.index)),
            Err(why) => (Plan::Compatibility(why), None),
        }
    }
}

fn check_size(start: u64, end: u64) -> Result<(), Fallback> {
    if end - start > MAX_UNIT_BYTES as u64 {
        return Err(Fallback::UnitBudget);
    }
    Ok(())
}

// Intentionally limited to text without known nonlocal inline constructs. In
// particular a reference, HTML block, raw URL, math or inline-code delimiter exits.
fn literal(text: &str) -> bool {
    !text.is_empty()
        && !text.contains("://")
        && !text
            .as_bytes()
            .windows(4)
            .any(|w| w.eq_ignore_ascii_case(b"www."))
        && !text.chars().any(|c| {
            c.is_control()
                || matches!(
                    c,
                    '[' | ']'
                        | '<'
                        | '>'
                        | '*'
                        | '_'
                        | '`'
                        | '~'
                        | '#'
                        | '\\'
                        | '|'
                        | '$'
                        | '@'
                        | '&'
                        | '{'
                        | '}'
                        | '^'
                )
        })
}

fn plain_line(text: &str) -> bool {
    text.chars().next().is_some_and(char::is_alphabetic) && literal(text)
}

fn list_item(text: &str) -> bool {
    text.strip_prefix("- ").is_some_and(plain_line)
}

fn heading(text: &str) -> Option<(u8, &str)> {
    let n = prefix_width(text.as_bytes(), b'#');
    if !(1..=6).contains(&n) { return None; }
    let title = text[n..].strip_prefix(' ')?;
    plain_line(title).then_some((n as u8, title))
}

fn prefix_width(bytes: &[u8], marker: u8) -> usize {
    bytes.iter().take_while(|&&b| b == marker).count()
}

fn fence_open(text: &str) -> Option<(u8, usize)> {
    let marker = *text.as_bytes().first()?;
    if !matches!(marker, b'`' | b'~') {
        return None;
    }
    let width = prefix_width(text.as_bytes(), marker);
    let info = text[width..].trim_matches([' ', '\t']);
    (width >= 3
        && info
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'_')))
    .then_some((marker, width))
}

fn fence_close(text: &str, marker: u8, width: usize) -> bool {
    let indent = prefix_width(text.as_bytes(), b' ');
    if indent > 3 {
        return false;
    }
    let rest = &text[indent..];
    let count = prefix_width(rest.as_bytes(), marker);
    count >= width && rest[count..].bytes().all(|b| matches!(b, b' ' | b'\t'))
}

fn table_columns(text: &str, check: fn(&str) -> bool) -> Option<usize> {
    let interior = text.strip_prefix('|')?.strip_suffix('|')?;
    let mut columns = 0;
    for cell in interior.split('|') {
        columns += 1;
        if columns > MAX_COLUMNS || !check(cell.trim_matches([' ', '\t'])) {
            return None;
        }
    }
    (columns >= 2).then_some(columns)
}

fn delimiter(cell: &str) -> bool {
    let cell = cell.strip_prefix(':').unwrap_or(cell);
    let cell = cell.strip_suffix(':').unwrap_or(cell);
    cell.len() >= 3 && cell.bytes().all(|b| b == b'-')
}

#[cfg(test)]
#[path = "semantic_windows_tests.rs"]
mod tests;

#[cfg(test)]
mod outline_metadata_tests {
    use super::*;

    #[test]
    fn uses_the_validated_units_and_late_compatibility_never_publishes_titles() {
        let text = "# Intro\n\n````text\n### Not a heading\n````\n\n## 最后一节";
        let base = 3;
        let mut scan = Scan::for_range_with_outline(base..base + text.len() as u64);
        // The live pager may complete a heading only on the next chunk.
        let mid = text.find("Intro").unwrap() + 2;
        scan.push(base, &text[..mid]).unwrap();
        scan.push(base + mid as u64, &text[mid..]).unwrap();
        let (plan, outline) = scan.finish_with_outline();
        assert!(matches!(plan, Plan::Ready(ref units) if units.len() == 3));
        let Some(Outline::Complete(outline)) = outline else { panic!("missing outline") };
        assert_eq!(outline.len(), 2);
        assert_eq!(outline[0].byte, base);
        assert_eq!(outline[0].title.as_ref(), "Intro");
        assert_eq!(outline[1].byte, base + text.find("## 最后一节").unwrap() as u64);
        assert_eq!(outline[1].level, 2);

        let text = "# Intro\n\n[late reference]: ./not-opened.md\n";
        let mut rejected = Scan::for_range_with_outline(0..text.len() as u64);
        assert!(rejected.push(0, text).is_err());
        assert!(matches!(rejected.finish_with_outline(), (Plan::Compatibility(_), None)));
    }

    #[test]
    fn optional_bounded_outline_can_fail_without_disabling_continuous_units() {
        let text = format!("# A{}\n", "y".repeat(MAX_OUTLINE_TITLE_BYTES));
        let mut scan = Scan::for_range_with_outline(0..text.len() as u64);
        scan.push(0, &text).unwrap();
        assert!(matches!(
            scan.finish_with_outline(),
            (Plan::Ready(ref units), Some(Outline::BudgetExceeded)) if units.len() == 1
        ));
        let mut ordinary = Scan::for_range(0..text.len() as u64);
        ordinary.push(0, &text).unwrap();
        assert!(matches!(ordinary.finish_with_outline(), (Plan::Ready(_), None)));
    }
}
