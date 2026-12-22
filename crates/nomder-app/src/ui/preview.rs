use super::{preview_style, scroll_sync, theme::rgb};
use crate::workspace::{Document, Hits, Mode, State};
use nomder_core::{files::linked_image_in, preview_style::Style};
use rune::{
    Color, Cursor, El, ScrollSpec, Tx, col, el, text,
    tok::{self, type_},
};
use rune_kit::{
    Kit, Markdown, ScrollBar, ScrollBarStyle,
    markdown::Dialect,
};
use std::{borrow::Cow, path::Path};

// Keep the lean existing path for short notes; Rune also requires enough
// top-level blocks to create a window. Use the same parsed document and styling,
// never replace the rich preview with text chunks or page the editable file.
pub(super) fn windowed(d: &Document) -> bool {
    d.preview_key().is_some()
}

pub(crate) fn dialect() -> Dialect {
    Dialect::new().html_as_text(true).autolink_code(true)
}

fn http_link(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

fn https_image(source: &str) -> bool {
    source
        .get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
}

/// Whether the preview would attempt to load this Markdown image source.
pub(crate) fn image_loadable(s: &State, source: &str) -> bool {
    if https_image(source) {
        return s.remote_images_enabled;
    }
    let Some(base) = s
        .active_doc()
        .and_then(|d| d.path.as_ref())
        .and_then(|p| p.parent())
    else {
        return false;
    };
    linked_image_in(base, source).is_some()
}

/// Load a preview image through the existing local and remote pipelines.
pub(crate) fn decode_image(s: &State, source: &str) -> Option<rune::Image> {
    let cache = s.images.as_ref()?;
    if https_image(source) {
        return if s.remote_images_enabled {
            s.remote_images.borrow_mut().image(source, cache)
        } else {
            None
        };
    }
    let base = s.active_doc()?.path.as_ref()?.parent()?;
    let path = linked_image_in(base, source)?;
    if let Some(image) = s.image_handles.borrow().get(&path).cloned() {
        return Some(image);
    }
    Some(crate::local_images::load(cache, path))
}

pub(super) fn row_key_at(d: &Document, byte: usize) -> Option<String> {
    let i = d
        .blocks
        .partition_point(|&start| start <= byte)
        .checked_sub(1)?;
    let start = d.blocks[i];
    Some(match d.outline.binary_search_by_key(&start, |h| h.offset) {
        Ok(index) => format!("heading-{}-{index}", d.id),
        Err(_) => scroll_sync::key(d, start),
    })
}

pub(super) fn pane(s: &State, k: &Kit, reading_bg: Color, hits: Option<&Hits>) -> El {
    let t = tok::theme(s.dark);
    let d = s.active_doc().expect("pane requires an active tab");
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
    let windowed = windowed(d);
    let mut keys: Vec<_> = d
        .outline
        .iter()
        .enumerate()
        .map(|(i, h)| (h.offset, format!("heading-{}-{i}", d.id)))
        .collect();
    if d.mode == Mode::Split || windowed {
        keys.extend(
            d.blocks
                .iter()
                .map(|&byte| (byte, scroll_sync::key(d, byte))),
        );
    }
    let disk_hit = d.large.as_ref().and_then(|r| {
        let (q, at) = r.hit.as_ref()?;
        let start = usize::try_from(at.checked_sub(r.pages[r.current].start)?).ok()?;
        let end = start.saturating_add(q.len()).min(r.text.len());
        Some((r.text.get(..start)?, r.text.get(start..end)?, r.text.get(end..)?))
    });
    // Raw paged text and disk-Find output are not Markdown previews.
    let github = (s.preview_style.selected() == Style::GitHub
        && disk_hit.is_none()
        && !d.literal_page())
        .then(|| preview_style::GitHub::new(s.dark));
    let prefs = s.appearance.current();
    let text_kit;
    let content_kit = if prefs.preview_percent == 100 {
        k
    } else {
        text_kit = k.with_text_scale(k.text_scale() * f32::from(prefs.preview_percent) / 100.);
        &text_kit
    };
    let family = super::typography::font(&prefs.preview_family, rune::tok::Family::Sans);
    let style = github.map_or_else(
        || preview_style::nomder_content(content_kit, s.dark, family),
        |colors| colors.markdown_content(content_kit, family),
    );
    let reading_bg = github.map_or(reading_bg, |colors| colors.background);
    let mut md = if let Some((before, hit, after)) = disk_hit {
        let source = |s: &str| text(s.to_owned()).color(t.text)
            .font(super::typography::literal_style(prefs))
            .wrap_anywhere().selectable(true).w_full();
        col().key(d.key()).w_full()
            .child(source(before))
            .child(source(hit).key(format!("disk-hit-{}",d.id)).fill(t.card))
            .child(source(after))
    } else if d.literal_page() {
        text(d.preview_source())
            .key(d.key())
            .color(t.text)
            .font(super::typography::literal_style(prefs))
            .wrap_anywhere()
            .selectable(true)
            .w_full()
    } else {
        let builder = Markdown::borrowed();
        let builder = if let Some(key) = d.preview_key() {
            builder.stream_key(key)
        } else {
            builder
        };
        let kit = k.clone();
        let diff_kit = k.clone();
        let diagram_kit = k.clone();
        let preview_id = (d.id, d.preview_identity(), d.preview_revision);
        let copied = s.code_copy.visible(d);
        let dark = s.dark;
        let image_base = base.clone();
        let editable = d.editable();
        let doc_id = d.id;
        let mut builder = builder
            .dialect(dialect())
            .code_frame(move |card, frame| {
                super::code_copy::frame(
                    card,
                    &kit,
                    preview_id,
                    copied,
                    frame.index,
                    false,
                    frame.source,
                )
            })
            .code_frame_key((preview_id, copied, dark))
            .diff_frame(move |card, frame| {
                super::code_copy::frame(
                    card,
                    &diff_kit,
                    preview_id,
                    copied,
                    frame.index,
                    true,
                    frame.source,
                )
            })
            .diagram_frame(move |card, frame| {
                super::code_copy::diagram_frame(
                    card,
                    &diagram_kit,
                    preview_id,
                    copied,
                    frame.index,
                    frame.source,
                )
            })
            .diagram_frame_key((preview_id, copied, dark))
            .key(d.key())
            .block_keys(keys)
            .windowed(windowed)
            .highlights(hits.into_iter().flat_map(|hits| hits.iter().cloned()))
            .selectable(true)
            .scroll_wide(true)
            .wrap_anywhere(true)
            .images(move |source| {
                let cache = cache.as_ref()?;
                if https_image(source) {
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
                    if !windowed {
                        return None;
                    }
                    // Lazy remounts must be allowed to open images lower in
                    // the document. Live rows retain their own image handles.
                    if let Some(old) = held.keys().next().cloned() {
                        held.remove(&old);
                    }
                }
                Some(
                    held.entry(path.clone())
                        .or_insert_with(|| crate::local_images::load(cache, path))
                        .clone(),
                )
            })
            .image_frame(move |el, frame| {
                let image = frame.image.clone();
                let size = image
                    .size()
                    .map(|[w, h]| [w as f32, h as f32])
                    .unwrap_or([1., 1.]);
                let alt = frame.alt.to_owned();
                let src = frame.src.to_owned();
                let mut menu = rune::ImageMenu::new(frame.image);
                if http_link(&src) {
                    menu = menu.address(src.clone());
                } else if let Some(folder) = image_base.as_ref()
                    && let Some(path) = linked_image_in(folder, &src)
                {
                    menu = menu.save_path(path);
                }
                el.image_menu(menu).on_press(move |s: &mut State, _tx: &mut Tx| {
                    super::preview_media::open(s, image.clone(), size, alt.clone(), src.clone());
                })
            })
            .link_menu(false)
            .link_targets(http_link)
            .link_help(|url| Some(url.to_owned()))
            .on_link_secondary(|s: &mut State, url, _, tx| {
                tx.copy(url.to_owned());
                s.status = "Copied link address".into();
            })
            .on_link_tx(|s: &mut State, url, tx| {
                // Never dispatch file://, executable, or other custom schemes from documents.
                if http_link(url) {
                    let _ = tx.open_url(url);
                } else {
                    s.status = "Only HTTP(S) links can be opened".into();
                }
            });
        if editable {
            builder = builder.on_task_tx(move |s: &mut State, _, offset, checked, tx| {
                let Some(d) = s.docs.iter_mut().find(|d| d.id == doc_id) else {
                    return;
                };
                if !d.toggle_task(offset, checked) {
                    return;
                }
                d.refresh_markdown();
                s.search_index = None;
                s.note_edit(doc_id, tx);
            });
        } else {
            builder = builder.tasks_read_only();
        }
        builder.render_str(&style, d.preview_source())
    };
    let split = d.mode == Mode::Split;
    if split && !windowed {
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
    let layout = if disk_hit.is_some() {
        crate::workspace::PreviewLayout::DiskMatch
    } else if d.literal_page() {
        crate::workspace::PreviewLayout::Literal
    } else {
        crate::workspace::PreviewLayout::Markdown { github: github.is_some(), split }
    };
    let viewport = super::reading_position::viewport(viewport, d.id, layout, s.appearance.preview_revision());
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
    let d = s.active_doc().expect("pane requires an active tab");
    let list = col()
        .key(format!("outline-scroll-{}", d.id))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    let list = if d.outline.len() > 256 {
        list.child(
            col()
                .key("outline-rows")
                .w_full()
                .growth(rune::GrowthSpec::default())
                .virtual_rows(
                    d.outline.len(),
                    32.,
                    |_: &State, i| Cow::Owned(format!("outline-row-{i}")),
                    |s: &State, i| {
                        if let Some(d) = s.active_doc()
                            && i < d.outline.len()
                        {
                            col().w_full().child(outline_row(d, i, s.dark))
                        } else {
                            el()
                        }
                    },
                )
                .virtual_rows_version(d.preview_revision),
        )
    } else {
        list.children((0..d.outline.len()).map(|i| outline_row(d, i, s.dark)))
    };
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
        .child(list)
}

fn outline_row(d: &Document, i: usize, dark: bool) -> El {
    let t = tok::theme(dark);
    let h = &d.outline[i];
    let key = format!("heading-{}-{i}", d.id);
    let scope = format!("scroll-{}", d.id);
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
            tx.scroll_into_view_in(scope.clone(), key.clone());
        })
}
