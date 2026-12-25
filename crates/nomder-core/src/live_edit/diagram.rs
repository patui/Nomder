//! Closed, standalone Mermaid fenced bodies. The native renderer has no
//! authority to produce or normalize any Markdown byte.
use super::body_object::{BodyObject, normalize_draft, valid_chars};
use super::structures::{SourceLines, Token};
use super::{Projection, Refusal};
use pulldown_cmark::{CodeBlockKind, Event, Tag};

pub const MAX_DIAGRAM_BODY: usize = 64 * 1024;
pub const MAX_DIAGRAM_OBJECTS: usize = 16;
pub const MAX_DIAGRAM_DIAGNOSTICS: usize = 48;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiagramKind {
    Mermaid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiagramProjectionReason {
    Native,
    Context,
    Spelling,
    Limits,
    Verbatim,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiagramDiagnostic {
    pub offset: usize,
    pub bytes: usize,
    pub reason: DiagramProjectionReason,
}

pub type DiagramObject = BodyObject<DiagramKind>;

fn is_mermaid(info: &str) -> bool {
    info.split(|c: char| c.is_ascii_whitespace() || c == ',')
        .next()
        .is_some_and(|word| word.eq_ignore_ascii_case("mermaid"))
}

pub(super) fn diagram_token(tokens: &[Token<'_>]) -> bool {
    tokens.iter().any(|(event, _)| {
        matches!(event, Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) if is_mermaid(info))
    })
}

pub(super) fn certified(
    src: &str,
    rows: &SourceLines,
    tokens: &[Token<'_>],
) -> Result<DiagramObject, DiagramProjectionReason> {
    use DiagramProjectionReason as Why;
    let Some((Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))), root)) = tokens.first() else {
        return Err(Why::Context);
    };
    if !is_mermaid(info) {
        return Err(Why::Context);
    }
    let plan = super::code::certified_fence(src, rows, tokens).map_err(|_| Why::Context)?;
    let code = plan.codes.into_iter().next().ok_or(Why::Context)?;
    let opener = src.get(rows.bounds(src, rows.row(root.start))).ok_or(Why::Spelling)?;
    let mark = *opener.as_bytes().first().ok_or(Why::Spelling)?;
    let width = opener.bytes().take_while(|&b| b == mark).count();
    let language = opener.get(width..).ok_or(Why::Spelling)?.trim_matches([' ', '\t']);
    // No optional metadata, escaped or transformed information string.
    if !language.eq_ignore_ascii_case("mermaid") || !info.as_ref().eq_ignore_ascii_case(language) {
        return Err(Why::Spelling);
    }
    let expected = src.get(root.clone()).ok_or(Why::Spelling)?;
    let body = src.get(code.body.clone()).ok_or(Why::Spelling)?;
    if body.len() > MAX_DIAGRAM_BODY {
        return Err(Why::Limits);
    }
    if body.trim().is_empty() || !valid_chars(expected) {
        return Err(Why::Spelling);
    }
    Ok(DiagramObject {
        source: root.clone(),
        root: root.clone(),
        hidden: root.clone(),
        body: code.body,
        expected: expected.to_owned(),
        kind: DiagramKind::Mermaid,
        anchor: 0,
        display_row: 0,
    })
}

/// New private draft text, preserving original line-ending spelling just as
/// the existing formula editor does. Semantic Mermaid failure is not a source
/// error; a closing-fence injection is independently refused by reprojection.
pub fn diagram_draft_body(original: &str, draft: &str, prefer_crlf: bool) -> Result<String, Refusal> {
    let body = normalize_draft(original, draft, prefer_crlf, MAX_DIAGRAM_BODY)?;
    if body.trim().is_empty() {
        return Err(Refusal::Structural);
    }
    Ok(body)
}

impl DiagramObject {
    pub fn draft_text(&self, draft: &str) -> Result<String, Refusal> {
        diagram_draft_body(
            self.body_text(),
            draft,
            self.opener().ends_with("\r\n") && self.closer().starts_with("\r\n"),
        )
    }
}

impl Projection {
    pub fn diagram(&self, start: usize) -> Option<&DiagramObject> {
        self.diagram_objects
            .binary_search_by_key(&start, |d| d.source.start)
            .ok()
            .map(|i| &self.diagram_objects[i])
    }

    pub fn touches_diagram(&self, a: usize, b: usize) -> bool {
        let (lo, hi) = (a.min(b), a.max(b));
        self.diagram_objects.iter().any(|d| lo <= d.anchor && d.anchor <= hi)
    }

    pub fn diagram_anchor_selection(&self, a: (usize, usize)) -> bool {
        a.0 == a.1 && self.diagram(a.0).is_some()
    }
}
