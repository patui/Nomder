//! Parser-proven source ranges that may be concealed by the native edit surface.
//!
//! This W0 module does not own editable text and does not serialize Markdown. If
//! parser text cannot be attributed to exact source bytes or syntax is unsupported,
//! it returns `None`: callers must present the original source rather than guess.

use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag};
use std::ops::Range;

/// Live Edit never substitutes curly quotes/typographic dashes as an edit side effect.
pub(crate) fn editing_options() -> Options {
    Options::all() - Options::ENABLE_SMART_PUNCTUATION
}

/// Keep actual escapes/entities raw, not ordinary prose like "R&D".
pub(crate) fn has_unmapped_spelling(source: &str) -> bool {
    let bytes = source.as_bytes();
    bytes.windows(2).any(|w| {
        w[0] == b'\\' && (w[1].is_ascii_punctuation() || matches!(w[1], b'\r' | b'\n'))
    }) || bytes.split(|b| *b == b'&').skip(1).any(|piece| {
        let count = piece.iter().take_while(|b| b.is_ascii_alphanumeric() || **b == b'#').count();
        count != 0 && piece.get(count) == Some(&b';')
    })
}

/// Return sorted, disjoint UTF-8 byte ranges. An empty result is a valid plain document.
pub fn conceal_ranges(source: &str) -> Option<Vec<Range<usize>>> {
    // In escaped/entity text pulldown can omit bytes from an event or expand a
    // source spelling. Even when the displayed glyph is identical, its offset
    // isn't a direct edit target. Keep those cases raw until modeled explicitly.
    if source.starts_with('\u{feff}') || has_unmapped_spelling(source) {
        return None;
    }

    let mut hidden = Vec::new();
    for (event, span) in Parser::new_ext(source, editing_options()).into_offset_iter() {
        let raw = source.get(span.clone())?;
        match event {
            Event::Start(Tag::Paragraph) | Event::End(_) => {}
            Event::Start(Tag::Heading { level, id, classes, attrs }) => {
                if id.is_some() || !classes.is_empty() || !attrs.is_empty() {
                    return None;
                }
                let delimiter = match level {
                    HeadingLevel::H1 => "# ",
                    HeadingLevel::H2 => "## ",
                    HeadingLevel::H3 => "### ",
                    HeadingLevel::H4 => "#### ",
                    HeadingLevel::H5 => "##### ",
                    HeadingLevel::H6 => "###### ",
                };
                // Only canonical opening ATX delimiters. Setext and closing
                // hashes need their own source-affinity rules.
                if !raw.starts_with(delimiter) || raw.trim_end().ends_with('#') {
                    return None;
                }
                hidden.push(span.start..span.start + delimiter.len());
            }
            Event::Start(tag @ (Tag::Strong | Tag::Emphasis | Tag::Strikethrough)) => {
                let candidates: &[&str] = match tag {
                    Tag::Strong => &["**", "__"],
                    Tag::Emphasis => &["*", "_"],
                    _ => &["~~"],
                };
                let marker = candidates.iter().find(|&&m| {
                    raw.len() > 2 * m.len() && raw.starts_with(m) && raw.ends_with(m)
                })?;
                push_delimiters(&mut hidden, span, marker.len());
            }
            Event::Code(value) => {
                let ticks = raw.bytes().take_while(|&b| b == b'`').count();
                if ticks == 0 || raw.len() < 2 * ticks
                    || !raw.ends_with(&"`".repeat(ticks))
                    || raw.get(ticks..raw.len() - ticks)? != value.as_ref()
                {
                    return None;
                }
                push_delimiters(&mut hidden, span, ticks);
            }
            Event::Text(value) if raw == value.as_ref() => {}
            Event::SoftBreak if matches!(raw, "\n" | "\r\n") => {}
            _ => return None,
        }
    }

    hidden.sort_unstable_by_key(|range| range.start);
    let overlaps = hidden.windows(2).any(|w| w[0].end > w[1].start);
    let exact = hidden.iter().all(|r| r.start < r.end && source.get(r.clone()).is_some());
    (!overlaps && exact).then_some(hidden)
}

fn push_delimiters(out: &mut Vec<Range<usize>>, span: Range<usize>, len: usize) {
    out.push(span.start..span.start + len);
    out.push(span.end - len..span.end);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn projected(raw: &str) -> Option<String> {
        let mut text = raw.to_owned();
        for range in conceal_ranges(raw)?.into_iter().rev() {
            text.replace_range(range, "");
        }
        Some(text)
    }

    #[test]
    fn projection_preserves_every_non_delimiter_byte() {
        for (raw, visible) in [
            ("", ""),
            ("plain 👨‍👩‍👦 e\u{301}", "plain 👨‍👩‍👦 e\u{301}"),
            ("# Heading\n\n**中文** and *italic*", "Heading\n\n中文 and italic"),
            ("**outer *inner*** and `code`", "outer inner and code"),
            ("__bold__ and ~~strike~~", "bold and strike"),
            ("# 标题\r\n\r\n**中文**", "标题\r\n\r\n中文"),
            ("ab**cd**ef", "abcdef"),
            ("mix **👩🏽‍💻 e\u{301}** and ``a`b``", "mix 👩🏽‍💻 e\u{301} and a`b"),
        ] {
            assert_eq!(projected(raw).as_deref(), Some(visible), "{raw:?}");
        }
    }

    #[test]
    fn unsupported_is_never_partially_projected() {
        for source in [
            "# Heading ###", "Title\n=====", "[link](https://example.com)", "- list",
            "\\*literal*", "a &amp; b", "` spaced `", "<b>html</b>", "\u{feff}# Heading",
            "**known first**\n\n> unsupported later", "![](assets/file.png)", "$math$",
            "```rust\nlet x = 0;\n```", "| a | b |\n|---|---|\n| C | D |",
        ] {
            assert!(conceal_ranges(source).is_none(), "{source:?}");
        }
    }
}
