//! Atomic source/display mapping for a single scalar explicitly encoded as
//! a hexadecimal CommonMark character reference. Other unmodelled spellings
//! remain verbatim. Numeric escapes are useful when no literal markup can
//! preserve both a deletion seam's whitespace/punctuation and its styles.
use std::ops::Range;
use crate::wysiwyg_projection::has_unmapped_spelling;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Reference {
    pub(super) source: Range<usize>,
    pub(super) value: char,
}

fn decode(s: &str) -> Option<char> {
    let digits = s.strip_prefix("&#x")?.strip_suffix(';')?;
    if digits.is_empty() || digits.len() > 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let c = char::from_u32(u32::from_str_radix(digits, 16).ok()?)?;
    (!c.is_control()).then_some(c)
}

impl Reference {
    pub(super) fn certify(spelling: &str, text: &str, source: Range<usize>) -> Option<Self> {
        let value = decode(spelling)?;
        (text == value.encode_utf8(&mut [0; 4])).then_some(Self { source, value })
    }
    // The last n ASCII bytes of the spelling occupy the same number of
    // display bytes as its one complete decoded scalar. They are never
    // independently addressable by a native edit.
    pub(super) fn prefix(&self) -> Range<usize> {
        self.source.start..self.source.end-self.value.len_utf8()
    }
}

pub(super) fn unmapped_spelling(s: &str) -> bool {
    // Keep the existing raw/escape policy except for exactly the hex numeric
    // grammar above. A reference still needs independent Event::Text proof.
    if !s.contains("&#x") { return has_unmapped_spelling(s); }
    if s.as_bytes().windows(2).any(|w| w[0]==b'\\' && (w[1].is_ascii_punctuation() || matches!(w[1], b'\r'|b'\n'))) { return true; }
    for (at,_) in s.match_indices('&') {
        let rest=&s[at+1..];
        let len=rest.bytes().take_while(|b| b.is_ascii_alphanumeric() || *b==b'#').count();
        if len>0 && rest.as_bytes().get(len)==Some(&b';') && decode(&s[at..at+len+2]).is_none() { return true; }
    }
    false
}

impl super::Projection {
    /// A text transaction that covers the *entire* parsed scalar owns its
    /// encoding. A fragment of an encoding is never independently writable.
    pub(super) fn consumes_reference(&self, h: &super::Hidden, start: usize, end: usize) -> bool {
        self.references.binary_search_by_key(&h.source.start, |r| r.source.start)
            .ok().is_some_and(|i| {
                let r = &self.references[i];
                r.prefix() == h.source && start <= r.source.start && r.source.end <= end
            })
    }
}
