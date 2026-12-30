//! Process one complete parser root at a time. Reject the whole root on ambiguity.
use super::structures::{SourceLines, Token, certified};
use super::{
    BlockRoot, Hidden, MAX_SOURCE_BYTES, Projection, RawBlock, RawKind, Refusal, RootKind, Run,
    Style,
};
use crate::wysiwyg_projection::editing_options;
use pulldown_cmark::{Event, Parser, Tag};
/// Pulldown omits reference definitions from its event stream. Mark nonblank
/// gaps as source too rather than pretending they are editable rendered text.
fn mark_gap(source: &str, range: std::ops::Range<usize>, raw: &mut Vec<RawBlock>) {
    if let Some(s) = source.get(range.clone()) {
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            let start = range.start + (s.len() - s.trim_start().len());
            raw.push(RawBlock {
                range: start..start + trimmed.len(),
                kind: RawKind::Gap,
            });
        }
    }
}

impl Projection {
    pub fn parse(source: &str) -> Result<Self, Refusal> {
        Self::parse_mode(source, super::RowMode::Native, None)
    }
    /// If final layout cannot locate the controls, render original Markdown for
    /// whole structural containers rather than letting an invisible checkbox edit.
    pub fn with_verbatim_rows(source: &str) -> Result<Self, Refusal> {
        Self::parse_mode(source, super::RowMode::Verbatim, None)
    }
    pub fn parse_with_tables(source: &str, resolve: super::TableResolver) -> Result<Self, Refusal> {
        Self::parse_mode(source, super::RowMode::Native, Some(resolve))
    }
    pub fn reproject(&self, source: &str) -> Result<Self, Refusal> {
        Self::parse_mode(source, self.row_mode, self.table_resolver)
    }
    fn parse_mode(
        source: &str,
        row_mode: super::RowMode,
        table_resolver: Option<super::TableResolver>,
    ) -> Result<Self, Refusal> {
        if source.len() > MAX_SOURCE_BYTES {
            return Err(Refusal::Limit);
        }
        let rows = SourceLines::new(source);
        let raw_math_ranges=super::math::suspected_display_ranges(source);
        let (parser_source,masked_math)=super::math::masked_split_formulas(
            source, &rows, &raw_math_ranges,
            table_resolver.is_some() && matches!(row_mode, super::RowMode::Native),
        );
        let mut masked_math=masked_math.into_iter().peekable();
        let (mut hidden, mut styles, mut lines, mut raw_blocks) = (vec![], vec![], vec![], vec![]);
        let (mut roots, mut items, mut codes) = (vec![], vec![], vec![]);
        let mut inline_marks = vec![];
        let mut references = vec![];
        let mut tables = Vec::<super::TableObject>::new();
        let mut images = Vec::<super::ImageObject>::new();
        let mut math_objects=Vec::<super::MathObject>::new();
        let mut diagram_objects = Vec::<super::DiagramObject>::new();
        let mut diagram_diagnostics = Vec::new();
        let mut diagram_diagnostics_omitted = 0usize;
        let mut math_diagnostics=Vec::new();
        let mut math_diagnostics_omitted=0usize;
        let mut image_diagnostics=Vec::new();
        let mut image_diagnostics_omitted=0usize;
        let mut table_cells = 0usize;
        let mut table_diagnostics=Vec::new();
        let mut table_diagnostics_omitted=0usize;
        let mut depth = 0usize;
        let mut prev_end = 0;
        let mut tokens: Vec<Token<'_>> = vec![];
        for (event, r) in Parser::new_ext(parser_source.as_ref(), editing_options()).into_offset_iter() {
            if tokens.is_empty() {
                mark_gap(source, prev_end..r.start, &mut raw_blocks);
                prev_end = r.end;
            }
            match &event {
                Event::Start(_) => depth += 1,
                Event::End(_) => depth = depth.checked_sub(1).ok_or(Refusal::Structural)?,
                _ => {}
            }
            tokens.push((event, r));
            if depth == 0 {
                let source_range = tokens[0].1.clone();
                let kind = match &tokens[0].0 {
                    Event::Start(Tag::Paragraph) => RootKind::Paragraph,
                    Event::Start(Tag::List(_)) => RootKind::List,
                    other => RootKind::Other(super::structures::classify(other)),
                };
                let mut supported = false;
                use super::{MathDiagnostic,MathProjectionReason as MathWhy,MAX_MATH_DIAGNOSTICS};
                // The same-byte masked parser has proved a single isolated
                // placeholder root, all other event/range identities exact.
                // Project the original complete source span, not the marker.
                if masked_math.peek().is_some_and(|m|m.source.start==source_range.start){
                    let m=masked_math.next().ok_or(Refusal::Structural)?;
                    let root=m.root.clone();
                    let reason=if !matches!(row_mode,super::RowMode::Native){MathWhy::Verbatim}
                      else if math_objects.len()>=super::MAX_MATH_OBJECTS{MathWhy::Limits}
                      else{MathWhy::Native};
                    if math_diagnostics.len()<MAX_MATH_DIAGNOSTICS{
                        math_diagnostics.push(MathDiagnostic{offset:root.start,bytes:root.len(),reason});
                    }else{math_diagnostics_omitted+=1;}
                    if reason==MathWhy::Native{hidden.push((m.hidden.clone(),true));math_objects.push(m);supported=true;}
                    else{raw_blocks.push(RawBlock{range:root.clone(),kind:RawKind::Math});}
                    prev_end=root.end;
                    roots.push(BlockRoot{source:root,kind:RootKind::Paragraph,supported});
                    tokens.clear();continue
                }
                let intersects_math = |root:&std::ops::Range<usize>| {
                    let i=raw_math_ranges.partition_point(|r|r.end<=root.start);
                    raw_math_ranges.get(i).is_some_and(|r|r.start<root.end)
                };
                let unproved_math_range=intersects_math(&source_range);
                let formula_tokens=super::math::formula_token(&tokens);
                let mut formula=None;
                if formula_tokens||unproved_math_range {
                    let result=if !matches!(row_mode,super::RowMode::Native){Err(MathWhy::Verbatim)}
                    else if math_objects.len()>=super::MAX_MATH_OBJECTS{Err(MathWhy::Limits)}
                    else{super::math::certified(source,&rows,&tokens)};
                    let reason=match result{Ok(m)=>{formula=Some(m);MathWhy::Native},Err(e)=>e};
                    if math_diagnostics.len()<MAX_MATH_DIAGNOSTICS{
                        math_diagnostics.push(MathDiagnostic{offset:source_range.start,bytes:source_range.len(),reason});
                    }else{math_diagnostics_omitted+=1;}
                }
                let force_math_raw=unproved_math_range||formula_tokens&&matches!(tokens[0].0,
                    Event::Start(Tag::Paragraph|Tag::CodeBlock(_)));
                use super::{DiagramDiagnostic, DiagramProjectionReason as DiagramWhy, MAX_DIAGRAM_DIAGNOSTICS};
                let diagram_token = super::diagram::diagram_token(&tokens);
                let mut diagram = None;
                if diagram_token {
                    let result = if !matches!(row_mode, super::RowMode::Native) {
                        Err(DiagramWhy::Verbatim)
                    } else if diagram_objects.len() >= super::MAX_DIAGRAM_OBJECTS {
                        Err(DiagramWhy::Limits)
                    } else {
                        super::diagram::certified(source, &rows, &tokens)
                    };
                    let reason = match result {
                        Ok(d) => { diagram = Some(d); DiagramWhy::Native }
                        Err(reason) => reason,
                    };
                    if diagram_diagnostics.len() < MAX_DIAGRAM_DIAGNOSTICS {
                        diagram_diagnostics.push(DiagramDiagnostic {
                            offset: source_range.start, bytes: source_range.len(), reason,
                        });
                    } else {
                        diagram_diagnostics_omitted += 1;
                    }
                }
                use super::{TableDiagnostic,TableProjectionReason as Why,MAX_TABLE_DIAGNOSTICS};
                let mut table=None;
                if let Event::Start(Tag::Table(align))=&tokens[0].0 {
                    let result=if !matches!(row_mode,super::RowMode::Native){Err(Why::Verbatim)}
                    else if tables.len()>=super::MAX_TABLE_OBJECTS{Err(Why::Limits)}
                    else if let Some(resolve)=table_resolver{
                        super::table::certified(source, parser_source.as_ref(), &tokens, resolve).and_then(|t|{
                            if t.cell_count()<=super::MAX_TABLE_NATIVE_CELLS.saturating_sub(table_cells){Ok(t)}else{Err(Why::Limits)}
                        })
                    }else{Err(Why::NoResolver)};
                    let reason=match result{Ok(t)=>{table=Some(t);Why::Native},Err(e)=>e};
                    let rows=tokens.iter().filter(|(e,_)|matches!(e,Event::Start(Tag::TableHead|Tag::TableRow))).count();
                    if table_diagnostics.len()<MAX_TABLE_DIAGNOSTICS{
                        table_diagnostics.push(TableDiagnostic{offset:source_range.start,bytes:source_range.len(),rows,columns:align.len(),reason});
                    }else{table_diagnostics_omitted+=1;}
                }
                let mut image=None;
                use super::{ImageDiagnostic,ImageProjectionReason as ImageWhy,MAX_IMAGE_DIAGNOSTICS};
                if tokens.iter().any(|(e,_)|matches!(e,Event::Start(Tag::Image{..}))){
                    let result=if !matches!(row_mode,super::RowMode::Native){Err(ImageWhy::Verbatim)}
                    else if images.len()>=super::MAX_IMAGE_OBJECTS{Err(ImageWhy::Limits)}
                    else{super::image::certified(source,&rows,&tokens)};
                    let reason=match result{Ok(i)=>{image=Some(i);ImageWhy::Native},Err(e)=>e};
                    if image_diagnostics.len()<MAX_IMAGE_DIAGNOSTICS{
                        image_diagnostics.push(ImageDiagnostic{offset:source_range.start,bytes:source_range.len(),reason});
                    }else{image_diagnostics_omitted+=1;}
                }
                if let Some(m)=formula {
                    supported=true;
                    hidden.push((m.hidden.clone(),true));
                    math_objects.push(m);
                } else if force_math_raw {
                    raw_blocks.push(RawBlock{range:source_range.clone(),kind:RawKind::Math});
                } else if let Some(d) = diagram {
                    supported = true;
                    hidden.push((d.hidden.clone(), true));
                    diagram_objects.push(d);
                } else if diagram_token {
                    // A nested/unclosed/ambiguous diagram fence must not be
                    // mistaken for editable native code or inner structure.
                    raw_blocks.push(RawBlock { range: source_range.clone(), kind: RawKind::Mermaid });
                } else if let Some(i)=image{
                    supported=true;
                    hidden.push((i.hidden.clone(),true));
                    images.push(i);
                } else if let Some(t) = table {
                    supported = true;
                    table_cells += t.cell_count();
                    hidden.push((t.hidden.clone(), true));
                    tables.push(t);
                } else {
                    match certified(source, &rows, &tokens) {
                        Ok(block)
                            if !block.lines.is_empty()
                                && (matches!(row_mode, super::RowMode::Verbatim)
                                    || block.lines.len()
                                        > super::MAX_STRUCTURAL_ROWS
                                            .saturating_sub(lines.len())) =>
                        {
                            raw_blocks.push(RawBlock {
                                range: tokens[0].1.clone(),
                                kind: super::structures::classify(&tokens[0].0),
                            });
                        }
                        Ok(block)
                            if !block.codes.is_empty()
                                && codes.len() >= super::MAX_STRUCTURAL_ROWS =>
                        {
                            raw_blocks.push(RawBlock {
                                range: tokens[0].1.clone(),
                                kind: RawKind::Code,
                            });
                        }
                        Ok(mut block) => {
                            supported = true;
                            items.append(&mut block.items);
                            codes.append(&mut block.codes);
                            hidden.append(&mut block.hidden);
                            styles.append(&mut block.styles);
                            inline_marks.append(&mut block.inline_marks);
                            references.append(&mut block.references);
                            lines.append(&mut block.lines);
                        }
                        Err(kind) => raw_blocks.push(RawBlock {
                            range: tokens[0].1.clone(),
                            kind,
                        }),
                    }
                }
                roots.push(BlockRoot {
                    source: source_range,
                    kind,
                    supported,
                });
                tokens.clear();
            }
        }
        if masked_math.next().is_some(){return Err(Refusal::Structural)}
        mark_gap(source, prev_end..source.len(), &mut raw_blocks);
        let mut p = Self {
            row_mode,
            table_resolver,
            tables: vec![],
            images:vec![],
            inline_images:vec![],
            math_objects:vec![],
            diagram_objects: vec![],
            diagram_diagnostics,
            diagram_diagnostics_omitted,
            math_diagnostics,
            math_diagnostics_omitted,
            image_diagnostics,
            image_diagnostics_omitted,
            table_diagnostics,
            table_diagnostics_omitted,
            roots,
            items,
            lines: vec![],
            code_blocks: vec![],
            raw_blocks: vec![],
            hidden: vec![],
            inline_marks,
            references,
            runs: vec![],
            visible: String::with_capacity(source.len()),
        };
        let mut pos = 0;
        for (range, open) in hidden {
            p.visible
                .push_str(source.get(pos..range.start).ok_or(Refusal::Boundary)?);
            pos = range.end;
            p.hidden.push(Hidden {
                source: range,
                at: p.visible.len(),
                open,
            });
        }
        p.visible
            .push_str(source.get(pos..).ok_or(Refusal::Boundary)?);
        // Each reference retained a carrier of exactly the decoded scalar's
        // UTF-8 width. Replacing it cannot shift any source/display offset.
        for r in &p.references {
            let end = p.to_display(r.source.end);
            let start = end.checked_sub(r.value.len_utf8()).ok_or(Refusal::Structural)?;
            p.visible.replace_range(start..end, r.value.encode_utf8(&mut [0; 4]));
        }
        let display_rows = SourceLines::new(&p.visible);
        for mut line in lines {
            line.body_start = p.to_display(line.body_start);
            line.body_end = p.to_display(line.body_end);
            line.display_row = display_rows.row(line.body_start);
            let bounds = display_rows.bounds(&p.visible, line.display_row);
            if line.body_start < bounds.start
                || line.body_end > bounds.end
                || line.body_start > line.body_end
                || p.lines
                    .last()
                    .is_some_and(|prev| prev.display_row >= line.display_row)
            {
                return Err(Refusal::Structural);
            }
            p.lines.push(line);
        }
        for mut code in codes {
            code.visible = p.to_display(code.body.start)..p.to_display(code.body.end);
            code.display_rows =
                display_rows.row(code.visible.start)..display_rows.row(code.visible.end) + 1;
            if p.visible.get(code.visible.clone()) != source.get(code.body.clone())
                || p.code_blocks
                    .last()
                    .is_some_and(|prev| prev.display_rows.end > code.display_rows.start)
                || p.lines
                    .iter()
                    .any(|line| code.display_rows.contains(&line.display_row))
            {
                return Err(Refusal::Structural);
            }
            p.code_blocks.push(code);
        }
        for mut t in tables {
            t.anchor = p.to_display(t.hidden.start);
            t.display_row = display_rows.row(t.anchor);
            let b = display_rows.bounds(&p.visible, t.display_row);
            if b.start != t.anchor
                || b.end != t.anchor
                || p.lines.iter().any(|l| l.display_row == t.display_row)
                || p.code_blocks
                    .iter()
                    .any(|c| c.display_rows.contains(&t.display_row))
                || p.tables
                    .last()
                    .is_some_and(|old| old.display_row >= t.display_row)
            {
                return Err(Refusal::Structural);
            }
            p.tables.push(t);
        }
        for mut i in images{
            i.anchor=p.to_display(i.hidden.start);
            i.display_row=display_rows.row(i.anchor);
            let b=display_rows.bounds(&p.visible,i.display_row);
            if b.start!=i.anchor||b.end!=i.anchor
                || p.lines.iter().any(|l|l.display_row==i.display_row)
                || p.code_blocks.iter().any(|c|c.display_rows.contains(&i.display_row))
                || p.tables.iter().any(|t|t.display_row==i.display_row)
                || p.images.last().is_some_and(|old|old.display_row>=i.display_row){
                return Err(Refusal::Structural)
            }
            p.images.push(i);
        }
        for mut m in math_objects{
            m.anchor=p.to_display(m.hidden.start);
            m.display_row=display_rows.row(m.anchor);
            let b=display_rows.bounds(&p.visible,m.display_row);
            if b.start!=m.anchor||b.end!=m.anchor
                ||p.lines.iter().any(|l|l.display_row==m.display_row)
                ||p.code_blocks.iter().any(|c|c.display_rows.contains(&m.display_row))
                ||p.tables.iter().any(|t|t.display_row==m.display_row)
                ||p.images.iter().any(|i|i.display_row==m.display_row)
                ||p.math_objects.last().is_some_and(|old|old.display_row>=m.display_row){
                return Err(Refusal::Structural)
            }
            p.math_objects.push(m);
        }
        for mut d in diagram_objects {
            d.anchor = p.to_display(d.hidden.start);
            d.display_row = display_rows.row(d.anchor);
            let b = display_rows.bounds(&p.visible, d.display_row);
            if b.start != d.anchor || b.end != d.anchor
                || p.lines.iter().any(|l| l.display_row == d.display_row)
                || p.code_blocks.iter().any(|c| c.display_rows.contains(&d.display_row))
                || p.tables.iter().any(|t| t.display_row == d.display_row)
                || p.images.iter().any(|i| i.display_row == d.display_row)
                || p.math_objects.iter().any(|m| m.display_row == d.display_row)
                || p.diagram_objects.last().is_some_and(|old| old.display_row >= d.display_row)
            {
                return Err(Refusal::Structural);
            }
            p.diagram_objects.push(d);
        }
        for block in raw_blocks {
            let a = p.to_display(block.range.start);
            let mut b = p.to_display(block.range.end);
            while b > a && matches!(p.visible.as_bytes().get(b - 1), Some(b'\r' | b'\n')) {
                b -= 1;
            }
            if b > a {
                p.raw_blocks.push(RawBlock {
                    range: a..b,
                    kind: block.kind,
                });
            }
        }
        for r in styles {
            let a = p.to_display(r.range.start);
            let mut b = p.to_display(r.range.end);
            if matches!(r.style, Style::Heading(_)) {
                while b > a && matches!(p.visible.as_bytes().get(b - 1), Some(b'\r' | b'\n')) {
                    b -= 1;
                }
            }
            if b > a {
                p.runs.push(Run {
                    range: a..b,
                    style: r.style,
                });
            }
        }
        p.inline_images=super::image::inline_images(source,&p);
        Ok(p)
    }
}
