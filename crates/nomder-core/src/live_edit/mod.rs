//! Disposable, exact source/display views; this module cannot save user files.
//! In W1 one bounded full-document view can later be replaced by windowed blocks.
use std::ops::Range;

pub const MAX_SOURCE_BYTES: usize = 256 * 1024;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Heading(u8),
    Strong,
    Emphasis,
    Code,
    Strike,
}
#[derive(Clone, Debug)]
pub struct Run {
    pub range: Range<usize>,
    pub style: Style,
}
#[derive(Clone, Debug)]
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
#[derive(Clone, Debug)]
pub struct RawBlock {
    pub range: Range<usize>,
    pub kind: RawKind,
}
#[derive(Clone, Debug)]
pub struct Projection {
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

mod mapping;
mod parse;
#[cfg(test)]
mod tests;
mod transaction;
