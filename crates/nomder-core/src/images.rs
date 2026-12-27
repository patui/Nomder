//! Ordered Markdown image references from a preview source string.
pub mod localize;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarkdownImage {
    pub src: String,
    pub alt: String,
}

/// Collect `![alt](src)` images in document order. Code fences and raw HTML are
/// not images, matching the preview renderer.
pub fn markdown_images(source: &str) -> Vec<MarkdownImage> {
    let mut out = Vec::new();
    let mut current: Option<MarkdownImage> = None;
    for event in Parser::new_ext(source, Options::all()) {
        match event {
            Event::Start(Tag::Image { dest_url, .. }) => {
                current = Some(MarkdownImage {
                    src: dest_url.into_string(),
                    alt: String::new(),
                });
            }
            Event::End(TagEnd::Image) => {
                if let Some(image) = current.take() {
                    out.push(image);
                }
            }
            Event::Text(text) | Event::Code(text) => {
                if let Some(image) = current.as_mut() {
                    image.alt.push_str(&text);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some(image) = current.as_mut() {
                    image.alt.push(' ');
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collects_images_in_order_and_skips_code_and_html() {
        let src = concat!(
            "![One](a.png)\n\n",
            "```md\n![Nope](skip.png)\n```\n\n",
            "<img src=\"html.png\" alt=\"HTML\">\n\n",
            "![Two](b.png)\n",
            "![Again](a.png)\n",
        );
        assert_eq!(
            markdown_images(src),
            vec![
                MarkdownImage {
                    src: "a.png".into(),
                    alt: "One".into()
                },
                MarkdownImage {
                    src: "b.png".into(),
                    alt: "Two".into()
                },
                MarkdownImage {
                    src: "a.png".into(),
                    alt: "Again".into()
                },
            ]
        );
    }

    #[test]
    fn page_local_source_only_sees_images_on_that_page() {
        let page = "Intro\n\n![Page](page.png)\n";
        assert_eq!(
            markdown_images(page),
            vec![MarkdownImage {
                src: "page.png".into(),
                alt: "Page".into()
            }]
        );
        assert!(markdown_images("Other page\n\n![Later](later.png)\n")
            .iter()
            .all(|image| image.src != "page.png"));
    }
}
