//! Process one complete parser root at a time. Reject the whole root on ambiguity.
use super::structures::{SourceLines, Token, certified};
use super::{Hidden, MAX_SOURCE_BYTES, Projection, RawBlock, RawKind, Refusal, Run, Style};
use crate::wysiwyg_projection::editing_options;
use pulldown_cmark::{Event, Parser};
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
        Self::parse_mode(source, super::RowMode::Native)
    }
    /// If final layout cannot locate the controls, render original Markdown for
    /// whole structural containers rather than letting an invisible checkbox edit.
    pub fn with_verbatim_rows(source: &str) -> Result<Self, Refusal> {
        Self::parse_mode(source, super::RowMode::Verbatim)
    }
    pub fn reproject(&self, source: &str) -> Result<Self, Refusal> {
        Self::parse_mode(source, self.row_mode)
    }
    fn parse_mode(source: &str, row_mode: super::RowMode) -> Result<Self, Refusal> {
        if source.len() > MAX_SOURCE_BYTES {
            return Err(Refusal::Limit);
        }
        let rows = SourceLines::new(source);
        let (mut hidden, mut styles, mut lines, mut raw_blocks) = (vec![], vec![], vec![], vec![]);
        let mut depth = 0usize;
        let mut prev_end = 0;
        let mut tokens: Vec<Token<'_>> = vec![];
        for (event, r) in Parser::new_ext(source, editing_options()).into_offset_iter() {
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
                match certified(source, &rows, &tokens) {
                    Ok(block)
                        if !block.lines.is_empty()
                            && (matches!(row_mode, super::RowMode::Verbatim)
                                || block.lines.len()
                                    > super::MAX_STRUCTURAL_ROWS.saturating_sub(lines.len())) =>
                    {
                        raw_blocks.push(RawBlock {
                            range: tokens[0].1.clone(),
                            kind: super::structures::classify(&tokens[0].0),
                        });
                    }
                    Ok(mut block) => {
                        hidden.append(&mut block.hidden);
                        styles.append(&mut block.styles);
                        lines.append(&mut block.lines);
                    }
                    Err(kind) => raw_blocks.push(RawBlock {
                        range: tokens[0].1.clone(),
                        kind,
                    }),
                }
                tokens.clear();
            }
        }
        mark_gap(source, prev_end..source.len(), &mut raw_blocks);
        let mut p = Self {
            row_mode,
            lines: vec![],
            raw_blocks: vec![],
            hidden: vec![],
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
        for mut line in lines {
            line.body_start = p.to_display(line.body_start);
            line.body_end = p.to_display(line.body_end);
            p.lines.push(line);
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
        Ok(p)
    }
}
