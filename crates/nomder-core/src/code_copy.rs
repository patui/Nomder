//! Byte spans for code-copy, collected during the existing Markdown index pass.
use pulldown_cmark::{CodeBlockKind, Event, Tag, TagEnd};
use std::{borrow::Cow, ops::Range};

// A dense document cannot retain an unbounded second index, nor can one
// pathological code block capture unbounded disjoint source fragments.
const MAX_ENTRIES: usize = 16_384;
const MAX_SPANS: usize = 32_768;

#[derive(Default)]
pub struct CopyIndex {
    code: Vec<Entry>,
    diffs: Vec<Entry>,
    spans: Vec<Range<usize>>,
    current: Option<Current>,
}

struct Entry {
    spans: Range<usize>,
    fence: Option<Range<usize>>,
}

struct Current {
    first: usize,
    fence: Option<Range<usize>>,
    diff: bool,
    valid: bool,
}

impl CopyIndex {
    pub(crate) fn observe(&mut self, source: &str, event: &Event<'_>, span: &Range<usize>) {
        match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                let (language, fence) = match kind {
                    CodeBlockKind::Fenced(info) => (
                        info.split(|c: char| c.is_whitespace() || c == ',').next().unwrap_or_default(),
                        Some(span.clone()),
                    ),
                    CodeBlockKind::Indented => ("", None),
                };
                let diff = language.eq_ignore_ascii_case("diff") || language.eq_ignore_ascii_case("patch");
                self.current = Some(Current {
                    first: self.spans.len(),
                    fence,
                    diff,
                    valid: self.entries(diff).len() < MAX_ENTRIES && !language.eq_ignore_ascii_case("mermaid"),
                });
            }
            Event::Text(text) => {
                let Some(c) = self.current.as_mut().filter(|c| c.valid) else { return };
                let raw = &source[span.clone()];
                if !normalized_eq(raw, text) {
                    c.valid = false;
                    return;
                }
                let mut span = span.clone();
                if raw.starts_with('\n') && span.start.checked_sub(1).is_some_and(|i| source.as_bytes()[i] == b'\r') {
                    span.start -= 1;
                }
                if self.spans.len() > c.first && let Some(last) = self.spans.last_mut() && last.end == span.start {
                    last.end = span.end;
                } else if self.spans.len() < MAX_SPANS {
                    self.spans.push(span);
                } else {
                    c.valid = false;
                }
            }
            Event::End(TagEnd::CodeBlock) => {
                let Some(c) = self.current.take() else { return };
                if !c.valid {
                    self.spans.truncate(c.first);
                }
                let entries = c.first..self.spans.len();
                let fence = c.valid.then_some(c.fence).flatten();
                let group = if c.diff { &mut self.diffs } else { &mut self.code };
                if group.len() < MAX_ENTRIES {
                    group.push(Entry { spans: entries, fence });
                }
            }
            _ => {}
        }
    }

    /// Shift all recorded byte spans by `offset` (used after indexing a frontmatter body).
    pub fn shift(&mut self, offset: usize) {
        if offset == 0 {
            return;
        }
        for span in &mut self.spans {
            span.start += offset;
            span.end += offset;
        }
        for entry in self.code.iter_mut().chain(self.diffs.iter_mut()) {
            if let Some(fence) = &mut entry.fence {
                fence.start += offset;
                fence.end += offset;
            }
        }
    }

    fn entries(&self, diff: bool) -> &[Entry] {
        if diff { &self.diffs } else { &self.code }
    }

    /// Only trust the raw span when its bytes agree with the rendered frame.
    /// This runs on an explicit fold, never on scrolling or each Find keypress.
    pub fn verified_body_range(
        &self, source: &str, index: usize, diff: bool, shown: &str,
    ) -> Option<Range<usize>> {
        let entry = self.entries(diff).get(index)?;
        let spans = self.spans.get(entry.spans.clone())?;
        let raw: Cow<'_, str> = match spans {
            [only] => Cow::Borrowed(source.get(only.clone())?),
            fragments => Cow::Owned(fragments.iter().map(|r| source.get(r.clone())).collect::<Option<String>>()?),
        };
        let normalized = |left: &str, right: &str| normalized_eq(left, right)
            || normalized_eq(left.trim_end_matches(['\r', '\n']), right.trim_end_matches(['\r', '\n']));
        if !normalized(&raw, shown) {
            return None;
        }
        Some(spans.first()?.start..spans.last()?.end)
    }

    /// Lookup is ordinal and must also match the text rendered by Rune.
    /// Only the selected block's bytes are inspected; no document-wide parse.
    pub fn payload(&self, source: &str, index: usize, diff: bool, shown: &str) -> String {
        let Some(entry) = self.entries(diff).get(index) else { return shown.to_owned() };
        let mut body = String::new();
        for span in &self.spans[entry.spans.clone()] {
            let Some(raw) = source.get(span.clone()) else { return shown.to_owned() };
            body.push_str(raw);
        }
        if let Some(raw) = entry.fence.as_ref().and_then(|r| source.get(r.clone())).and_then(exact_fenced_body)
            && normalized_eq(raw, &body)
        {
            body = raw.to_owned();
        }
        if normalized_eq(&body, shown)
            || normalized_eq(body.trim_end_matches(['\n', '\r']), shown.trim_end_matches(['\n', '\r']))
        {
            body
        } else {
            shown.to_owned()
        }
    }
}

fn normalized_bytes(text: &str) -> impl Iterator<Item = u8> + '_ {
    let mut bytes = text.bytes().peekable();
    std::iter::from_fn(move || match bytes.next()? {
        b'\r' if bytes.peek() == Some(&b'\n') => bytes.next(),
        b => Some(b),
    })
}

fn normalized_eq(left: &str, right: &str) -> bool {
    left == right || normalized_bytes(left).eq(normalized_bytes(right))
}

#[cfg(test)]
fn test_index(markdown: &str) -> CopyIndex {
    crate::outline::markdown_index(markdown).2
}

fn exact_fenced_body(block: &str) -> Option<&str> {
    let (opening, body) = block.split_once('\n')?;
    let opening = opening.trim_start();
    let marker = *opening.as_bytes().first()?;
    if !matches!(marker, b'`' | b'~') {
        return None;
    }
    let opening_count = opening.bytes().take_while(|&b| b == marker).count();
    if opening_count < 3 {
        return None;
    }
    let tail = body.strip_suffix("\r\n").or_else(|| body.strip_suffix('\n')).unwrap_or(body);
    let possible_close = tail.rsplit_once('\n').map_or(0, |(prefix, _)| prefix.len() + 1);
    let closing = tail[possible_close..].trim();
    if closing.len() >= opening_count && closing.bytes().all(|b| b == marker) {
        Some(&body[..possible_close])
    } else {
        Some(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_is_lossless_for_fences_and_distinguishes_identical_frames() {
        let md = "# Heading\n\n\x60\x60\x60rust\n  a\n\t b\n\n\x60\x60\x60\n\n\x60\x60\x60mermaid\ngraph TD\n\x60\x60\x60\n\n\x60\x60\x60\r\n  a\r\n\t b\r\n\r\n\x60\x60\x60\r\n\n\x60\x60\x60diff\n+line\n\x60\x60\x60\n";
        assert_eq!(test_index(md).payload(md, 0, false, "  a\n\t b\n"), "  a\n\t b\n\n");
        assert_eq!(test_index(md).payload(md, 2, false, "  a\n\t b\n"), "  a\r\n\t b\r\n\r\n");
        assert_eq!(test_index(md).payload(md, 0, true, "+line"), "+line\n");
    }

    #[test]
    fn quote_prefixes_and_missing_closer_are_not_copied() {
        let md = "> \x60\x60\x60sh\n>   echo x\n> \x60\x60\x60\n\n\x60\x60\x60\nfinal";
        assert_eq!(test_index(md).payload(md, 0, false, "  echo x"), "  echo x\n");
        assert_eq!(test_index(md).payload(md, 1, false, "final"), "final");
    }
    #[test]
    fn combined_index_distinguishes_table_list_mermaid_diff_and_ordinary_ordinals() {
        let md = concat!(
            "| A | B |\r\n| --- | --- |\r\n| `not a fence` | Y |\r\n\r\n",
            "- item\r\n\r\n  ```rust\r\n    list();\r\n  ```\r\n\r\n",
            "```patch\r\n+x\r\n```\r\n\r\n",
            "```mermaid\ngraph TD\n```\n\n",
            "```rust\n    done();\n```\n",
        );
        let index = test_index(md);
        assert_eq!(index.payload(md, 0, false, "  list();"), "  list();\r\n");
        assert_eq!(index.payload(md, 2, false, "    done();"), "    done();\n");
        assert_eq!(index.payload(md, 0, true, "+x"), "+x\r\n");
        assert_eq!(index.payload(md, 0, true, "shown instead"), "shown instead");
    }

    #[test]
    fn fold_ranges_check_source_identity_and_independent_diff_indices() {
        let md = "```txt\r\n  repeated\r\n```\r\n\r\n```diff\n+ change\n```\n\n```txt\n  repeated\n```\n";
        let index = test_index(md);
        let one = index.verified_body_range(md, 0, false, "  repeated").unwrap();
        let two = index.verified_body_range(md, 1, false, "  repeated").unwrap();
        let diff = index.verified_body_range(md, 0, true, "+ change").unwrap();
        assert!(one.end < diff.start && diff.end < two.start);
        assert_eq!(&md[one], "  repeated\r\n");
        assert_eq!(&md[two], "  repeated\n");
        assert_eq!(&md[diff], "+ change\n");
        assert!(index.verified_body_range(md, 0, false, "different source").is_none());
    }

    #[test]
    fn capped_index_never_uses_an_earlier_frame_as_fallback() {
        let source = "```\na\r\n```\n\n".repeat(MAX_ENTRIES + 1);
        let index = test_index(&source);
        assert_eq!(index.code.len(), MAX_ENTRIES);
        assert_eq!(index.spans.len(), MAX_ENTRIES);
        assert_eq!(index.payload(&source, MAX_ENTRIES - 1, false, "a"), "a\r\n");
        assert_eq!(index.payload(&source, MAX_ENTRIES, false, "a"), "a");
    }

}
