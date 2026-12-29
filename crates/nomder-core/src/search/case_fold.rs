#![forbid(unsafe_code)]
//! Deterministic ASCII fast-path and Unicode case folding plus boundary helpers.

/// Fast-path ASCII byte lowercase fold.
#[inline]
pub const fn fold_ascii_byte(b: u8) -> u8 {
    if b.is_ascii_uppercase() { b + 32 } else { b }
}

/// Fold `input` into `out` (clearing `out` first).
///
/// Uses a zero-Unicode-overhead fast path when `input` is pure ASCII, and falls back to
/// deterministic Unicode `char::to_lowercase()` for non-ASCII input (handling multi-char
/// expansions such as Turkish `İ` and German `ẞ` -> `ß`).
pub fn fold_str_into(input: &str, out: &mut String) {
    out.clear();
    if input.is_ascii() {
        out.reserve(input.len());
        for b in input.bytes() {
            out.push(fold_ascii_byte(b) as char);
        }
        return;
    }
    out.reserve(input.len());
    for ch in input.chars() {
        if ch.is_ascii() {
            out.push(fold_ascii_byte(ch as u8) as char);
        } else {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
        }
    }
}

/// Allocate and return the case-folded form of `input`.
pub fn fold_str(input: &str) -> String {
    let mut out = String::new();
    fold_str_into(input, &mut out);
    out
}

/// Returns true when `ch` is a path separator (`/` or `\\`).
#[inline]
pub const fn is_path_separator(ch: char) -> bool {
    matches!(ch, '/' | '\\')
}

/// Returns true when `ch` separates words in filenames, paths, or headings.
#[inline]
pub fn is_separator(ch: char) -> bool {
    is_path_separator(ch)
        || matches!(
            ch,
            ' ' | '\t' | '-' | '_' | '.' | ':' | ',' | ';' | '(' | ')' | '[' | ']' | '{' | '}'
        )
        || ch.is_whitespace()
}

/// Returns true when a match at `curr` following `prev` falls on a word or camelCase boundary.
#[inline]
pub fn is_word_boundary(prev: Option<char>, curr: char) -> bool {
    match prev {
        None => true,
        Some(p) => is_separator(p) || (p.is_lowercase() && curr.is_uppercase()),
    }
}
