//! Explicit source-byte Markdown formatting. Never derive offsets from rendered text.
pub mod insert;
mod caret;
pub use caret::plan_caret;
mod list_enter;
pub use list_enter::plan_list_enter;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::ops::Range;

const MAX_BYTES: usize = 64 * 1024;
const MAX_LINES: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Heading(u8),
    Bold,
    Italic,
    Strike,
    Code,
    Bullet,
    Number,
    Task,
    TaskChecked,
    Quote,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Patch {
    pub range: Range<usize>,
    pub replacement: String,
    pub selection: [usize; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejection {
    SelectText,
    Unsupported,
    TooLarge,
}

/// Prepare one bounded native splice without changing the source.
pub fn plan(source: &str, selection: [usize; 2], action: Action) -> Result<Option<Patch>, Rejection> {
    use Rejection::*;
    let [anchor, focus] = selection;
    let (a, b) = (anchor.min(focus), anchor.max(focus));
    if !boundary(source, a) || !boundary(source, b) { return Err(Unsupported); }
    if b - a > MAX_BYTES { return Err(TooLarge); }
    match action {
        Action::Bold | Action::Italic | Action::Strike | Action::Code => {
            if a == b { return Err(SelectText); }
            inline(source, a..b, anchor > focus, action)
        }
        _ => block(source, selection, a..b, action),
    }
}

fn boundary(source: &str, at: usize) -> bool {
    source.is_char_boundary(at)
        && !(source.as_bytes().get(at) == Some(&b'\n')
            && at.checked_sub(1).and_then(|i| source.as_bytes().get(i)) == Some(&b'\r'))
}

fn intersects(span: &Range<usize>, selection: &Range<usize>) -> bool {
    if selection.is_empty() {
        span.start <= selection.start && selection.start < span.end
    } else {
        span.start < selection.end && selection.start < span.end
    }
}

fn options() -> Options { Options::all() }

fn line_start(source: &str, at: usize) -> usize {
    source.as_bytes()[..at].iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1)
}

fn line_end(source: &str, at: usize) -> usize {
    let end = source.as_bytes()[at..].iter().position(|&b| b == b'\n').map_or(source.len(), |i| i + at);
    if end > 0 && source.as_bytes()[end - 1] == b'\r' { end - 1 } else { end }
}

fn escaped(source: &str, at: usize) -> bool {
    source.as_bytes()[..at].iter().rev().take_while(|&&b| b == b'\\').count() % 2 == 1
}

fn mark_matches(tag: &Tag<'_>, action: Action) -> bool {
    matches!((tag, action),
        (Tag::Strong, Action::Bold) | (Tag::Emphasis, Action::Italic)
            | (Tag::Strikethrough, Action::Strike))
}

fn inline(source: &str, selected: Range<usize>, backward: bool, action: Action) -> Result<Option<Patch>, Rejection> {
    use Rejection::*;
    let original = &source[selected.clone()];
    if original.contains(['\n', '\r']) { return Err(Unsupported); }
    let lead = original.len() - original.trim_start().len();
    let end = original.trim_end().len();
    if lead >= end { return Err(SelectText); }
    let mut selected = selected.start + lead..selected.start + end;
    // A selection that starts inside the line's block marker (`- `, `1. `,
    // `- [ ] `, `> `, `# `) must not wrap that marker and silently turn the
    // item, quote or heading into a paragraph. Format only the content after it.
    let start = line_start(source, selected.start);
    let (indent, len, kind) = prefix(&source[start..line_end(source, selected.start)]);
    let content = start + indent + len;
    if kind == Prefix::Invalid {
        // Unrecognized container (`> > `, deeply indented lines): refuse only when
        // the selection itself begins with a block marker; plain content is unchanged.
        if selected.start < content || starts_with_block_marker(&source[selected.clone()]) {
            return Err(Unsupported);
        }
    } else if selected.start < content {
        if content >= selected.end { return Err(Unsupported); }
        let rest = &source[content..selected.end];
        selected.start = content + rest.len() - rest.trim_start().len();
        if selected.start >= selected.end { return Err(Unsupported); }
    }
    if escaped(source, selected.start) { return Err(Unsupported); }

    // The parser sees the original absolute context, including open fences before the cursor.
    // Unwrap only when both raw delimiters are exactly proven by one parser event.
    let mut existing = None;
    for (event, span) in Parser::new_ext(source, options()).into_offset_iter() {
        if !intersects(&span, &selected) { continue; }
        match event {
            Event::Start(Tag::CodeBlock(_) | Tag::Table(_) | Tag::HtmlBlock | Tag::Link { .. } | Tag::Image { .. })
            | Event::InlineMath(_) | Event::DisplayMath(_) | Event::InlineHtml(_) | Event::Html(_) => {
                return Err(Unsupported);
            }
            Event::Code(_) if action == Action::Code => { existing = Some(span); }
            Event::Code(_) => return Err(Unsupported),
            Event::Start(tag @ (Tag::Strong | Tag::Emphasis | Tag::Strikethrough))
                if mark_matches(&tag, action) => { existing = Some(span); }
            Event::Start(Tag::Strong | Tag::Emphasis | Tag::Strikethrough) => return Err(Unsupported),
            _ => {}
        }
    }
    let oriented = |a, b| if backward { [b, a] } else { [a, b] };
    if let Some(span) = existing {
        let raw = &source[span.clone()];
        let marker = match action {
            Action::Bold => if raw.starts_with("**") { "**" } else { "__" },
            Action::Italic => if raw.starts_with('*') { "*" } else { "_" },
            Action::Strike => if raw.starts_with("~~") { "~~" } else { "~" },
            Action::Code => &raw[..raw.bytes().take_while(|&c| c == b'`').count()],
            _ => unreachable!(),
        };
        let inner = raw.strip_prefix(marker).and_then(|s| s.strip_suffix(marker)).ok_or(Unsupported)?;
        if marker.is_empty() { return Err(Unsupported); }
        let (mut a, mut b) = (span.start + marker.len(), span.end - marker.len());
        if action == Action::Code && inner.starts_with(' ') && inner.ends_with(' ') && !inner.trim().is_empty() {
            a += 1;
            b -= 1;
        }
        if selected != (a..b) && selected != span { return Err(Unsupported); }
        let inner = source[a..b].to_owned();
        let selection = oriented(span.start, span.start + inner.len());
        return Ok(Some(Patch { range: span, replacement: inner, selection }));
    }

    let raw = &source[selected.clone()];
    let (opening, closing) = match action {
        Action::Bold => ("**".to_owned(), "**".to_owned()),
        Action::Italic => ("*".to_owned(), "*".to_owned()),
        Action::Strike => ("~~".to_owned(), "~~".to_owned()),
        Action::Code => {
            let run = raw.split(|c| c != '`').map(str::len).max().unwrap_or(0);
            if run >= 64 { return Err(Unsupported); }
            let fence = "`".repeat(run + 1);
            let pad = if raw.starts_with('`') || raw.ends_with('`') { " " } else { "" };
            (format!("{fence}{pad}"), format!("{pad}{fence}"))
        }
        _ => unreachable!(),
    };
    let (line_a, line_b) = (line_start(source, selected.start), line_end(source, selected.end));
    if line_b < selected.end || line_b - line_a > MAX_BYTES { return Err(Unsupported); }
    let replacement = format!("{opening}{raw}{closing}");
    let probe = [
        &source[line_a..selected.start],
        &replacement,
        &source[selected.end..line_b],
    ].concat();
    let desired = selected.start - line_a..selected.start - line_a + replacement.len();
    let confirmed = Parser::new_ext(&probe, options()).into_offset_iter().any(|(event, span)| {
        span == desired && match event {
            Event::Code(_) => action == Action::Code,
            Event::Start(tag) => mark_matches(&tag, action),
            _ => false,
        }
    });
    if !confirmed { return Err(Unsupported); }
    let selection = oriented(selected.start + opening.len(), selected.end + opening.len());
    Ok(Some(Patch { range: selected, replacement, selection }))
}

/// Whether `text` begins with a list, task, quote or ATX heading marker.
fn starts_with_block_marker(text: &str) -> bool {
    let text = text.trim_start_matches(' ');
    if text.starts_with(['-', '+', '*', '>', '#']) { return true; }
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    (1..=9).contains(&digits) && matches!(text.as_bytes().get(digits), Some(b'.' | b')'))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Prefix { Plain, Blank, Heading(u8), Bullet, Number, Task, Quote, Invalid }

fn prefix(line: &str) -> (usize, usize, Prefix) {
    use Prefix::*;
    let indent = line.bytes().take_while(|&c| c == b' ').count();
    let content = &line[indent..];
    if indent > 3 || content.starts_with('\t') { return (0, 0, Invalid); }
    if content.is_empty() { return (indent, 0, Blank); }
    let heading = content.bytes().take_while(|&c| c == b'#').count();
    if (1..=6).contains(&heading) && content.as_bytes().get(heading) == Some(&b' ') {
        // Avoid turning ATX closing markers or attributes into literal paragraph bytes.
        if content[heading + 1..].trim_end().ends_with('#') { return (0, 0, Invalid); }
        return (indent, heading + 1, Heading(heading as u8));
    }
    for marker in ["- ", "+ ", "* "] {
        if let Some(rest) = content.strip_prefix(marker) {
            for check in ["[ ] ", "[x] ", "[X] ", "[~] "] {
                if rest.starts_with(check) { return (indent, marker.len() + check.len(), Task); }
            }
            return (indent, marker.len(), Bullet);
        }
    }
    let digits = content.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=9).contains(&digits) && (content[digits..].starts_with(". ") || content[digits..].starts_with(") ")) {
        return (indent, digits + 2, Number);
    }
    if let Some(rest) = content.strip_prefix("> ") {
        if rest.trim_start_matches([' ', '\t']).starts_with('>')
            || !matches!(prefix(rest).2, Plain | Blank) {
            return (0, 0, Invalid);
        }
        return (indent, 2, Quote);
    }
    if content.starts_with('>') { return (0, 0, Invalid); }
    (indent, 0, Plain)
}

fn block(source: &str, selection: [usize; 2], raw: Range<usize>, action: Action) -> Result<Option<Patch>, Rejection> {
    use Rejection::*;
    let a = line_start(source, raw.start);
    let last = if !raw.is_empty() && source.as_bytes().get(raw.end - 1) == Some(&b'\n') {
        raw.end - 1
    } else {
        raw.end
    };
    let b = line_end(source, last);
    if b < a { return Err(Unsupported); }
    if b - a > MAX_BYTES { return Err(TooLarge); }
    let range = a..b;
    let snippet = &source[range.clone()];
    let lines: Vec<_> = snippet.split_inclusive('\n').collect();
    let lines = if lines.is_empty() { vec![""] } else { lines };
    if lines.len() > MAX_LINES { return Err(TooLarge); }
    let prefixes: Vec<_> = lines.iter().map(|l| prefix(l.trim_end_matches(['\n','\r']))).collect();
    if prefixes.iter().any(|p| p.2 == Prefix::Invalid) { return Err(Unsupported); }

    // Prevent partial edits to work such as indented/fenced code, tables, headings with Setext
    // syntax, nested containers, and lazy continuation lines of a list or quote.
    let mut containers = 0usize;
    for (event, span) in Parser::new_ext(source, options()).into_offset_iter() {
        if !intersects(&span, &range) { continue; }
        match event {
            Event::Start(Tag::CodeBlock(_) | Tag::Table(_) | Tag::HtmlBlock
                | Tag::FootnoteDefinition(_) | Tag::DefinitionList) | Event::Rule => return Err(Unsupported),
            Event::Start(Tag::Heading {..}) if !prefixes.iter().any(|p| matches!(p.2, Prefix::Heading(_))) => return Err(Unsupported),
            Event::Start(Tag::List(_) | Tag::BlockQuote(_)) => {
                containers += 1;
                // Parser list/quote spans may extend across trailing blank lines
                // until the next heading or paragraph. Those blanks are outside
                // the container for insertion; only a non-whitespace tail means
                // the caret is still inside the list or quote.
                let trailing_blank_tail = prefixes.iter().all(|p| p.2 == Prefix::Blank)
                    && source.get(a..span.end).is_some_and(|tail| tail.bytes().all(|b| b.is_ascii_whitespace()));
                if containers > 1 || (!trailing_blank_tail && (span.start < a
                    || prefixes.iter().any(|p| matches!(p.2, Prefix::Plain | Prefix::Blank)))) {
                    return Err(Unsupported);
                }
            }
            Event::End(TagEnd::List(_) | TagEnd::BlockQuote(_)) => containers = containers.saturating_sub(1),
            _ => {}
        }
    }
    let is_text = |kind| matches!(kind, Prefix::Plain | Prefix::Blank);
    let is_same = |kind| match action {
        Action::Bullet => kind == Prefix::Bullet,
        Action::Number => kind == Prefix::Number,
        Action::Task | Action::TaskChecked => kind == Prefix::Task,
        Action::Quote => kind == Prefix::Quote,
        _ => false,
    };
    if let Action::Heading(level) = action {
        if level > 6 || lines.len() != 1 || !(is_text(prefixes[0].2) || matches!(prefixes[0].2, Prefix::Heading(_))) { return Err(Unsupported); }
    } else if !prefixes.iter().all(|p| is_same(p.2))
        && !prefixes.iter().all(|p| is_text(p.2) || (matches!(action,Action::Task|Action::TaskChecked) && p.2 == Prefix::Bullet))
    {
        return Err(Unsupported);
    }
    if lines.len() > 1 && prefixes.iter().any(|p| p.2 == Prefix::Blank) { return Err(Unsupported); }
    let remove = !matches!(action,Action::Task|Action::TaskChecked) && prefixes.iter().all(|p| is_same(p.2));
    if action == Action::Task && prefixes.iter().all(|p| p.2 == Prefix::Task) { return Ok(None); }
    // A following unselected line can turn into a CommonMark lazy continuation when we add
    // a quote/list marker to a line that already has text. An empty list or quote item does
    // not absorb the next block, so a blank caret line may insert even when the next line
    // is a paragraph, heading or thematic break.
    let blank_insert = prefixes.iter().all(|p| p.2 == Prefix::Blank);
    if !remove && !blank_insert && !matches!(action, Action::Heading(_))
        && !(action==Action::TaskChecked&&prefixes.iter().all(|p|p.2==Prefix::Task))
        && source[b..].strip_prefix("\r\n").or_else(|| source[b..].strip_prefix('\n'))
            .is_some_and(|rest| !rest.split('\n').next().unwrap_or("").trim().is_empty())
    {
        return Err(Unsupported);
    }

    let mut output = String::with_capacity(snippet.len() + lines.len() * 7);
    let mut old_start = a;
    let mut shifts = Vec::with_capacity(lines.len());
    for (i, (line, (indent, old, kind))) in lines.into_iter().zip(prefixes).enumerate() {
        let header = match action {
            Action::Heading(0) => String::new(),
            Action::Heading(level) => format!("{} ", "#".repeat(level as usize)),
            _ if remove => String::new(),
            Action::Bullet => "- ".into(),
            Action::Number => format!("{}. ", i + 1),
            Action::Task if kind == Prefix::Bullet => format!("{}[ ] ", &line[indent..indent + old]),
            Action::Task => "- [ ] ".into(),
            Action::TaskChecked if kind == Prefix::Bullet => format!("{}[x] ",&line[indent..indent+old]),
            Action::TaskChecked if kind == Prefix::Task => {
                // Keep the original bullet marker and change only the explicit check state.
                let marker=&line[indent..indent+2];
                format!("{marker}[x] ")
            },
            Action::TaskChecked => "- [x] ".into(),
            Action::Quote => "> ".into(),
            _ => unreachable!(),
        };
        output.push_str(&line[..indent]);
        output.push_str(&header);
        output.push_str(&line[indent + old..]);
        shifts.push((old_start + indent, old, header.len()));
        old_start += line.len();
    }
    if output == snippet { return Ok(None); }
    let map = |at: usize| {
        let mut shifted = at;
        for &(from, old, new) in &shifts {
            if at >= from {
                shifted = shifted + new - (at - from).min(old);
            }
        }
        shifted
    };
    Ok(Some(Patch { range, replacement: output, selection: selection.map(map) }))
}
#[cfg(test)]
#[path = "formatting/tests.rs"]
mod tests;
