//! Bounded, lossless slices for read-only large documents.
use std::ops::Range;

/// Only one page at a time is laid out in the reader.
pub const PAGE_BYTES: usize = 32 * 1024;

#[derive(Debug)]
pub struct Pages {
    source: String,
    pages: Vec<Page>,
}

#[derive(Debug)]
struct Page {
    range: Range<usize>,
    literal: bool,
}

impl Pages {
    pub fn new(source: String) -> Self {
        let bytes = source.as_bytes();
        let mut pages = Vec::new();
        let mut start = 0;
        let mut fence = None;
        while start < source.len() {
            let hard = source.floor_char_boundary((start + PAGE_BYTES).min(source.len()));
            let end = if hard == source.len() {
                hard
            } else {
                let tail = &bytes[start + PAGE_BYTES / 2..hard];
                // Favor a paragraph boundary, then a line boundary. A giant
                // single line still has a hard UTF-8-safe cap.
                tail.windows(2)
                    .rposition(|p| p == b"\n\n")
                    .map(|i| start + PAGE_BYTES / 2 + i + 2)
                    .or_else(|| {
                        tail.windows(3)
                            .rposition(|p| p == b"\n\r\n")
                            .map(|i| start + PAGE_BYTES / 2 + i + 3)
                    })
                    .or_else(|| {
                        tail.iter()
                            .rposition(|b| *b == b'\n')
                            .map(|i| start + PAGE_BYTES / 2 + i + 1)
                    })
                    .unwrap_or(hard)
            };
            let mid_start = start != 0 && bytes[start - 1] != b'\n';
            let mid_end = end != bytes.len() && bytes[end - 1] != b'\n';
            let was_in_fence = fence.is_some();
            for (i, line) in source[start..end].split_inclusive('\n').enumerate() {
                if i == 0 && mid_start {
                    continue;
                }
                fence = next_fence(fence, line);
            }
            pages.push(Page {
                range: start..end,
                literal: mid_start || mid_end || was_in_fence || fence.is_some(),
            });
            start = end;
        }
        if pages.is_empty() {
            pages.push(Page {
                range: 0..0,
                literal: false,
            });
        }
        Self { source, pages }
    }

    pub fn count(&self) -> usize {
        self.pages.len()
    }
    pub fn source(&self) -> &str {
        &self.source
    }
    pub fn page(&self, index: usize) -> (&str, bool) {
        let page = &self.pages[index.min(self.pages.len() - 1)];
        (&self.source[page.range.clone()], page.literal)
    }
}

pub(crate) fn next_fence(fence: Option<(u8, usize)>, line: &str) -> Option<(u8, usize)> {
    let b = line.as_bytes();
    let indent = b.iter().take_while(|c| **c == b' ').count();
    let rest = &b[indent..];
    if indent > 3 || !matches!(rest.first(), Some(b'\x60' | b'~')) {
        return fence;
    }
    let delimiter = rest[0];
    let n = rest.iter().take_while(|c| **c == delimiter).count();
    if n < 3 {
        return fence;
    }
    if let Some((wanted, len)) = fence {
        if wanted == delimiter && n >= len && rest[n..].iter().all(u8::is_ascii_whitespace) {
            return None;
        }
        return fence;
    }
    if delimiter == b'\x60' && rest[n..].contains(&b'\x60') {
        return None;
    }
    Some((delimiter, n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_long_lines_crlf_and_fences_roundtrip_without_cutting_codepoints() {
        let source = format!(
            "# Title\r\n\r\n{}\r\n\r\n~~~rust\r\n{}\r\n~~~\r\n\r\nThe end.",
            "字幕编校🌱".repeat(PAGE_BYTES / 5),
            "fn run() {}\r\n".repeat(PAGE_BYTES / 5)
        );
        let pages = Pages::new(source.clone());
        assert!(pages.count() > 3);
        let mut out = String::new();
        let mut saw_literal = false;
        for i in 0..pages.count() {
            let (page, literal) = pages.page(i);
            assert!(page.len() <= PAGE_BYTES);
            out.push_str(page);
            saw_literal |= literal;
        }
        assert!(saw_literal);
        assert_eq!(out, source);
    }

    #[test]
    fn finished_markdown_paragraphs_do_not_fall_back_to_source() {
        let source = "# Title\n\n普通内容。\n\n".repeat(PAGE_BYTES / 16);
        let pages = Pages::new(source.clone());
        assert!(pages.count() > 1);
        assert!((0..pages.count()).all(|i| !pages.page(i).1));
        assert_eq!(
            (0..pages.count())
                .map(|i| pages.page(i).0)
                .collect::<String>(),
            source
        );
    }
}
