//! Exact Markdown byte spans for inline image destinations. Shared reference
//! definitions must never rewrite ordinary links using the same definition.
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag};
use std::ops::Range;

#[derive(Debug, PartialEq, Eq)]
pub struct Destination {
    pub url: String,
    /// None for references and ambiguous syntax. Keep these untouched.
    pub span: Option<Range<usize>>,
}

pub fn destinations(source: &str) -> impl Iterator<Item = Destination> + '_ {
    Parser::new_ext(source, Options::all())
        .into_offset_iter()
        .filter_map(move |(event, range)| {
            let Event::Start(Tag::Image {
                link_type,
                dest_url,
                ..
            }) = event
            else {
                return None;
            };
            let span = (link_type == LinkType::Inline)
                .then(|| inline_span(&source[range.clone()]))
                .flatten()
                .map(|r| range.start + r.start..range.start + r.end);
            Some(Destination {
                url: dest_url.into_string(),
                span,
            })
        })
}

fn inline_span(image: &str) -> Option<Range<usize>> {
    // The parser has already validated the complete image, including its
    // optional title. Never guess between two possible destination openers.
    let mut markers = image.match_indices("](");
    let (idx, _) = markers.next()?;
    if markers.next().is_some() {
        return None;
    }
    let tail = image[idx + 2..].trim_start_matches([' ', '\t', '\r', '\n']);
    let angled = tail.starts_with('<');
    let dest = tail.strip_prefix('<').unwrap_or(tail);
    let start = image.len() - dest.len();
    let mut depth = 0;
    let mut escaped = false;
    for (i, b) in dest.bytes().enumerate() {
        if escaped {
            escaped = false;
            if b.is_ascii_punctuation() {
                continue;
            }
        }
        if b == b'\\' {
            escaped = true;
        } else if angled {
            if b == b'>' {
                return Some(start..start + i);
            }
        } else if b.is_ascii_whitespace() || (b == b')' && depth == 0) {
            return Some(start..start + i);
        } else if b == b'(' {
            depth += 1;
        } else if b == b')' {
            depth -= 1;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_destinations_change_in_multibyte_titled_escaped_and_angled_images() {
        let raw = concat!(
            "前 ![**标题**](  <https://example.org/a b> 'title')\r\n",
            "> ![alt](https://example.org/a(b)c\\).png?a=b&amp;c=d \"x\")\r\n",
            "\n![a][ref] and [a][ref]\n\n[ref]: https://example.org/share.png\n",
            "\n`![skip](https://example.org/code)`\n\n~~~\n![](https://no.io/)\n~~~\n",
            "<img src='https://example.org/html'>"
        );
        let found: Vec<_> = destinations(raw).collect();
        assert_eq!(found.len(), 3);
        assert_eq!(
            &raw[found[0].span.clone().unwrap()],
            "https://example.org/a b"
        );
        assert_eq!(
            &raw[found[1].span.clone().unwrap()],
            "https://example.org/a(b)c\\).png?a=b&amp;c=d"
        );
        assert_eq!(found[1].url, "https://example.org/a(b)c).png?a=b&c=d");
        assert!(found[2].span.is_none());
    }
}
