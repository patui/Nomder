//! Contextual Markdown list continuation. Return None to leave Enter to
//! the native editor. A regex-shaped line alone is never a list proof.
use super::{Patch, boundary, line_start, line_end, options, insert};
use pulldown_cmark::{Event, Parser, Tag};

struct Marker<'a> {
    indent: &'a str,
    marker: &'a str,
    separator: &'a str,
    ordered: Option<(u32, usize, char)>,
    task: bool,
    body: &'a str,
}

fn parse_marker(line: &str) -> Option<Marker<'_>> {
    let indent = line.bytes().take_while(|b| *b == b' ').count();
    if indent > 64 { return None; }
    let rest = &line[indent..];
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let (marker_end, ordered) = if matches!(rest.as_bytes().first(), Some(b'-' | b'+' | b'*')) {
        (1, None)
    } else if (1..=9).contains(&digits) && matches!(rest.as_bytes().get(digits), Some(b'.' | b')')) {
        (digits + 1, Some((rest[..digits].parse().ok()?, digits, rest.as_bytes()[digits] as char)))
    } else { return None; };
    let separator_len = rest[marker_end..].bytes().take_while(|b| *b == b' ').count();
    if separator_len == 0 || separator_len > 4 { return None; }
    let mut body = &rest[marker_end + separator_len..];
    let task = ["[ ]", "[x]", "[X]"].iter().any(|prefix|
        body.strip_prefix(prefix).is_some_and(|tail| tail.is_empty() || tail.starts_with(' ')));
    if task { body = body[3..].trim_start_matches(' '); }
    Some(Marker { indent: &line[..indent], marker: &rest[..marker_end],
        separator: &rest[marker_end..marker_end + separator_len], ordered, task, body })
}

fn item_at(source: &str, line: usize, marker_at: usize, end: usize) -> bool {
    Parser::new_ext(source, options()).into_offset_iter().any(|(event, span)| {
        matches!(event, Event::Start(Tag::Item)) && (span.start == line || span.start == marker_at)
            && span.end >= end
    })
}

fn adjacent_eol(source: &str, start: usize, end: usize) -> &'static str {
    if source[end..].starts_with("\r\n") || (end == source.len() && source[..start].ends_with("\r\n")) {
        "\r\n"
    } else { "\n" }
}

fn plain_split(source: &str, at: usize) -> bool {
    let mut text = false;
    for (event, span) in Parser::new_ext(source, options()).into_offset_iter() {
        if span.start < at && at < span.end && matches!(event,
            Event::Start(Tag::CodeBlock(_) | Tag::Table(_) | Tag::Link { .. } | Tag::Image { .. }
                | Tag::HtmlBlock | Tag::Strong | Tag::Emphasis | Tag::Strikethrough)
            | Event::Code(_) | Event::InlineMath(_) | Event::DisplayMath(_) | Event::Html(_) | Event::InlineHtml(_)) {
            return false;
        }
        if span.start <= at && at <= span.end && matches!(event, Event::Text(_)) { text = true; }
    }
    text
}

fn in_block_content(source: &str, at: usize) -> bool {
    Parser::new_ext(source, options()).into_offset_iter().any(|(event, span)| {
        span.start <= at && at <= span.end && matches!(event,
            Event::Start(Tag::CodeBlock(_) | Tag::HtmlBlock | Tag::Table(_)) | Event::DisplayMath(_))
    })
}

pub fn plan_list_enter(source: &str, at: usize) -> Option<Patch> {
    if !boundary(source, at) || source.len() > insert::MAX_COMMAND_SOURCE_BYTES { return None; }
    let start = line_start(source, at);
    let end = line_end(source, at);
    let m = parse_marker(source.get(start..end)?)?;
    if !item_at(source, start, start + m.indent.len(), end) || in_block_content(source, at) { return None; }
    let body_start = end - m.body.len();
    // A split within plain item text is safe only after proving both physical
    // items; a caret in a delimiter, marker, code or ambiguous span abstains.
    if at < body_start || (at < end && !plain_split(source, at)) { return None; }
    if m.body.trim().is_empty() {
        if at != end { return None; }
        return Some(Patch { range: start..end, replacement: String::new(), selection: [start; 2] });
    }
    let next_marker = match m.ordered {
        Some((n, width, delimiter)) => {
            let n = n.checked_add(1)?;
            if n > 999_999_999 { return None; }
            format!("{n:0width$}{delimiter}")
        }
        None => m.marker.to_owned(),
    };
    let eol = adjacent_eol(source,start,end);
    let task = if m.task { "[ ] " } else { "" };
    let replacement = format!("{eol}{}{next_marker}{}{task}", m.indent, m.separator);
    let result = [&source[..at], &replacement, &source[at..]].concat();
    let new_line = at + eol.len();
    let new_end = at + replacement.len();
    if !item_at(&result, start, start+m.indent.len(), at)
        || !item_at(&result, new_line, new_line + m.indent.len(), new_end + (end-at)) { return None; }
    Some(Patch { range: at..at, replacement, selection: [new_end; 2] })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn result(source: &str) -> Option<String> {
        let p = plan_list_enter(source, source.len())?;
        let result = [&source[..p.range.start],&p.replacement,&source[p.range.end..]].concat();
        assert_eq!(p.selection, [result.len(); 2]);
        Some(result)
    }
    #[test]
    fn native_list_markers_and_empty_items() {
        for (source, expected) in [
            ("- One","- One\n- "), ("+ One","+ One\n+ "), ("* One","* One\n* "),
            ("3. One","3. One\n4. "), ("009) Item","009) Item\n010) "),
            ("- [x] Done","- [x] Done\n- [ ] "), ("- [X] Done","- [X] Done\n- [ ] "),
            ("- Root\n  - Leaf","- Root\n  - Leaf\n  - "),
            ("- First\r\n- Second","- First\r\n- Second\r\n- "),
            ("- ",""), ("3. ",""), ("- [ ] ",""), ("- Root\n  - Leaf\n  - ","- Root\n  - Leaf\n"),
            ("- Root\n\n  - ","- Root\n\n"),
        ] { assert_eq!(result(source).as_deref(),Some(expected),"{source:?}"); }
        let p=plan_list_enter("- One\r\n- Two",5).unwrap();
        assert_eq!(p.replacement,"\r\n- ");
        let p=plan_list_enter("- One",3).unwrap();
        assert_eq!(p.range,3..3); assert_eq!(p.replacement,"\n- "); assert_eq!(p.selection,[6;2]);
    }
    #[test]
    fn native_fallback_for_unproven_contexts() {
        for source in ["Plain paragraph","```text\n- Literal","    - Code","\\- Literal","999999999. Last","- ```","- Root\n  - "] {
            assert!(result(source).is_none(),"{source:?}");
        }
        assert!(plan_list_enter("- One",1).is_none());
        assert!(plan_list_enter("- **bold**",5).is_none());
        assert!(plan_list_enter("- 好",3).is_none());
    }
}
