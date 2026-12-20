//! Clipboard HTML for a Markdown snapshot. This is not used for on-screen preview.
use pulldown_cmark::{Options, Parser, html};

pub fn from_markdown(source: &str) -> String {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    let parser = Parser::new_ext(source, options);
    let mut out = String::new();
    html::push_html(&mut out, parser);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headings_and_emphasis_become_html() {
        let html = from_markdown("# Title\n\nHello **world**.\n");
        assert!(html.contains("<h1>Title</h1>"), "{html}");
        assert!(html.contains("<strong>world</strong>"), "{html}");
    }
}
