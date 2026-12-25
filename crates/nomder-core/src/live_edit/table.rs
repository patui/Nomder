//! Source-certified, bounded native table objects. The object is display-only;
//! no cell or table string can become a second canonical document.
use super::{Projection, Refusal, Run, inline_map::InlineMap, structures::Token};
use crate::{
    table_edit::{self, Alignment, RawCell, RawRow, RawTable, Row},
};
use pulldown_cmark::{Event, Tag, TagEnd};
use std::ops::Range;

pub const MAX_TABLE_OBJECTS: usize = 16;
pub const MAX_TABLE_NATIVE_CELLS: usize = 512;
pub const MAX_TABLE_NATIVE_COLUMNS: usize = 16;
pub type TableResolver = fn(&str, usize) -> Option<RawTable>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableProjectionReason { Native, NoResolver, Grammar, Shape, Parser, InlineSpelling, Delimiter, InlineEvent, Offsets, Limits, Verbatim }
impl TableProjectionReason {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Native=>"native", Self::NoResolver=>"raw_no_resolver",
            Self::Grammar=>"raw_grammar", Self::Shape=>"raw_shape",
            Self::Parser=>"raw_parser", Self::InlineSpelling=>"raw_inline_spelling",
            Self::Delimiter=>"raw_delimiter", Self::InlineEvent=>"raw_inline_event",
            Self::Offsets=>"raw_offsets", Self::Limits=>"raw_limits", Self::Verbatim=>"raw_verbatim"
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableDiagnostic {
    pub offset: usize,
    pub bytes: usize,
    pub rows: usize,
    pub columns: usize,
    pub reason: TableProjectionReason,
}
pub const MAX_TABLE_DIAGNOSTICS:usize=32;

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
    pub(super) inline: Vec<InlineMap>,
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
    pub(super) map: InlineMap,
}
impl CellLens {
    pub fn visible(&self)->&str { &self.map.visible }
    pub fn is_verbatim(&self)->bool { self.map.verbatim }
    pub fn runs(&self)->&[Run] { &self.map.runs }
    pub fn to_display(&self,source_offset:usize)->Option<usize>{
        self.map.display(source_offset.checked_sub(self.window.start)?)
    }
}

impl TableObject {
    /// The exact previous certificate, for explicitly read-only recovery
    /// presentation during a transient canonical source/version replacement.
    /// Never authorize an edit or read new source through this old span.
    pub fn source_snapshot(&self) -> &str {
        &self.expected
    }

    pub(super) fn inline_map(&self,row:Row,column:usize)->Option<&InlineMap>{
        let cols=self.raw.alignment.len();
        self.cell(row,column)?;
        let index=match row{Row::Header=>0,Row::Body(i)=>i.checked_add(1)?};
        self.inline.get(index.checked_mul(cols)?.checked_add(column)?)
    }
    pub fn cell_visible(&self,row:Row,column:usize)->Option<&str>{
        Some(&self.inline_map(row,column)?.visible)
    }
    pub fn cell_runs(&self,row:Row,column:usize)->Option<&[Run]>{
        Some(&self.inline_map(row,column)?.runs)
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
    parser_witness: &str,
    tokens: &[Token<'_>],
    resolve: TableResolver,
) -> Result<TableObject,TableProjectionReason> {
    use TableProjectionReason as Why;
    let (Event::Start(Tag::Table(align)), root) = tokens.first().ok_or(Why::Parser)? else {
        return Err(Why::Parser);
    };
    // Prefer Rune's unchanged full-source certificate. Its conservative math
    // guard is document-wide. Only the caller's same-length, globally proven
    // outside-event witness may retry, and not one byte of this complete
    // parser table root may differ. The real RawTableSource and every cell
    // range/payload are still checked against the ORIGINAL source below.
    let raw = resolve(source, root.start).or_else(|| {
        if source == parser_witness
            || source.len() != parser_witness.len()
            || source.get(root.clone())? != parser_witness.get(root.clone())?
        {
            return None;
        }
        resolve(parser_witness, root.start)
    }).ok_or(Why::Grammar)?;
    table_edit::check_table(source, &raw).map_err(|e|match e{
        table_edit::Error::Budget=>Why::Limits,_=>Why::Shape
    })?;
    let last=raw.rows.last().unwrap_or(&raw.delimiter);
    let actual=raw.header.line.start..last.line.end;
    if align.is_empty()||align.len()>MAX_TABLE_NATIVE_COLUMNS
      ||(raw.rows.len()+1).checked_mul(align.len()).is_none_or(|n|n>MAX_TABLE_NATIVE_CELLS){
        return Err(Why::Limits)
    }
    if actual!=*root||raw.alignment.len()!=align.len()
      ||!raw.alignment.iter().zip(align).all(|(&a,&b)|matching_alignment(a,b))
      ||source.get(actual.clone()).ok_or(Why::Offsets)?.starts_with([' ','\t']){
        return Err(Why::Shape)
    }
    let mut i=1;
    let mut inline=Vec::new();
    let rows=std::iter::once((&raw.header,true)).chain(raw.rows.iter().map(|r|(r,false)));
    for (row,head) in rows {
        let(e,r)=tokens.get(i).ok_or(Why::Parser)?;i+=1;
        if r!=&row.line||!matches!((e,head),(Event::Start(Tag::TableHead),true)|(Event::Start(Tag::TableRow),false)){
            return Err(Why::Parser)
        }
        for cell in &row.cells{
            let(e,r)=tokens.get(i).ok_or(Why::Parser)?;i+=1;
            if !matches!(e,Event::Start(Tag::TableCell))||r!=&cell.raw{return Err(Why::Parser)}
            let start=i;
            loop{
                let(e,r)=tokens.get(i).ok_or(Why::Parser)?;
                if matches!(e,Event::End(TagEnd::TableCell)){
                    if r!=&cell.raw{return Err(Why::Offsets)}
                    inline.push(InlineMap::certified(source,cell.trimmed.clone(),&tokens[start..i])?);
                    i+=1;break
                }
                i+=1;
            }
        }
        let(e,r)=tokens.get(i).ok_or(Why::Parser)?;i+=1;
        if r!=&row.line||!matches!((e,head),(Event::End(TagEnd::TableHead),true)|(Event::End(TagEnd::TableRow),false)){
            return Err(Why::Parser)
        }
    }
    let(e,r)=tokens.get(i).ok_or(Why::Parser)?;
    if i+1!=tokens.len()||!matches!(e,Event::End(TagEnd::Table))||r!=root{return Err(Why::Parser)}
    let hidden=actual.start..last.content.end;
    if hidden.is_empty(){return Err(Why::Offsets)}
    Ok(TableObject{raw,expected:source.get(actual.clone()).ok_or(Why::Offsets)?.to_owned(),source:actual,hidden,anchor:0,display_row:0,inline})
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
            && self.images.len()==next.images.len()
            && self.images.iter().zip(&next.images).all(|(a,b)|
                a.anchor==b.anchor&&a.display_row==b.display_row&&a.source_snapshot()==b.source_snapshot()
                    &&a.alt==b.alt&&a.destination==b.destination&&a.title==b.title)
            && self.math_objects.len()==next.math_objects.len()
            && self.math_objects.iter().zip(&next.math_objects).all(|(a,b)|
                a.anchor==b.anchor&&a.display_row==b.display_row&&a.kind==b.kind
                    &&a.source_snapshot()==b.source_snapshot())
            && self.diagram_objects.len() == next.diagram_objects.len()
            && self.diagram_objects.iter().zip(&next.diagram_objects).all(|(a,b)|
                a.anchor == b.anchor && a.display_row == b.display_row && a.kind == b.kind
                    && a.source_snapshot() == b.source_snapshot())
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
    pub fn cell_lens(&self,address:CellAddress)->Option<CellLens>{
        let t=self.table(address.table_start)?;
        let cell=t.cell(address.row,address.column)?;
        let map=t.inline_map(address.row,address.column)?.clone();
        Some(CellLens{address,window:cell.trimmed.clone(),map})
    }
    pub(super) fn cell_lens_window(&self,raw:&str,address:CellAddress,window:Range<usize>,verbatim:bool)->Option<CellLens>{
        let t=self.table(address.table_start)?;
        let cell=t.cell(address.row,address.column)?;
        if window.start<cell.raw.start||window.end>cell.raw.end||window.start>window.end{return None}
        let text=raw.get(window.clone())?;
        let map=if verbatim || cell.trimmed.is_empty(){
            InlineMap::plain(text,verbatim)
        }else{
            if window.start>cell.trimmed.start||window.end<cell.trimmed.end{return None}
            let prefix=raw.get(window.start..cell.trimmed.start)?;
            let suffix=raw.get(cell.trimmed.end..window.end)?;
            if !prefix.bytes().chain(suffix.bytes()).all(|b|matches!(b,b' '|b'\t')){return None}
            t.inline_map(address.row,address.column)?.padded(prefix,suffix)
        };
        Some(CellLens{address,window,map})
    }
    /// Undo and Source can select literal marker bytes. In that case preserve
    /// the exact canonical selection with an explicitly read-only raw lens.
    pub fn cell_lens_at(&self,raw:&str,selection:(usize,usize))->Option<CellLens>{
        let(lo,hi)=(selection.0.min(selection.1),selection.0.max(selection.1));
        if !raw.is_char_boundary(lo)||!raw.is_char_boundary(hi){return None}
        let mut found=None;
        for t in &self.tables{
            if lo<t.source.start||hi>t.hidden.end{continue}
            for(row,r)in t.rows(){for(column,cell)in r.cells.iter().enumerate(){
                if cell.raw.start<=lo&&hi<=cell.raw.end{
                    if found.is_some(){return None}
                    let window=if cell.trimmed.is_empty(){lo..hi}else{cell.trimmed.start.min(lo)..cell.trimmed.end.max(hi)};
                    let address=CellAddress{table_start:t.source.start,row,column};
                    let mut lens=self.cell_lens_window(raw,address,window.clone(),false)?;
                    if self.cell_local_selection(raw,&lens,selection).is_err(){
                        lens=self.cell_lens_window(raw,address,window,true)?;
                    }
                    found=Some(lens);
                }
            }}
        }
        found
    }
    pub(super) fn validate_lens(&self,raw:&str,lens:&CellLens)->Result<(),Refusal>{
        let now=self.cell_lens_window(raw,lens.address,lens.window.clone(),lens.is_verbatim()).ok_or(Refusal::Stale)?;
        if now!=*lens{return Err(Refusal::Stale)}
        Ok(())
    }
    pub fn cell_selection(&self,raw:&str,lens:&CellLens,local:(usize,usize))->Result<(usize,usize),Refusal>{
        self.validate_lens(raw,lens)?;
        let(a,b)=lens.map.selection(local.0,local.1).ok_or(Refusal::Structural)?;
        let(a,b)=(a+lens.window.start,b+lens.window.start);
        if !raw.is_char_boundary(a)||!raw.is_char_boundary(b){return Err(Refusal::Boundary)}
        Ok((a,b))
    }
    pub fn cell_local_selection(&self,raw:&str,lens:&CellLens,canonical:(usize,usize))->Result<(usize,usize),Refusal>{
        if !raw.is_char_boundary(canonical.0)||!raw.is_char_boundary(canonical.1){return Err(Refusal::Boundary)}
        let a=lens.to_display(canonical.0).ok_or(Refusal::Boundary)?;
        let b=lens.to_display(canonical.1).ok_or(Refusal::Boundary)?;
        if self.cell_selection(raw,lens,(a,b))?!=canonical{return Err(Refusal::Structural)}
        Ok((a,b))
    }
}
