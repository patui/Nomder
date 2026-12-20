//! Paint and measure only the rendered Markdown; the editor and shell keep their own palette.
use super::theme::rgb;
use rune::{Color, TextStyle, tok};
use rune_kit::{Kit, markdown::MarkdownStyle};

#[derive(Clone, Copy)]
pub(super) struct GitHub {
    pub(super) background: Color,
    text: Color,
    muted: Color,
    line: Color,
    surface: Color,
    inline: Color,
    link: Color,
}

impl GitHub {
    pub(super) fn new(dark: bool) -> Self {
        if dark {
            Self {
                background: rgb(13, 17, 23),
                text: rgb(240, 246, 252),
                muted: rgb(145, 152, 161),
                line: rgb(61, 68, 77),
                surface: rgb(21, 27, 35),
                inline: rgb(33, 40, 48),
                link: rgb(88, 166, 255),
            }
        } else {
            Self {
                background: rgb(255, 255, 255),
                text: rgb(31, 35, 40),
                muted: rgb(89, 99, 110),
                line: rgb(209, 217, 224),
                surface: rgb(246, 248, 250),
                inline: rgb(239, 241, 243),
                link: rgb(9, 105, 218),
            }
        }
    }

    pub(super) fn markdown(self, k: &Kit) -> MarkdownStyle {
        MarkdownStyle::from_kit(k)
            .text(self.text)
            .muted(self.muted)
            .link(self.link)
            .link_underline(Color::TRANSPARENT)
            .link_icons(14., 4.)
            .rule(self.line)
            .body_font(TextStyle::new(15., 400.).lh(23.))
            .strong_weight(600.)
            .heading_font(1, TextStyle::new(30., 650.).lh(38.))
            .heading_font(2, TextStyle::new(23., 650.).lh(31.))
            .heading_font(3, TextStyle::new(19., 650.).lh(26.))
            .heading_font(4, TextStyle::new(16., 650.).lh(23.))
            .heading_font(5, TextStyle::new(14., 650.).lh(21.))
            .heading_font(6, TextStyle::new(13., 650.).lh(20.))
            .heading_level_color(6, self.muted)
            .heading_margin(1, 24., 16.)
            .heading_margin(2, 24., 16.)
            .heading_margin(3, 24., 16.)
            .heading_margin(4, 20., 12.)
            .heading_rule(1, self.line, 8.)
            .heading_rule(2, self.line, 6.)
            .paragraph_margin(0., 16.)
            .quote(self.line, 4., 15., self.muted)
            .list(24., 3.)
            .list_item_line_height(23.)
            .inline_code_bg(self.inline)
            .shortcut_keycaps(false)
            .code_block(self.surface, Color::TRANSPARENT)
            .code_block_font(TextStyle::new(13., 400.).mono().lh(20.))
            .code_block_padding(16., 14.)
            .code_block_radius(6.)
            .code_margin(0., 16.)
            .table_outline(Some(self.line))
            .table_rules(self.line)
            .table_column_rules(Some(self.line))
            .table_header_rule(self.line)
            .table_header_fill(self.surface)
            .table_header_text(self.text)
            .table_header_weight(600.)
            .table_cell_padding(13., 8.)
            .table_radius(0.)
    }
}

pub(super) fn nomder(k: &Kit, dark: bool) -> MarkdownStyle {
    let t = tok::theme(dark);
    MarkdownStyle::from_kit(k)
        .body_font(TextStyle::new(13.0, 400.).lh(19.))
        .text(if dark { t.text } else { rgb(10, 10, 10) })
        .heading_font(1, TextStyle::new(28., 700.).lh(35.))
        .heading_font(2, TextStyle::new(24., 700.).lh(31.))
        .heading_margin(1, 40., 18.)
        .heading_margin(2, 40., 16.)
        .paragraph_margin(0., 17.)
        .list_item_line_height(20.)
        .list(24., 1.)
        .link_icons(13., 4.)
        .code_block(
            if dark { t.card } else { rgb(243, 246, 249) },
            Color::TRANSPARENT,
        )
}
