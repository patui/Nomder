//! A complete fenced code root is the only editable native code object.
//! The body is a direct source slice, not parser-normalized/serialized text.
use super::structures::{Plan, SourceLines, Token};
use super::{Projection, RawKind, Refusal};
use pulldown_cmark::{CodeBlockKind, Event, Tag, TagEnd};
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeBlock {
    /// Canonical row is stable only within this source revision.
    pub source_row: usize,
    /// Body text only, in visible bytes. The closing-line separator is outside.
    pub visible: Range<usize>,
    /// Physical display rows, including intentional empty body rows.
    pub display_rows: Range<usize>,
    /// Display label only; exact original info string belongs to opener.
    pub language: String,
    pub(super) root: Range<usize>,
    pub(super) opener: Range<usize>,
    pub(super) body: Range<usize>,
    // Includes the final necessary body EOL, and the complete closing spelling.
    // Its own following EOL remains visible, preserving surrounding row separation.
    pub(super) closer: Range<usize>,
}

pub(super) fn certified_fence(
    src: &str,
    rows: &SourceLines,
    tokens: &[Token<'_>],
) -> Result<Plan, RawKind> {
    let fail = RawKind::Code;
    let Some((Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))), root)) = tokens.first()
    else {
        return Err(fail);
    };
    let full = src.get(root.clone()).ok_or(fail)?;
    let source_row = rows.row(root.start);
    let open_line = rows.bounds(src, source_row);
    let close_row = rows.row(root.end.saturating_sub(1));
    let close_line = rows.bounds(src, close_row);
    // Pulldown emits an End CodeBlock even for EOF/unclosed fences. Require the
    // actual complete, unindented physical opening and closing lines.
    if root.start != open_line.start
        || root.end != close_line.end
        || source_row >= close_row
        || (src.as_bytes().get(root.end) == Some(&b'\r')
            && src.as_bytes().get(root.end + 1) != Some(&b'\n'))
        || !matches!(tokens.last(), Some((Event::End(TagEnd::CodeBlock), span)) if span == root)
        || full
            .as_bytes()
            .iter()
            .enumerate()
            .any(|(i, b)| *b == b'\r' && full.as_bytes().get(i + 1) != Some(&b'\n'))
    {
        return Err(fail);
    }
    let open = src.get(open_line.clone()).ok_or(fail)?;
    let close = src.get(close_line.clone()).ok_or(fail)?;
    let mark = *open.as_bytes().first().ok_or(fail)?;
    let width = open.bytes().take_while(|&b| b == mark).count();
    let close_width = close.bytes().take_while(|&b| b == mark).count();
    if !matches!(mark, b'`' | b'~')
        || width < 3
        || close_width < width
        || !close.as_bytes()[close_width..].iter().all(|&b| b == b' ')
    {
        return Err(fail);
    }
    let body_start = rows.bounds(src, source_row + 1).start;
    // The immediate closing line contains no actual body row. Keep it raw,
    // rather than synthesize a newline to create a target for the first key.
    if body_start >= close_line.start
        || !matches!(src.get(open_line.end..body_start), Some("\n" | "\r\n"))
    {
        return Err(fail);
    }
    let all_body = src.get(body_start..close_line.start).ok_or(fail)?;
    let final_eol = if all_body.ends_with("\r\n") {
        2
    } else if all_body.ends_with('\n') {
        1
    } else {
        return Err(fail);
    };
    let body = body_start..close_line.start - final_eol;
    // Exact pulldown Text events must cover this source body. CRLF is the one
    // recognized parser transformation: it may omit the CR before a LF text
    // event, but the actual editable source still contains that original CR.
    let mut at = body_start;
    for (event, span) in &tokens[1..tokens.len() - 1] {
        let Event::Text(t) = event else {
            return Err(fail);
        };
        if span.start != at {
            if span.start != at + 1
                || src.as_bytes().get(at..at + 2) != Some(b"\r\n")
                || !t.starts_with('\n')
            {
                return Err(fail);
            }
        }
        if span.end > close_line.start || span.start > span.end {
            return Err(fail);
        }
        let original = src.get(span.clone()).ok_or(fail)?;
        if original != t.as_ref() && original.replace("\r\n", "\n") != t.as_ref() {
            return Err(fail);
        }
        at = span.end;
    }
    if at != close_line.start {
        return Err(fail);
    }
    // The label never participates in source reconstruction. Preserve raw
    // spelling (including attributes/escapes/spacing) in the hidden opener.
    let language: String = info
        .split_whitespace()
        .next()
        .unwrap_or("Plain text")
        .chars()
        .filter(|c| !c.is_control())
        .take(40)
        .collect();
    let code = CodeBlock {
        source_row,
        root: root.clone(),
        opener: root.start..body_start,
        closer: body.end..root.end,
        body,
        visible: 0..0,
        display_rows: 0..0,
        language,
    };
    Ok(Plan {
        hidden: vec![(code.opener.clone(), true), (code.closer.clone(), false)],
        codes: vec![code],
        ..Plan::default()
    })
}

impl Projection {
    pub fn code_at(&self, caret: usize) -> Option<&CodeBlock> {
        self.code_blocks
            .iter()
            .find(|c| c.visible.start <= caret && caret <= c.visible.end)
    }
    /// Inclusive at a concealed delimiter: typing at either body edge belongs
    /// to that code object. A selection crossing even an empty object may not
    /// silently acquire permission to change its hidden source.
    pub(super) fn code_selection(&self, a: usize, b: usize) -> Result<Option<usize>, Refusal> {
        let lo = a.min(b);
        let hi = a.max(b);
        for (i, c) in self.code_blocks.iter().enumerate() {
            if c.visible.start <= hi && lo <= c.visible.end {
                if c.visible.start <= lo && hi <= c.visible.end {
                    return Ok(Some(i));
                }
                return Err(Refusal::Structural);
            }
        }
        Ok(None)
    }

    pub fn touches_code(&self, a: usize, b: usize) -> bool {
        !matches!(self.code_selection(a, b), Ok(None))
    }
}
