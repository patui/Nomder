//! Shared Find options (Match Case, Whole Word) and source-text matching used by
//! preview Find, large-file source Find, and Find and Replace.

use std::ops::Range;

/// Options that narrow Find (and Replace) matching. Defaults keep the
/// historical behavior: case-insensitive substring search.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FindOptions {
    /// Match letter case exactly instead of folding case.
    pub match_case: bool,
    /// Only match occurrences bounded by non-word characters.
    pub whole_word: bool,
}

/// A word character for Whole Word: Unicode alphanumeric (including CJK) or underscore.
pub fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Case folding shared with the preview renderer: per-character lowercase, with
/// Greek final sigma folded to sigma.
pub fn fold(c: char) -> impl Iterator<Item = char> {
    let folded = if c == '\u{3c2}' { '\u{3c3}' } else { c };
    folded.to_lowercase()
}

/// Whether the characters adjacent to a match make it a whole word. A boundary is
/// only required on an edge of the query that is itself a word character.
pub fn whole_word_bounded(query: &str, before: Option<char>, after: Option<char>) -> bool {
    let starts_word = query.chars().next().is_some_and(is_word_char);
    let ends_word = query.chars().next_back().is_some_and(is_word_char);
    !(starts_word && before.is_some_and(is_word_char))
        && !(ends_word && after.is_some_and(is_word_char))
}

/// The characters immediately before start and after end in text.
pub fn neighbors(text: &str, start: usize, end: usize) -> (Option<char>, Option<char>) {
    let before = text.get(..start).and_then(|s| s.chars().next_back());
    let after = text.get(end..).and_then(|s| s.chars().next());
    (before, after)
}

/// Whether the source range start..end of text satisfies Whole Word (always true when off).
pub fn accepts_range(text: &str, start: usize, end: usize, query: &str, options: FindOptions) -> bool {
    if !options.whole_word {
        return true;
    }
    let (before, after) = neighbors(text, start, end);
    whole_word_bounded(query, before, after)
}

/// Folded characters of text, each tagged with the byte range of the source
/// character that produced it.
struct Folded {
    chars: Vec<char>,
    spans: Vec<(usize, usize)>,
}

fn folded(text: &str, match_case: bool) -> Folded {
    let mut chars = Vec::with_capacity(text.len());
    let mut spans = Vec::with_capacity(text.len());
    for (at, c) in text.char_indices() {
        let span = (at, at + c.len_utf8());
        if match_case {
            chars.push(c);
            spans.push(span);
        } else {
            for f in fold(c) {
                chars.push(f);
                spans.push(span);
            }
        }
    }
    Folded { chars, spans }
}

/// Non-overlapping matches of query in the raw source text, in byte order.
///
/// Case-insensitive matching folds case per character. A match is reported on
/// source character boundaries only.
pub fn source_matches(text: &str, query: &str, options: FindOptions) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    if query.is_empty() || text.is_empty() {
        return out;
    }
    let hay = folded(text, options.match_case);
    let needle: Vec<char> = folded(query, options.match_case).chars;
    if needle.is_empty() || needle.len() > hay.chars.len() {
        return out;
    }
    let mut i = 0;
    while i + needle.len() <= hay.chars.len() {
        if hay.chars[i..i + needle.len()] != needle[..] {
            i += 1;
            continue;
        }
        let j = i + needle.len() - 1;
        let start = hay.spans[i].0;
        let end = hay.spans[j].1;
        // Reject matches that begin or end inside one source character's folded form.
        let starts_clean = i == 0 || hay.spans[i - 1] != hay.spans[i];
        let ends_clean = j + 1 == hay.spans.len() || hay.spans[j + 1] != hay.spans[j];
        if starts_clean && ends_clean && accepts_range(text, start, end, query, options) {
            out.push(start..end);
            i = j + 1;
        } else {
            i += 1;
        }
    }
    out
}

/// Replace the given non-overlapping ascending ranges of text with replacement.
/// Bytes outside the ranges (including line endings) are copied unchanged.
pub fn replace_ranges(text: &str, ranges: &[Range<usize>], replacement: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for r in ranges {
        out.push_str(&text[at..r.start]);
        out.push_str(replacement);
        at = r.end;
    }
    out.push_str(&text[at..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const CASE: FindOptions = FindOptions { match_case: true, whole_word: false };
    const WORD: FindOptions = FindOptions { match_case: false, whole_word: true };
    const BOTH: FindOptions = FindOptions { match_case: true, whole_word: true };

    #[test]
    fn default_is_case_insensitive_substring() {
        assert_eq!(source_matches("Foo foo FOO", "foo", FindOptions::default()), vec![0..3, 4..7, 8..11]);
        assert_eq!(source_matches("Foo foo FOO", "foo", CASE), vec![4..7]);
    }

    #[test]
    fn whole_word_respects_identifiers_and_underscores() {
        let text = "cat catalog cat_ _cat scatter Cat.";
        assert_eq!(source_matches(text, "cat", WORD), vec![0..3, 30..33]);
        assert_eq!(source_matches(text, "cat", BOTH), vec![0..3]);
        assert_eq!(source_matches("snake_case case", "case", WORD), vec![11..15]);
    }

    #[test]
    fn whole_word_on_cjk_and_unicode() {
        let text = "中文 中文字 文 中文。";
        let hits = source_matches(text, "中文", WORD);
        let expect: Vec<_> = text
            .match_indices("中文")
            .map(|(i, m)| i..i + m.len())
            .filter(|r| !text[r.end..].starts_with('字'))
            .collect();
        assert_eq!(hits, expect);
        assert_eq!(hits.len(), 2);
        assert_eq!(source_matches("café Café cafe", "café", WORD), vec![0..5, 6..11]);
        assert_eq!(source_matches("\u{3a3}\u{3af}\u{3c3}\u{3c5}\u{3c6}\u{3bf}\u{3c2} \u{3c3}\u{3af}\u{3c3}\u{3c5}\u{3c6}\u{3bf}\u{3c2}", "\u{3c3}\u{3af}\u{3c3}\u{3c5}\u{3c6}\u{3bf}\u{3c2}", WORD).len(), 2);
    }

    #[test]
    fn punctuation_queries_only_need_boundaries_on_word_edges() {
        assert_eq!(source_matches("a->b --> c", "->", WORD), vec![1..3, 6..8]);
    }

    #[test]
    fn empty_query_never_matches() {
        assert!(source_matches("abc", "", FindOptions::default()).is_empty());
    }

    #[test]
    fn replace_ranges_keeps_other_bytes_and_line_endings() {
        let text = "a\r\nfoo\r\nfoo";
        let hits = source_matches(text, "foo", FindOptions::default());
        assert_eq!(replace_ranges(text, &hits, "bar"), "a\r\nbar\r\nbar");
        assert_eq!(replace_ranges(text, &hits, ""), "a\r\n\r\n");
    }
}
