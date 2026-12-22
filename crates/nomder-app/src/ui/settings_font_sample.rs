//! Read-only type specimens. Nothing here owns an editable document or writes preferences.
use super::{preview_style, theme::Palette, typography};
use crate::workspace::State;
use nomder_core::preview_style::Style;
use rune::{Color, El, col, text, tok::Family};
use rune_kit::{Kit, Markdown};

// Show the *same* small document before and after rendering so the user can judge the
// face, punctuation, numerals and per-script fallback. These are specimen glyphs, not UI labels.
const SAMPLE: &str = "## Field notes\n\nReading Aa 0123 · 中文";
const HEADING_BYTES: usize = "## Field notes\n\n".len();

fn card(key: &'static str, caption: &'static str, k: &Kit, bg: Color, content: El) -> El {
    col()
        .key(key)
        .role("group")
        .label(caption)
        .w_full()
        .min_w(0.)
        .px(12.)
        .py(9.)
        .gap(5.)
        .radius(5.)
        .fill(bg)
        .border(1., k.c.border_base)
        .child(text(caption).font(k.ty.text_xsmall).color(k.c.text_muted))
        .child(content)
}

pub(super) fn editor(s: &State, k: &Kit) -> El {
    let sample = text(SAMPLE)
        .key("settings-editor-sample-text")
        .font(typography::editor_style(s.appearance.current()))
        .color(k.c.text_base)
        .wrap_anywhere()
        .w_full();
    card(
        "settings-editor-font-sample",
        "Source sample",
        k,
        Palette::new(s.dark).reading,
        sample,
    )
}

pub(super) fn preview(s: &State, k: &Kit) -> El {
    let prefs = s.appearance.current();
    let family = typography::font(&prefs.preview_family, Family::Sans);
    let scaled;
    let content_kit = if prefs.preview_percent == 100 {
        k
    } else {
        scaled = k.with_text_scale(k.text_scale() * f32::from(prefs.preview_percent) / 100.);
        &scaled
    };
    let (style, bg) = match s.preview_style.selected() {
        Style::Nomder => (
            preview_style::nomder_content(content_kit, s.dark, family),
            Palette::new(s.dark).reading,
        ),
        Style::GitHub => {
            let colors = preview_style::GitHub::new(s.dark);
            (
                colors.markdown_content(content_kit, family),
                colors.background,
            )
        }
    };
    // Keep the specimen compact; preserve the document's actual glyph sizes,
    // weights, typefaces and colors rather than its document-level spacing.
    let style = style.heading_margin(2, 0., 5.).paragraph_margin(0., 0.);
    let sample = Markdown::borrowed()
        .key("settings-preview-sample-markdown")
        .block_keys([
            (0, "settings-preview-sample-heading"),
            (HEADING_BYTES, "settings-preview-sample-body"),
        ])
        .selectable(false)
        .wrap_anywhere(true)
        .render_str(&style, SAMPLE);
    card(
        "settings-preview-font-sample",
        "Rendered sample",
        k,
        bg,
        sample,
    )
}
