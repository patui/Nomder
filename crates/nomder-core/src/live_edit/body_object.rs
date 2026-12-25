//! Exact, disposable proof for an embedded block with an editable source body.
//! Formula and diagram kinds own their own parsers, but never different byte
//! coordinate models. This certificate is not a secondary persisted document.
use super::Refusal;
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BodyObject<K> {
    /// Complete addressed source token (never a rendered-text identity).
    pub source: Range<usize>,
    pub kind: K,
    /// Zero-width visible source anchor and its real native row.
    pub anchor: usize,
    pub display_row: usize,
    pub(super) root: Range<usize>,
    pub(super) hidden: Range<usize>,
    pub(super) body: Range<usize>,
    pub(super) expected: String,
}

impl<K> BodyObject<K> {
    pub fn source_snapshot(&self) -> &str {
        &self.expected
    }

    pub fn body_text(&self) -> &str {
        &self.expected[self.body.start - self.hidden.start..self.body.end - self.hidden.start]
    }

    pub fn body_source(&self) -> Range<usize> {
        self.body.clone()
    }

    pub(super) fn opener(&self) -> &str {
        &self.expected[..self.body.start - self.hidden.start]
    }

    pub(super) fn closer(&self) -> &str {
        &self.expected[self.body.end - self.hidden.start..]
    }
}

/// The explicit capability class, not a permission to any hidden token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyClass {
    Math,
    Mermaid,
}

pub(super) fn valid_chars(s: &str) -> bool {
    !s.chars().any(|c| {
        (c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
            || matches!(
                c,
                '\u{feff}' | '\u{061c}' | '\u{200e}' | '\u{200f}'
                    | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
            )
    }) && !s
        .as_bytes()
        .iter()
        .enumerate()
        .any(|(i, b)| *b == b'\r' && s.as_bytes().get(i + 1) != Some(&b'\n'))
}

/// Preserve existing mixed line endings. Newly authored LF becomes CRLF
/// only when the original block body and reserved delimiter EOL were uniform.
pub(super) fn normalize_draft(
    original: &str,
    draft: &str,
    prefer_crlf: bool,
    limit: usize,
) -> Result<String, Refusal> {
    if !valid_chars(draft) {
        return Err(Refusal::Structural);
    }
    let uniform = original
        .as_bytes()
        .iter()
        .enumerate()
        .all(|(i, &b)| b != b'\n' || i > 0 && original.as_bytes()[i - 1] == b'\r');
    let result = if prefer_crlf && uniform {
        let mut out = String::with_capacity(draft.len());
        let mut previous = '\0';
        for c in draft.chars() {
            if c == '\n' && previous != '\r' {
                out.push('\r');
            }
            out.push(c);
            previous = c;
        }
        out
    } else {
        draft.to_owned()
    };
    if result.len() > limit {
        return Err(Refusal::Limit);
    }
    Ok(result)
}
