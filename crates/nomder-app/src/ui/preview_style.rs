//! Paint and measure only the rendered Markdown; the editor and shell keep their own palette.
use super::theme::{color, is_neutral_standard, rgb};
use crate::workspace::State;
use nomder_core::theme::ResolvedTheme;
use rune::{Color, TextStyle, tok::Family};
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
    pub(super) fn text_color(self) -> Color { self.text }
    pub(super) fn muted_color(self) -> Color { self.muted }
    pub(super) fn line_color(self) -> Color { self.line }
    pub(super) fn surface_color(self) -> Color { self.surface }
    #[cfg(test)]
    pub(super) fn inline_color(self) -> Color { self.inline }
    #[cfg(test)]
    pub(super) fn link_color(self) -> Color { self.link }
}

impl GitHub {
    pub(super) fn for_state(s: &State, k: &Kit) -> Self {
        if k.forced.is_some() {
            return Self {
                background: k.c.bg_base,
                text: k.c.text_base,
                muted: k.c.text_muted,
                line: k.c.border_base,
                surface: k.c.layer_02,
                inline: k.c.layer_02,
                link: k.c.text_accent,
            };
        }
        Self::for_resolved(s.theme.resolved())
    }

    pub(super) fn for_resolved(resolved: ResolvedTheme) -> Self {
        if is_neutral_standard(resolved) {
            return Self::classic(resolved.dark);
        }
        let t = resolved.tokens;
        Self {
            background: color(t.canvas),
            text: color(t.text_primary),
            muted: color(t.text_muted),
            line: color(if resolved.high_contrast {
                t.border_strong
            } else {
                t.table_border
            }),
            surface: color(t.table_header_bg),
            inline: color(t.inline_code_bg),
            link: color(t.link),
        }
    }

    fn classic(dark: bool) -> Self {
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
        self.markdown_content(k, Family::Sans)
    }

    pub(super) fn markdown_content(self, k: &Kit, family: Family) -> MarkdownStyle {
        let prose = |size, weight, height| {
            TextStyle::new(k.text_size(size), weight).family(family).lh(k.text_size(height))
        };
        MarkdownStyle::from_kit(k)
            .text(self.text)
            .muted(self.muted)
            .link(self.link)
            .link_underline(Color::TRANSPARENT)
            .link_icons(14., 4.)
            .rule(self.line)
            .body_font(prose(15., 400., 23.))
            .strong_weight(600.)
            .heading_font(1, prose(30., 650., 38.))
            .heading_font(2, prose(23., 650., 31.))
            .heading_font(3, prose(19., 650., 26.))
            .heading_font(4, prose(16., 650., 23.))
            .heading_font(5, prose(14., 650., 21.))
            .heading_font(6, prose(13., 650., 20.))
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
            .list_item_line_height(k.text_size(23.))
            .inline_code_bg(self.inline)
            .shortcut_keycaps(false)
            .code_block(self.surface, Color::TRANSPARENT)
            .code_block_font(TextStyle::new(k.text_size(13.), 400.).mono().lh(k.text_size(20.)))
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
    nomder_content(k, dark, Family::Sans)
}

pub(super) fn nomder_content(k: &Kit, _dark: bool, family: Family) -> MarkdownStyle {
    let prose = |size, weight, height| {
        TextStyle::new(k.text_size(size), weight).family(family).lh(k.text_size(height))
    };
    MarkdownStyle::from_kit(k)
        .body_font(prose(13., 400., 19.))
        .text(k.c.text_base)
        .heading_font(1, prose(28., 700., 35.))
        .heading_font(2, prose(24., 700., 31.))
        // Match Rune's default lower-level heading metrics, but carry the user's family.
        .heading_font(3, prose(13., 600., 20.))
        .heading_font(4, prose(13., 600., 20.))
        .heading_font(5, prose(13., 600., 20.))
        .heading_font(6, prose(13., 600., 20.))
        .heading_margin(1, 40., 18.)
        .heading_margin(2, 40., 16.)
        .paragraph_margin(0., 17.)
        .list_item_line_height(k.text_size(20.))
        .list(24., 1.)
        .link_icons(13., 4.)
        .code_block(k.c.layer_02, Color::TRANSPARENT)
}

/// Use the same table metrics as Live Edit while retaining each Preview style's colors.
/// This affects table cells only; Editor and Preview font preferences remain independent.
/// Tables keep their content width (capped at the reading width, scrolling when wider)
/// instead of stretching to fill the pane (#264).
pub(super) fn consistent_tables(
    style: MarkdownStyle,
    k: &Kit,
    s: &State,
    github: Option<GitHub>,
) -> MarkdownStyle {
    let prefs = s.appearance.current();
    let family = super::typography::font(&prefs.preview_family, Family::Sans);
    let font = TextStyle::new(15. * f32::from(prefs.preview_percent) / 100., 400.).family(family);
    let line = github.map_or(k.c.border_muted, |g| g.line);
    style
        .table_font(font)
        .table_cell_padding(8., 5.)
        .table_header_pad(8., 5.)
        .table_full_width(false)
        .table_header_weight(600.)
        .table_wrap_long_text(true)
        .table_min_column(26.)
        .table_column_rules(Some(line))
}

pub(super) mod preview_table_diag {
    // Bounded, deduplicated diagnostics for measured Preview table containers.
    use crate::app_log::{self, Level, Value as V};
    use std::{
        cell::RefCell,
        collections::VecDeque,
        time::{Duration, Instant},
    };

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) struct Layout {
        pub model: u64,
        pub revision: u64,
        pub split: bool,
        pub github: bool,
        pub width: Option<u32>,
        pub font_percent: u64,
    }

    thread_local! {
        static RECENT: RefCell<VecDeque<(Layout, Instant)>> = const { RefCell::new(VecDeque::new()) };
    }

    pub(crate) fn record(layout: Layout) {
        RECENT.with(|recent| {
            let mut recent = recent.borrow_mut();
            let now = Instant::now();
            if let Some(i) = recent
                .iter()
                .position(|(old, _)| old.model == layout.model && old.split == layout.split)
            {
                let (old, at) = recent[i];
                if old == layout {
                    return;
                }
                // Sample rapid resizing, but always retain changes of presentation
                // and transitions into or out of an invalid measurement.
                let resize_only = Layout {
                    width: old.width,
                    ..layout
                } == old
                    && old.width.is_some()
                    && layout.width.is_some();
                if resize_only && now.saturating_duration_since(at) < Duration::from_millis(500) {
                    return;
                }
                recent.remove(i);
            }
            if recent.len() >= 32 {
                recent.pop_front();
            }
            recent.push_back((layout, now));
            let valid = layout.width.is_some();
            app_log::log(
                if valid { Level::Info } else { Level::Warn },
                "preview_table",
                "container_layout",
                &[
                    ("model", V::Count(layout.model)),
                    ("source_rev", V::Count(layout.revision)),
                    (
                        "mode",
                        V::Code(if layout.split {
                            "split_preview"
                        } else {
                            "preview"
                        }),
                    ),
                    (
                        "style",
                        V::Code(if layout.github { "github" } else { "nomder" }),
                    ),
                    (
                        "outcome",
                        V::Code(if valid { "measured" } else { "invalid_width" }),
                    ),
                    (
                        "available_width_pt",
                        V::Count(u64::from(layout.width.unwrap_or(0))),
                    ),
                    ("font_percent", V::Count(layout.font_percent)),
                    ("full_width", V::Flag(false)),
                    ("outline_after_rows", V::Flag(true)),
                ],
            );
        });
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn preview_table_diagnostics_deduplicate_and_report_invalid_width() {
            let before = app_log::captured().len();
            let normal = Layout {
                model: 999_999,
                revision: 1,
                split: false,
                github: true,
                width: Some(500),
                font_percent: 100,
            };
            record(normal);
            record(normal);
            let invalid = Layout {
                split: true,
                width: None,
                ..normal
            };
            record(invalid);
            record(invalid);
            let records: Vec<_> = app_log::captured()[before..]
                .iter()
                .filter(|r| r.contains("container_layout") && r.contains("999999"))
                .cloned()
                .collect();
            assert_eq!(records.len(), 2, "{records:?}");
            assert!(records[0].contains("measured"));
            assert!(records[1].contains("invalid_width"));
            for model in 1_000_000..1_000_040 {
                record(Layout { model, ..normal });
            }
            RECENT.with(|r| assert!(r.borrow().len() <= 32));
        }
    }
}
