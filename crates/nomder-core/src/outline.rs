use crate::code_copy::CopyIndex;
use crate::frontmatter;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    pub offset: usize,
    pub level: u8,
    pub title: String,
}

/// Outline node layout lock on 64-bit targets (#203). Title heap bytes are separate.
#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<Heading>() <= 40);

pub fn headings(source: &str) -> Vec<Heading> {
    indexed(source, true, false, false).0
}

/// Source line starts for rendered top-level blocks. The preview renderer may
/// decline a key when its Markdown dialect disagrees; callers skip those anchors.
pub fn block_starts(source: &str) -> Vec<usize> {
    indexed(source, false, true, false).1
}

/// Build heading and top-level navigation offsets in the same parser pass.
///
/// When leading YAML frontmatter is split out of the preview body (#202), offsets
/// are still reported in the original untouched source coordinate space.
pub fn markdown_index(source: &str) -> (Vec<Heading>, Vec<usize>, CopyIndex) {
    indexed(source, true, true, true)
}

fn indexed(
    source: &str,
    collect_headings: bool,
    collect_starts: bool,
    collect_code: bool,
) -> (Vec<Heading>, Vec<usize>, CopyIndex) {
    let fm = frontmatter::split(source);
    let (mut out, mut starts, mut copy) = index(fm.body, collect_headings, collect_starts, collect_code);
    if fm.rest_offset > 0 {
        for heading in &mut out {
            heading.offset += fm.rest_offset;
        }
        for start in &mut starts {
            *start += fm.rest_offset;
        }
        copy.shift(fm.rest_offset);
    }
    (out, starts, copy)
}

fn index(source: &str, collect_headings: bool, collect_starts: bool, collect_code: bool) -> (Vec<Heading>, Vec<usize>, CopyIndex) {
    let mut copy = CopyIndex::default();
    let mut out = Vec::new();
    let mut starts = Vec::new();
    let mut depth = 0usize;
    let mut current: Option<Heading> = None;
    for (event, span) in Parser::new_ext(source, Options::all()).into_offset_iter() {
        if collect_code { copy.observe(source, &event, &span); }
        if collect_starts && depth == 0 && matches!(&event, Event::Start(_) | Event::Rule) {
            let start = source.as_bytes()[..span.start]
                .iter()
                .rposition(|&b| b == b'\n' || b == b'\r')
                .map_or(0, |i| i + 1);
            if starts.last() != Some(&start) {
                starts.push(start);
            }
        }
        if collect_starts {
            match &event {
                Event::Start(_) => depth += 1,
                Event::End(_) => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        if !collect_headings {
            continue;
        }
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                current = Some(Heading {
                    offset: span.start,
                    level: level as u8,
                    title: String::new(),
                });
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some(h) = current.take() {
                    out.push(h);
                }
            }
            Event::Text(t) | Event::Code(t) => {
                if let Some(h) = &mut current {
                    h.title.push_str(&t);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some(h) = &mut current {
                    h.title.push(' ');
                }
            }
            _ => {}
        }
    }
    (out, starts, copy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combined_index_preserves_heading_and_block_boundaries() {
        let src = concat!(
            "# 标题 `code`\r\n\r\n",
            "> 引用\r\n\r\n",
            "| A |\r\n| - |\r\n| B |\r\n\r\n",
            "```text\r\n# Not a heading\r\n```\r\n",
        );
        let (h, b, _) = markdown_index(src);
        assert_eq!(
            h,
            vec![Heading {
                offset: 0,
                level: 1,
                title: "标题 code".into()
            }]
        );
        assert_eq!(
            b,
            vec![
                0,
                src.find('>').unwrap(),
                src.find("| A").unwrap(),
                src.find("```").unwrap()
            ]
        );
        assert_eq!(h, headings(src));
        assert_eq!(b, block_starts(src));
    }
}
