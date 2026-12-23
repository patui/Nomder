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
glyph!(TASK, "nomder-format-task", r#"<rect x="3.5" y="4.5" width="9" height="9" rx="1.4" fill="none" stroke="currentColor" stroke-width="1.6"/><path d="m5.8 9 2 2.1 4.7-5.1M15.5 9h5M4 19h16" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"/>"#);
glyph!(QUOTE, "nomder-format-quote", r#"<path d="M5 5v14M9 7h10M9 12h8M9 17h10" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/>"#);
