//! Certificate for a complete parser root. Source spelling is never regenerated.
//! A line marker is a paint/hit target (not an editable or clipboard character).
use super::{InlineMark, LineKind, ListItem, RawKind, Run, StructuralLine, Style};
use super::character_reference::{Reference, unmapped_spelling};
use pulldown_cmark::{Event, HeadingLevel, LinkType, Tag, TagEnd};
use std::ops::Range;

pub(super) type Token<'a> = (Event<'a>, Range<usize>);
#[derive(Default)]
pub(super) struct Plan {
    pub hidden: Vec<(Range<usize>, bool)>,
    pub styles: Vec<Run>,
    pub references: Vec<Reference>,
    pub inline_marks: Vec<InlineMark>,
    pub lines: Vec<StructuralLine>,
    pub items: Vec<ListItem>,
    pub codes: Vec<super::CodeBlock>,
}

pub(super) fn classify(e: &Event<'_>) -> RawKind {
    match e {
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
pub(super) struct SourceLines(Vec<usize>);
impl SourceLines {
    pub fn new(s: &str) -> Self {
        Self(
            std::iter::once(0)
                .chain(s.match_indices('\n').map(|(i, _)| i + 1))
                .collect(),
        )
    }
    pub(super) fn row(&self, off: usize) -> usize {
        self.0.partition_point(|&x| x <= off) - 1
    }
    pub(super) fn bounds(&self, s: &str, row: usize) -> Range<usize> {
        let start = self.0[row];
        let end = self.0.get(row + 1).copied().unwrap_or(s.len());
        start..(start + s[start..end].trim_end_matches(['\r', '\n']).len())
    }
}
// Each accepted delimiter has been identified both grammatically and by its exact source bytes.
fn paired(plan: &mut Plan, range: &Range<usize>, open: Range<usize>, close: Range<usize>, style: Style) {
    plan.hidden.extend([(open.clone(), true), (close.clone(), false)]);
    plan.inline_marks.push(InlineMark { source: range.clone(), open, close, style });
}
fn pair(plan: &mut Plan, range: &Range<usize>, n: usize, style: Style) {
    paired(plan, range, range.start..range.start + n, range.end - n..range.end, style);
}
fn row_line(
    src: &str,
    lines: &SourceLines,
    at: usize,
    prefix_end: usize,
    level: usize,
    kind: LineKind,
) -> Result<StructuralLine, RawKind> {
    let row = lines.row(at);
    let bounds = lines.bounds(src, row);
    let lead = &src[bounds.start..at];
    if !lead.bytes().all(|b| b == b' ') || prefix_end > bounds.end {
        return Err(RawKind::Syntax);
    }
    Ok(StructuralLine {
        row,
        display_row: row,
        prefix: bounds.start..prefix_end,
        body_start: prefix_end,
        body_end: bounds.end,
        level,
        kind,
    })
}
fn heading(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}
pub(super) fn certified(
    src: &str,
    rows: &SourceLines,
    tokens: &[Token<'_>],
) -> Result<Plan, RawKind> {
    let (first, root) = tokens.first().ok_or(RawKind::Syntax)?;
    let root_kind = classify(first);
    if matches!(first, Event::Start(Tag::CodeBlock(_))) {
        return super::code::certified_fence(src, rows, tokens);
    }
    let entirety = &src[root.clone()];
    // The native field indexes LF rows. Preserve lone CR input as raw rather
    // than treating a parser-only line break as another visual row.
    let lone_cr = entirety
        .as_bytes()
        .iter()
        .enumerate()
        .any(|(i, b)| *b == b'\r' && entirety.as_bytes().get(i + 1) != Some(&b'\n'));
    if lone_cr || unmapped_spelling(entirety) || entirety.starts_with('\u{feff}') {
        return Err(root_kind);
    }
    let mut p = Plan::default();
    let mut lists: Vec<(bool, Option<usize>)> = vec![];
    let mut item_stack: Vec<usize> = vec![];
    let list_root = matches!(first, Event::Start(Tag::List(_)));
    let quote_root = matches!(first, Event::Start(Tag::BlockQuote(None)));
    if quote_root {
        // Only explicit, single-level quote lines. Lazy continuation, alerts and
        // mixed containers remain wholly visible source until their context is modeled.
        let first_row = rows.row(root.start);
        let last_row = rows.row(root.end.saturating_sub(1));
        for r in first_row..=last_row {
            let b = rows.bounds(src, r);
            let line = &src[b.clone()];
            let at = b.start + line.len() - line.trim_start_matches(' ').len();
            let rest = &src[at..b.end];
            let prefix = if rest.starts_with("> ") {
                2
            } else if rest == ">" {
                1
            } else {
                return Err(RawKind::Quote);
            };
            p.lines.push(
                row_line(src, rows, at, at + prefix, 0, LineKind::Quote)
                    .map_err(|_| RawKind::Quote)?,
            );
        }
    }
    for (e, r) in tokens {
        let raw = &src[r.clone()];
        let st = match e {
            Event::Start(Tag::Paragraph) | Event::End(_) => None,
            Event::Text(t) if raw == t.as_ref() => None,
            Event::Text(t) => {
                // A numeric character reference belongs to one parser-certified
                // glyph. Other transformations (smart punctuation, named
                // entities, escape sequences) retain their existing fallback.
                let owned = Reference::certify(raw, t.as_ref(), r.clone()).ok_or(root_kind)?;
                p.hidden.push((owned.prefix(), true));
                p.references.push(owned);
                None
            }
            Event::SoftBreak if matches!(raw, "\n" | "\r\n") => None,
            Event::Start(Tag::Heading {
                level,
                id,
                classes,
                attrs,
            }) => {
                let n = heading(*level) as usize;
                let m = raw.as_bytes();
                if id.is_some()
                    || !classes.is_empty()
                    || !attrs.is_empty()
                    || m.get(..n).is_none_or(|v| !v.iter().all(|&b| b == b'#'))
                    || m.get(n) != Some(&b' ')
                    || raw.trim_end().ends_with('#')
                {
                    return Err(RawKind::Syntax);
                }
                p.hidden.push((r.start..r.start + n + 1, true));
                Some(Style::Heading(n as u8))
            }
            Event::Start(tag @ (Tag::Strong | Tag::Emphasis | Tag::Strikethrough)) => {
                let (choices, style): (&[&str], _) = match tag {
                    Tag::Strong => (&["**", "__"], Style::Strong),
                    Tag::Emphasis => (&["*", "_"], Style::Emphasis),
                    _ => (&["~~"], Style::Strike),
                };
                let m = choices
                    .iter()
                    .find(|&&v| raw.len() > 2 * v.len() && raw.starts_with(v) && raw.ends_with(v))
                    .ok_or(RawKind::Syntax)?;
                pair(&mut p, r, m.len(), style);
                Some(style)
            }
            Event::Code(v) => {
                let n = raw.bytes().take_while(|b| *b == b'`').count();
                if n == 0
                    || raw.len() < 2 * n
                    || !raw.as_bytes()[raw.len() - n..].iter().all(|&b| b == b'`')
                    || &raw[n..raw.len() - n] != v.as_ref()
                {
                    return Err(RawKind::Code);
                }
                pair(&mut p, r, n, Style::Code);
                Some(Style::Code)
            }
            // Inline and reference-style images stay literal source text in the
            // rich view; the app paints the decoded picture over that exact
            // spelling (pill image).
            Event::Start(Tag::Image {
                link_type:
                    LinkType::Inline
                    | LinkType::Reference
                    | LinkType::Collapsed
                    | LinkType::Shortcut,
                dest_url,
                ..
            }) if raw.starts_with("![") && !raw.contains(['\r', '\n']) && !dest_url.is_empty() => None,
            Event::Start(Tag::Link {
                link_type: LinkType::Inline,
                ..
            }) => {
                // Not a source reconstructor. Only an unambiguous nonempty, simple label.
                // Complex bracket spelling, multi-line links and references stay raw.
                if !raw.starts_with('[') || !raw.ends_with(')') || raw.contains(['\r', '\n']) {
                    return Err(RawKind::Link);
                }
                let split = raw.find("](").ok_or(RawKind::Link)?;
                if split <= 1 || raw[1..split].contains(['[', ']']) {
                    return Err(RawKind::Link);
                }
                paired(&mut p, r, r.start..r.start + 1, r.start + split..r.end, Style::Link);
                Some(Style::Link)
            }
            Event::Start(Tag::BlockQuote(None)) if quote_root && r == root => None,
            Event::Start(Tag::List(n)) if list_root => {
                lists.push((n.is_some(), None));
                None
            }
            Event::Start(Tag::Item) if list_root && !lists.is_empty() => {
                let (ordered, list) = lists.last_mut().ok_or(RawKind::List)?;
                let ordered = *ordered;
                let list = *list.get_or_insert(r.start);
                let row = rows.row(r.start);
                let b = rows.bounds(src, row);
                let bytes = src.as_bytes().get(r.start..b.end).ok_or(RawKind::List)?;
                let (n, kind) = if ordered {
                    let n = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
                    if !(1..=9).contains(&n) || !matches!(bytes.get(n), Some(b'.' | b')')) {
                        return Err(RawKind::List);
                    }
                    let spelling = src[r.start..r.start + n + 1].to_owned();
                    (n + 1, LineKind::Numbered { spelling })
                } else {
                    if !matches!(bytes.first(), Some(b'-' | b'+' | b'*')) {
                        return Err(RawKind::List);
                    }
                    (1, LineKind::Bullet)
                };
                let blanks = bytes[n..].iter().take_while(|&&b| b == b' ').count();
                if bytes.len() > n && !(1..=4).contains(&blanks) {
                    return Err(RawKind::List);
                }
                let ln = row_line(
                    src,
                    rows,
                    r.start,
                    r.start + n + blanks,
                    lists.len() - 1,
                    kind,
                )
                .map_err(|_| RawKind::List)?;
                if p.lines.last().is_some_and(|l| l.row >= row) {
                    return Err(RawKind::List);
                }
                p.items.push(ListItem {
                    row,
                    prefix: ln.prefix.clone(),
                    marker: r.start..ln.prefix.end,
                    content_width: ln.prefix.end - r.start,
                    list,
                    parent: item_stack.last().copied(),
                    extent: r.clone(),
                });
                item_stack.push(r.start);
                p.lines.push(ln);
                None
            }
            Event::TaskListMarker(checked) if list_root => {
                let l = p.lines.last_mut().ok_or(RawKind::List)?;
                if l.body_start != r.start
                    || !matches!(raw, "[ ]" | "[x]" | "[X]")
                    || (raw != "[ ]") != *checked
                {
                    return Err(RawKind::List);
                }
                let n = usize::from(src.as_bytes().get(r.end) == Some(&b' '));
                if n == 0 && l.body_end != r.end {
                    return Err(RawKind::List);
                }
                l.kind = LineKind::Task {
                    checked: *checked,
                    state: r.start + 1,
                };
                l.prefix.end = r.end + n;
                l.body_start = l.prefix.end;
                let item = p.items.last_mut().ok_or(RawKind::List)?;
                item.prefix.end = l.prefix.end;
                item.marker.end = l.prefix.end;
                None
            }
            Event::Rule if matches!(first, Event::Rule) => {
                let row = rows.row(r.start);
                let b = rows.bounds(src, row);
                p.lines
                    .push(row_line(src, rows, r.start, b.end, 0, LineKind::Rule)?);
                None
            }
            _ => return Err(classify(e)),
        };
        if matches!(e, Event::End(TagEnd::Item)) {
            item_stack.pop().ok_or(RawKind::List)?;
        }
        if matches!(e, Event::End(TagEnd::List(_))) {
            lists.pop().ok_or(RawKind::List)?;
        }
        if let Some(style) = st {
            p.styles.push(Run {
                range: r.clone(),
                style,
            });
        }
    }
    if list_root {
        // Every nonblank physical line must have a parser-certified item; never
        // strip plausible-looking punctuation on arbitrary continuation lines.
        for row in rows.row(root.start)..=rows.row(root.end.saturating_sub(1)) {
            if !src[rows.bounds(src, row)].trim().is_empty()
                && p.lines.binary_search_by_key(&row, |l| l.row).is_err()
            {
                return Err(RawKind::List);
            }
        }
    }
    p.hidden.extend(
        p.lines
            .iter()
            .map(|l| (l.prefix.clone(), !matches!(l.kind, LineKind::Rule))),
    );
    p.hidden.sort_unstable_by_key(|h| h.0.start);
    if p.hidden.iter().any(|(r, _)| r.is_empty())
        || p.hidden.windows(2).any(|w| w[0].0.end > w[1].0.start)
    {
        return Err(root_kind);
    }
    Ok(p)
}
