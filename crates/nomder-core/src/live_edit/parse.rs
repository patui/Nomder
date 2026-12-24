//! Conservative, block-level parser for the W1 input window.
use super::{Hidden, MAX_SOURCE_BYTES, Projection, RawBlock, RawKind, Refusal, Run, Style};
use crate::wysiwyg_projection::{conceal_ranges, editing_options};
use pulldown_cmark::{Event, HeadingLevel, Parser, Tag};
fn raw_kind(event: &Event<'_>) -> RawKind {
    match event {
        Event::Start(Tag::CodeBlock(_)) => RawKind::Code,
        Event::Start(Tag::Link { .. }) => RawKind::Link,
        Event::Start(Tag::Image { .. }) => RawKind::Image,
        Event::Start(Tag::List(_)) => RawKind::List,
        Event::Start(Tag::Table(_)) => RawKind::Table,
        Event::Start(Tag::BlockQuote(_)) => RawKind::Quote,
        Event::Html(_) | Event::InlineHtml(_) | Event::Start(Tag::HtmlBlock) => RawKind::Html,
        Event::InlineMath(_) | Event::DisplayMath(_) => RawKind::Math,
        Event::Rule => RawKind::Rule,
        _ => RawKind::Syntax,
    }
}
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
        if source.len() > MAX_SOURCE_BYTES {
            return Err(Refusal::Limit);
        }
        let mut hidden = vec![];
        let mut styles = vec![];
        let mut depth = 0usize;
        let mut root = 0..0;
        let mut allowed = true;
        let mut runs = vec![];
        let mut raw_blocks = vec![];
        let mut prev_end = 0;
        let mut reason = RawKind::Syntax;
        for (event, r) in Parser::new_ext(source, editing_options()).into_offset_iter() {
            if depth == 0 && !matches!(event, Event::End(_)) {
                mark_gap(source, prev_end..r.start, &mut raw_blocks);
                prev_end = r.end;
                if !matches!(event, Event::Start(_)) {
                    raw_blocks.push(RawBlock {
                        range: r.clone(),
                        kind: raw_kind(&event),
                    });
                }
            }
            let event_kind = raw_kind(&event);
            if matches!(event, Event::Start(_)) {
                if depth == 0 {
                    root = r.clone();
                    allowed = true;
                    reason = RawKind::Syntax;
                    runs.clear();
                }
                depth += 1;
            }
            let style = match event {
                Event::Start(Tag::Paragraph) | Event::Text(_) | Event::SoftBreak => None,
                Event::Start(Tag::Heading { level, .. }) => Some(Style::Heading(match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    HeadingLevel::H4 => 4,
                    HeadingLevel::H5 => 5,
                    HeadingLevel::H6 => 6,
                })),
                Event::Start(Tag::Strong) => Some(Style::Strong),
                Event::Start(Tag::Emphasis) => Some(Style::Emphasis),
                Event::Start(Tag::Strikethrough) => Some(Style::Strike),
                Event::Code(_) => Some(Style::Code),
                Event::End(_) => {
                    depth = depth.checked_sub(1).ok_or(Refusal::Structural)?;
                    if depth == 0 && allowed {
                        let raw = source.get(root.clone()).ok_or(Refusal::Boundary)?;
                        if let Some(ranges) = conceal_ranges(raw) {
                            // Parser starts arrive in source order, including nested marks.
                            // Index them once instead of scanning each span for every delimiter.
                            let starts: std::collections::BTreeSet<usize> =
                                runs.iter().map(|r: &Run| r.range.start).collect();
                            for range in ranges {
                                let a = root.start + range.start;
                                let b = root.start + range.end;
                                // The pull-parser's source spans tell us which edge opened
                                // the run, even when nested delimiters are adjacent.
                                let open = starts.contains(&a);
                                hidden.push((a..b, open));
                            }
                            styles.append(&mut runs);
                        } else {
                            raw_blocks.push(RawBlock {
                                range: root.clone(),
                                kind: reason,
                            });
                        }
                    } else if depth == 0 {
                        raw_blocks.push(RawBlock {
                            range: root.clone(),
                            kind: reason,
                        });
                    }
                    None
                }
                _ => {
                    if allowed {
                        reason = event_kind;
                    }
                    allowed = false;
                    None
                }
            };
            if let Some(style) = style {
                runs.push(Run { range: r, style });
            }
        }
        mark_gap(source, prev_end..source.len(), &mut raw_blocks);
        let mut p = Self {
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
