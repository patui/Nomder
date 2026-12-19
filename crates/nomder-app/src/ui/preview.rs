use super::{scroll_sync, theme::rgb};
use crate::workspace::{Mode, State};
use nomder_core::files::linked_image_in;
use rune::{
    Color, Cursor, El, ScrollSpec, TextStyle, Tx, col, el, text,
    tok::{self, type_},
};
use rune_kit::{
    Kit, Markdown, ScrollBar, ScrollBarStyle,
    markdown::{self, Case, MarkdownStyle},
};
use std::path::Path;

pub(super) fn pane(s: &State, k: &Kit, reading_bg: Color) -> El {
    let t = tok::theme(s.dark);
    let d = &s.docs[s.active];
    let hits = if s.find_open && !d.literal_page() {
        markdown::find(d.preview_source(), &s.query.text, Case::Insensitive)
    } else {
        Vec::new()
    };
    let style = MarkdownStyle::from_kit(k)
        .body_font(TextStyle::new(13.0, 400.).lh(19.))
        .text(if s.dark { t.text } else { rgb(10, 10, 10) })
        .heading_font(1, TextStyle::new(28., 700.).lh(35.))
        .heading_font(2, TextStyle::new(24., 700.).lh(31.))
        .heading_margin(1, 40., 18.)
        .heading_margin(2, 40., 16.)
        .paragraph_margin(0., 17.)
        .list_item_line_height(20.)
        .list(24., 1.)
        .code_block(
            if s.dark { t.card } else { rgb(243, 246, 249) },
            Color::TRANSPARENT,
        );

    let base = d
        .path
        .as_ref()
        .and_then(|p| p.parent())
        .map(Path::to_path_buf);
    let cache = s.images.clone();
    let handles = s.image_handles.clone();
    let remote = s.remote_images.clone();
    let network = s.remote_images_enabled;
    // Keep heading keys used by the outline, then key the remaining top-level blocks.
    let mut keys: Vec<_> = d
        .outline
        .iter()
        .enumerate()
        .map(|(i, h)| (h.offset, format!("heading-{}-{i}", d.id)))
        .collect();
    if d.mode == Mode::Split {
        keys.extend(
            d.blocks
                .iter()
                .map(|&byte| (byte, scroll_sync::key(d, byte))),
        );
    }
    let mut md = if d.literal_page() {
        text(d.preview_source())
            .key(d.key())
            .color(t.text)
            .font(TextStyle::new(12.0, 400.0).mono().lh(17.))
            .wrap_anywhere()
            .selectable(true)
            .w_full()
    } else {
        Markdown::new(d.preview_source())
            .key(d.key())
            .block_keys(keys)
            .highlights(hits)
            .selectable(true)
            .tasks_read_only()
            .scroll_wide(true)
            .images(move |source| {
                let cache = cache.as_ref()?;
                if source
                    .get(..8)
                    .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
                {
                    return if network {
                        remote.borrow_mut().image(source, cache)
                    } else {
                        None
                    };
                }
                let base = base.as_ref()?;
                let path = linked_image_in(base, source)?;
                let mut held = handles.borrow_mut();
                if held.len() >= 64 && !held.contains_key(&path) {
                    return None;
                }
                Some(
                    held.entry(path.clone())
                        .or_insert_with(|| cache.file_scaled(path, 780.0, 1.0))
                        .clone(),
                )
            })
            .link_menu(false)
            .on_link_tx(|s: &mut State, url, tx| {
                // Never dispatch file://, executable, or other custom schemes from documents.
                if url.starts_with("https://") || url.starts_with("http://") {
                    let _ = tx.open_url(url);
                } else {
                    s.status = "Only HTTP(S) links can be opened".into();
                }
            })
            .render(&style)
    };
    let split = d.mode == Mode::Split;
    if split {
        scroll_sync::observe_blocks(&mut md, d);
    }
    let content = col()
        .w_full()
        .px(if split { 18. } else { 27. })
        .pt(if split { 27. } else { 48. })
        .pb(35.)
        .child(md);
    let content = if split {
        scroll_sync::observe_content(content, d)
    } else {
        content
    };
    let viewport = col()
        .key(format!("scroll-{}", d.id))
        .grow(1.)
        .min_w(0.)
        .h_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .fill(reading_bg)
        .child(content);
    let viewport = if split {
        scroll_sync::viewport(viewport, d.id, 1)
    } else {
        viewport
    };
    viewport
        .scroll_bar_styled(
            ScrollBarStyle::native(
                if s.dark {
                    rgb(95, 98, 105)
                } else {
                    rgb(211, 211, 211)
                },
                if s.dark {
                    rgb(125, 128, 135)
                } else {
                    rgb(173, 175, 179)
                },
            )
            .inside()
            .always_visible()
            .width(8.),
        )
        .grow(1.)
        .h_full()
        .min_w(0.)
}

pub(super) fn outline(s: &State, nav_bg: Color) -> El {
    let t = tok::theme(s.dark);
    let d = &s.docs[s.active];
    col()
        .w(238.0)
        .h_full()
        .fill(nav_bg)
        .padding(12.0)
        .gap(8.0)
        .child(
            text(if d.large.is_some() {
                "ON THIS PAGE"
            } else {
                "CONTENTS"
            })
            .font(type_::LABEL)
            .color(t.text_secondary),
        )
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .children(d.outline.iter().enumerate().map(|(i, h)| {
                    let key = format!("heading-{}-{}", d.id, i);
                    el().w_full()
                        .px(8.0 + (h.level.saturating_sub(1).min(4) as f32) * 10.0)
                        .py(6.0)
                        .radius(5.0)
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .role("button")
                        .focusable(true)
                        .key(format!("toc-{}-{i}", d.id))
                        .child(text(h.title.clone()).font(type_::LABEL).color(t.text))
                        .on_press(move |_: &mut State, tx: &mut Tx| {
                            tx.scroll_into_view(key.clone())
                        })
                })),
        )
}
