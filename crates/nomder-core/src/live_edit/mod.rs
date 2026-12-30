//! Disposable, exact source/display views; this module cannot save user files.
//! In W1 one bounded full-document view can later be replaced by windowed blocks.
use std::ops::Range;

pub const MAX_SOURCE_BYTES: usize = 256 * 1024;
/// Beyond this many mounted structural rows, subsequent complete containers
/// stay verbatim source; do not hide thousands of controls we cannot mount.
pub const MAX_STRUCTURAL_ROWS: usize = 2048;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
/// Exact native inline grammar certificate; never inferred from paint runs.
#[derive(Clone, Debug, PartialEq, Eq)]
struct InlineMark {
    source: Range<usize>,
    open: Range<usize>,
    close: Range<usize>,
    style: Style,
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
    Mermaid,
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
    table_resolver: Option<TableResolver>,
    pub tables: Vec<TableObject>,
    pub images: Vec<ImageObject>,
    /// Inline images painted over their literal spelling in rich blocks.
    pub inline_images: Vec<InlineImage>,
    pub math_objects: Vec<MathObject>,
    pub diagram_objects: Vec<DiagramObject>,
    pub diagram_diagnostics: Vec<DiagramDiagnostic>,
    pub diagram_diagnostics_omitted: usize,
    pub math_diagnostics: Vec<MathDiagnostic>,
    pub math_diagnostics_omitted: usize,
    pub image_diagnostics: Vec<ImageDiagnostic>,
    pub image_diagnostics_omitted: usize,
    pub table_diagnostics: Vec<TableDiagnostic>,
    pub table_diagnostics_omitted: usize,
    // Only parser-certified relationships, attached to the same transient lens.
    // These are source positions, not identities inferred from rendered labels.
    roots: Vec<BlockRoot>,
    items: Vec<ListItem>,
    /// Parser-certified structural rows. Markers belong to the view, not editable bytes.
    pub lines: Vec<StructuralLine>,
    /// Exact, top-level fenced code body certificates in this disposable view.
    pub code_blocks: Vec<CodeBlock>,
    row_mode: RowMode,
    pub raw_blocks: Vec<RawBlock>,
    hidden: Vec<Hidden>,
    references: Vec<character_reference::Reference>,
    inline_marks: Vec<InlineMark>,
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
    /// Code-body changes are written byte-for-byte, even with CRLF.
    pub exact_code: bool,
}

/// Coordinates for a native row adornment. Source and display are deliberately distinct.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructuralLine {
    /// Canonical physical source row, used for list/task identity.
    pub row: usize,
    /// Physical LF row in Projection.visible, used only for native layout.
    pub display_row: usize,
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
/// Ephemeral presentation context of one parser-certified list row. The
/// group and parent refer to physical rows in this same projection, never
/// reusable IDs or canonical source edit permissions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListContext {
    pub row: usize,
    pub group_row: usize,
    pub parent_row: Option<usize>,
}
impl Projection {
    pub fn list_contexts(&self) -> Option<Vec<ListContext>> {
        let by_marker = |at| {
            self.items
                .binary_search_by_key(&at, |it| it.marker.start)
                .ok()
        };
        self.items
            .iter()
            .map(|it| {
                let group_row = self.items.get(by_marker(it.list)?)?.row;
                let parent_row = match it.parent {
                    Some(at) => Some(self.items.get(by_marker(at)?)?.row),
                    None => None,
                };
                if group_row > it.row || parent_row.is_some_and(|row| row >= it.row) {
                    return None;
                }
                Some(ListContext {
                    row: it.row,
                    group_row,
                    parent_row,
                })
            })
            .collect()
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RootKind {
    Paragraph,
    List,
    Other(RawKind),
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct BlockRoot {
    source: Range<usize>,
    kind: RootKind,
    supported: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct ListItem {
    row: usize,
    // Includes leading spaces and all hidden marker bytes (also a task state).
    prefix: Range<usize>,
    // Starts at the actual parser item delimiter; excludes leading spaces.
    marker: Range<usize>,
    // CommonMark content column, measured before an optional task checkbox.
    content_width: usize,
    // The first item marker of this parser list, and the owning parent item.
    list: usize,
    parent: Option<usize>,
    extent: Range<usize>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StructuralEdit {
    Enter,
    Backspace,
    Delete,
    Cut,
    Indent,
    Outdent,
}
/// A completely validated source snapshot transaction. The source owner must
/// still check editor/model/revision/epoch and match the exact preimage and
/// selection immediately before committing it as one undo step.
#[derive(Debug)]
pub struct StructuralChange {
    pub expected: String,
    pub source_before: (usize, usize),
    pub candidate: String,
    pub source_after: (usize, usize),
    pub next: Projection,
}
mod boundary;
mod table;
mod image;
mod body_object;
pub use body_object::{BodyClass, BodyObject};
mod diagram;
pub use diagram::{DiagramDiagnostic, DiagramKind, DiagramObject, DiagramProjectionReason, MAX_DIAGRAM_BODY, MAX_DIAGRAM_OBJECTS, MAX_DIAGRAM_DIAGNOSTICS, diagram_draft_body};
mod math;
pub use math::{MathObject,MathKind,MathDiagnostic,MathProjectionReason,MAX_MATH_BODY,MAX_MATH_OBJECTS,MAX_MATH_DIAGNOSTICS,draft_body};
pub use image::{InlineImage,ImageObject,ImageDiagnostic,ImageProjectionReason,MAX_IMAGE_OBJECTS,MAX_IMAGE_DIAGNOSTICS};
mod inline_map;
pub use boundary::{DeleteBlocker, cell_literal::CellLiteral, CellChange, TableActionChange, LineBreak, LineBreakKind, LineEnding};
pub use table::{
    CellAddress, CellLens, MAX_TABLE_NATIVE_CELLS, MAX_TABLE_NATIVE_COLUMNS, MAX_TABLE_OBJECTS,
    TableObject, TableResolver, TableDiagnostic, TableProjectionReason, MAX_TABLE_DIAGNOSTICS,
};
mod code;
pub use code::CodeBlock;
mod mapping;
mod character_reference;
mod parse;
mod structures;
#[cfg(test)]
mod tests;
mod transaction;
mod literal_input;
mod inline_exit;
#[cfg(test)]
mod inline_exit_tests;

#[cfg(test)]
mod structure_tests;

#[cfg(test)]
mod boundary_tests;

#[cfg(test)]
mod code_tests;

#[cfg(test)]
mod image_tests;
#[cfg(test)]
mod math_tests;

#[cfg(test)]
mod diagram_tests;

#[cfg(test)]
mod newline_tests;

#[cfg(test)]
mod delete_intent_tests;

#[cfg(test)]
mod edit_command_tests;
#[cfg(test)]
mod literal_input_tests;
#[cfg(test)]
mod cross_block_delete_tests;
#[cfg(test)] mod code_block_delete_tests;
#[cfg(test)] mod object_delete_tests;

#[cfg(test)] mod raw_fallback_delete_tests;
#[cfg(test)] mod selection_delete_matrix_tests;

#[cfg(test)]
mod reference_delete_tests;
