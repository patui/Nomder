//! Disposable, exact source/display views; this module cannot save user files.
//! In W1 one bounded full-document view can later be replaced by windowed blocks.
use std::ops::Range;

pub const MAX_SOURCE_BYTES: usize = 256 * 1024;
/// Beyond this many mounted structural rows, subsequent complete containers
/// stay verbatim source; do not hide thousands of controls we cannot mount.
pub const MAX_STRUCTURAL_ROWS: usize = 2048;
#[derive(Clone, Copy, Debug)]
enum RowMode {
    Native,
    Verbatim,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Heading(u8),
    Strong,
    Emphasis,
    Code,
    Strike,
    Link,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub range: Range<usize>,
    pub style: Style,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Hidden {
    source: Range<usize>,
    at: usize,
    open: bool,
}
/// Domain classification, not user-facing text or a dispatch string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawKind {
    Code,
    Link,
    Image,
    List,
    Table,
    Quote,
    Html,
    Math,
    Rule,
    Gap,
    Syntax,
}
/// A block's original source spelling is visible; coordinates address the view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawBlock {
    pub range: Range<usize>,
    pub kind: RawKind,
}
#[derive(Clone, Debug)]
pub struct Projection {
    /// Parser-certified structural rows. Markers belong to the view, not editable bytes.
    pub lines: Vec<StructuralLine>,
    row_mode: RowMode,
    pub raw_blocks: Vec<RawBlock>,
    hidden: Vec<Hidden>,
    /// Styling uses visible UTF-8 coordinates, never canonical edit offsets.
    pub runs: Vec<Run>,
    pub visible: String,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    Limit,
    Boundary,
    Structural,
    Stale,
}
#[derive(Debug)]
pub struct Change {
    pub source: Range<usize>,
    pub replacement: String,
    pub next: Projection,
}

/// Coordinates for a native row adornment. Source and display are deliberately distinct.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructuralLine {
    pub row: usize,
    pub prefix: Range<usize>,
    pub body_start: usize,
    pub body_end: usize,
    pub level: usize,
    pub kind: LineKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LineKind {
    Bullet,
    Numbered { spelling: String },
    Task { checked: bool, state: usize },
    Quote,
    Rule,
}
mod mapping;
mod parse;
mod structures;
#[cfg(test)]
mod tests;
mod transaction;

#[cfg(test)]
mod structure_tests;
