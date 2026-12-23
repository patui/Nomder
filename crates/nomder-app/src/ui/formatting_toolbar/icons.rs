//! Local, theme-aware 24-point Markdown action glyphs.
use rune::Icon;

macro_rules! glyph {
    ($id:ident, $name:literal, $body:literal) => {
        pub(super) static $id: Icon = Icon {
            name: $name, view: 24., body: $body,
        };
    };
}
glyph!(BOLD, "nomder-format-bold", r#"<path d="M7 5h5.5a3.5 3.5 0 0 1 0 7H7zm0 7h6.2a3.5 3.5 0 1 1 0 7H7z" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linejoin="round"/>"#);
glyph!(ITALIC, "nomder-format-italic", r#"<path d="M11 5h8M5 19h8M15 5 9 19" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/>"#);
glyph!(STRIKE, "nomder-format-strike", r#"<path d="M17.5 7.5C16.5 5.7 15 5 12.4 5 9.4 5 7 6.5 7 9c0 2 2 3 5 3s5.5 1 5.5 3.5c0 2.5-2.4 3.5-5.5 3.5-2.7 0-4.6-.7-5.6-2.4M4 12h16" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round"/>"#);
glyph!(CODE, "nomder-format-code", r#"<path d="m8 6-6 6 6 6m8-12 6 6-6 6m-2-14-4 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/>"#);
glyph!(BULLET, "nomder-format-bullet", r#"<path d="M8 5h12M8 12h12M8 19h12M4 5h.01M4 12h.01M4 19h.01" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/>"#);
glyph!(NUMBER, "nomder-format-number", r#"<path d="M10 5h10M10 12h10M10 19h10M3 4l2-1v4M3 7h4m-4 4c0-2 4-2 4 0 0 1-4 2-4 4h4M3 18h3l-2 2h2" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>"#);
glyph!(TASK, "nomder-format-task", r#"<rect x="4" y="4" width="16" height="16" rx="2" fill="none" stroke="currentColor" stroke-width="1.6"/>"#);
glyph!(QUOTE, "nomder-format-quote", r#"<path d="M5 12h4v5H4v-4c0-4 2-6 5-7M15 12h4v5h-5v-4c0-4 2-6 5-7" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>"#);
glyph!(LINK, "nomder-format-link", r#"<path d="m10 8 2-2a4 4 0 0 1 6 6l-3 3a4 4 0 0 1-5.5.2m4.5.8-2 2a4 4 0 0 1-6-6l3-3a4 4 0 0 1 5.5-.2M9 15l6-6" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/>"#);
glyph!(IMAGE, "nomder-format-image", r#"<rect x="4" y="4" width="16" height="16" rx="2" fill="none" stroke="currentColor" stroke-width="1.65"/><circle cx="9" cy="9" r="1.7" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="m5 17 5-5 4 4 3-3 2 2" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"/>"#);
glyph!(RULE, "nomder-format-rule", r#"<path d="M4 12h16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/>"#);
glyph!(HEADING, "nomder-format-heading", r#"<path d="M4 5v14M12 5v14M4 12h8m5-2 2.5 3 2.5-3" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"/>"#);
glyph!(HIDE, "nomder-format-hide", r#"<path d="m6 15 6-6 6 6" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/>"#);
glyph!(SHOW, "nomder-format-show", r#"<path d="m6 9 6 6 6-6" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/>"#);

glyph!(CHECKED_TASK, "nomder-format-checked-task", r#"<rect x="4" y="4" width="16" height="16" rx="2" fill="none" stroke="currentColor" stroke-width="1.6"/><path d="m8 12 3 3 5-6" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>"#);
glyph!(CODE_BLOCK, "nomder-format-code-block", r#"<rect x="3" y="4" width="18" height="16" rx="2" fill="none" stroke="currentColor" stroke-width="1.6"/><path d="m9 9-3 3 3 3m6-6 3 3-3 3m-2-8-2 10" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>"#);
glyph!(TABLE, "nomder-format-table", r#"<rect x="3" y="4" width="18" height="16" rx="1.5" fill="none" stroke="currentColor" stroke-width="1.6"/><path d="M3 10h18M3 15h18M9 4v16M15 4v16" stroke="currentColor" stroke-width="1.4"/>"#);
glyph!(MATH, "nomder-format-math", r#"<path d="M18 5H7l6 7-6 7h11" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/>"#);
glyph!(MERMAID, "nomder-format-mermaid", r#"<rect x="9" y="3" width="6" height="5" rx="1" fill="none" stroke="currentColor" stroke-width="1.5"/><rect x="3" y="16" width="6" height="5" rx="1" fill="none" stroke="currentColor" stroke-width="1.5"/><rect x="15" y="16" width="6" height="5" rx="1" fill="none" stroke="currentColor" stroke-width="1.5"/><path d="M12 8v4M6 12h12M6 12v4M18 12v4" fill="none" stroke="currentColor" stroke-width="1.5"/>"#);
