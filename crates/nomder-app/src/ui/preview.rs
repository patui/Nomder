use super::{preview_style, scroll_sync};
use crate::workspace::{Document, Hits, Mode, State};
use nomder_core::{
    files::linked_image_in,
    frontmatter::{self, FrontmatterBlock, FrontmatterProperty, FrontmatterState},
    preview_style::Style,
};
use rune::{
    Color, El, ScrollSpec, Tx, col, icon, row, text, tok,
};
use rune_kit::{
    Kit, Markdown, ScrollBar,
    markdown::{Dialect, MarkdownStyle},
};
use std::{
    cell::RefCell,
    collections::HashMap,
    path::Path,
};

// Keep the lean existing path for short notes; Rune also requires enough
// top-level blocks to create a window. Use the same parsed document and styling,
// never replace the rich preview with text chunks or page the editable file.
/// Top margin, in points, between the preview viewport's top edge and a heading
/// reached from the Outline or a `#heading` anchor. Small enough to keep the
/// heading inside the Outline's active-heading band (56 pt below the top).
pub(crate) const HEADING_TOP_MARGIN: f32 = 16.;

/// Place heading `index` of document `id` at [`HEADING_TOP_MARGIN`] below the
/// preview viewport's top, regardless of the current scroll position. The jump
/// is programmatic and clamps at the document's ends.
pub(crate) fn scroll_heading_to_top(tx: &mut rune::Tx, id: u64, index: usize) {
    let generation = HEADING_JUMP_GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    // The target may already be mounted: measure where its painted text sits inside the
    // keyed block before this commit, so the jump lands the text itself at the margin.
    tx.read_elements(move |_: &mut State, elements, tx| {
        let inset = painted_heading_inset(elements, id, index).unwrap_or(0.);
        tx.scroll_key_to(format!("heading-{id}-{index}"), HEADING_TOP_MARGIN - inset);
    });
    // A target that was not mounted yet is corrected from the polls that follow the jump.
    HEADING_JUMP_PENDING.with(|pending| {
        *pending.borrow_mut() = Some(PendingHeadingJump { id, index, generation, polls: 0 });
    });
}

static HEADING_JUMP_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

struct PendingHeadingJump {
    id: u64,
    index: usize,
    generation: u64,
    polls: u8,
}

thread_local! {
    static HEADING_JUMP_PENDING: std::cell::RefCell<Option<PendingHeadingJump>> = const { std::cell::RefCell::new(None) };
}

/// Polls to keep watching a heading jump while its windowed layout settles.
const HEADING_CORRECTION_POLLS: u8 = 12;

/// Finish a heading jump whose target was not mounted when it was requested: once the
/// windowed block is laid out, move its painted heading text (not just the keyed wrapper,
/// which includes the collapsed top margin as padding) to [`HEADING_TOP_MARGIN`] (#59).
pub(crate) fn poll_heading_top_align(tx: &mut rune::Tx) {
    let Some((id, index, generation)) = HEADING_JUMP_PENDING.with(|pending| {
        pending.borrow().as_ref().map(|p| (p.id, p.index, p.generation))
    }) else {
        return;
    };
    if HEADING_JUMP_GENERATION.load(std::sync::atomic::Ordering::Relaxed) != generation {
        HEADING_JUMP_PENDING.with(|pending| *pending.borrow_mut() = None);
        return;
    }
    tx.read_elements(move |s: &mut State, elements, tx| {
        let done = HEADING_JUMP_PENDING.with(|pending| {
            let mut pending = pending.borrow_mut();
            let Some(p) = pending.as_mut() else { return true };
            if p.generation != generation || HEADING_JUMP_GENERATION.load(std::sync::atomic::Ordering::Relaxed) != generation {
                return false;
            }
            p.polls += 1;
            let expired = p.polls > HEADING_CORRECTION_POLLS;
            let rect = |key: String| {
                elements
                    .iter()
                    .find(|e| e.key.as_deref() == Some(key.as_str()))
                    .map(|e| e.rect)
            };
            let active = s.active_id() == Some(id);
            if !active || expired {
                return true;
            }
            let (Some([_, top, _, height]), Some(inset), Some(wrapper)) = (
                rect(format!("scroll-{id}")),
                painted_heading_inset(elements, id, index),
                rect(format!("heading-{id}-{index}")),
            ) else {
                return false;
            };
            let painted_rel = wrapper[1] + inset - top;
            let wrapper_rel = wrapper[1] - top;
            if inset <= 0.5 || (painted_rel - HEADING_TOP_MARGIN).abs() <= 0.5 {
                return true;
            }
            // Only nudge a jump that left the keyed block at the margin. A block clamped at
            // the document end, or a view the reader has since scrolled, is left alone.
            let placed_by_jump =
                wrapper_rel <= HEADING_TOP_MARGIN + 0.5 && wrapper_rel >= HEADING_TOP_MARGIN - inset - 1.;
            if !placed_by_jump || painted_rel >= height {
                return true;
            }
            tx.scroll_key_to(format!("heading-{id}-{index}"), HEADING_TOP_MARGIN - inset);
            true
        });
        if done {
            HEADING_JUMP_PENDING.with(|pending| {
                let mut pending = pending.borrow_mut();
                if pending.as_ref().is_some_and(|p| p.generation == generation) {
                    *pending = None;
                }
            });
        }
    });
    tx.wake_after(std::time::Duration::ZERO);
}

/// Distance from the top of the keyed element `heading-{id}-{index}` to the heading text
/// actually painted for it, or `None` when the heading is not mounted.
///
/// In the ordinary preview the key sits on the heading itself (its top margin is outside the
/// keyed box). A windowed preview instead keys the virtual block wrapper, which carries the
/// collapsed top margin as inner padding, so the painted heading starts below the key.
fn painted_heading_inset(elements: &[rune::ElementInfo], id: u64, index: usize) -> Option<f32> {
    let key = format!("heading-{id}-{index}");
    let wrapper = elements.iter().find(|e| e.key.as_deref() == Some(key.as_str()))?;
    if wrapper.role == "heading" {
        return Some(0.);
    }
    let prefix = format!("{}/", wrapper.path);
    let painted = elements
        .iter()
        .filter(|e| e.role == "heading" && e.path.starts_with(&prefix))
        .map(|e| e.rect[1])
        .min_by(f32::total_cmp)?;
    Some((painted - wrapper.rect[1]).max(0.))
}

pub(super) fn windowed(d: &Document) -> bool {
    d.preview_key().is_some()
}

pub(crate) fn dialect() -> Dialect {
    Dialect::new().html_as_text(true).autolink_code(true)
}

thread_local! {
    /// Collapse state for quiet frontmatter property cards, keyed by preview identity.
    static FRONTMATTER_COLLAPSED: RefCell<HashMap<u64, bool>> = RefCell::new(HashMap::new());
    /// Dedup privacy-safe frontmatter diagnostics by (identity, revision).
    static FRONTMATTER_LOGGED: RefCell<Option<(u64, u64)>> = const { RefCell::new(None) };
}

fn frontmatter_collapsed(identity: u64) -> bool {
    FRONTMATTER_COLLAPSED.with(|m| m.borrow().get(&identity).copied().unwrap_or(false))
}

fn toggle_frontmatter(identity: u64) {
    FRONTMATTER_COLLAPSED.with(|m| {
        let mut map = m.borrow_mut();
        let next = !map.get(&identity).copied().unwrap_or(false);
        map.insert(identity, next);
    });
}

fn note_frontmatter(identity: u64, revision: u64, fm: &frontmatter::FrontmatterSplit<'_>) {
    if fm.state == FrontmatterState::None {
        return;
    }
    let skip = FRONTMATTER_LOGGED.with(|slot| {
        let mut slot = slot.borrow_mut();
        if *slot == Some((identity, revision)) {
            true
        } else {
            *slot = Some((identity, revision));
            false
        }
    });
    if skip {
        return;
    }
    crate::app_log::app_log!(
        crate::app_log::Level::Info,
        "preview",
        "frontmatter_parse",
        "frontmatter_state" => crate::app_log::Value::Code(fm.state.as_str()),
        "property_count" => crate::app_log::Value::Count(fm.property_count() as u64),
        "rest_offset" => crate::app_log::Value::Count(fm.rest_offset as u64),
    );
}

fn frontmatter_header(
    s: &State,
    k: &Kit,
    identity: u64,
    fm: &frontmatter::FrontmatterSplit<'_>,
    github: Option<preview_style::GitHub>,
) -> Option<El> {
    note_frontmatter(identity, s.active_doc()?.preview_revision, fm);
    match &fm.block {
        Some(FrontmatterBlock::Properties(props)) if !props.is_empty() => {
            Some(properties_card(s, k, identity, props, github))
        }
        Some(FrontmatterBlock::YamlFallback(raw)) => Some(yaml_fallback_card(s, k, raw, github)),
        Some(FrontmatterBlock::Empty) | Some(FrontmatterBlock::Properties(_)) | None => None,
    }
}

fn properties_card(
    s: &State,
    k: &Kit,
    identity: u64,
    props: &[FrontmatterProperty],
    github: Option<preview_style::GitHub>,
) -> El {
    let tokens = s.theme_tokens();
    let (muted, border, surface, text_color) = if let Some(g) = github {
        (g.muted_color(), g.line_color(), g.surface_color(), g.text_color())
    } else {
        (
            super::theme::color(tokens.text_muted),
            super::theme::color(tokens.divider),
            super::theme::color(tokens.surface_secondary),
            super::theme::color(tokens.text_primary),
        )
    };
    let collapsed = frontmatter_collapsed(identity);
    let glyph = if collapsed { k.glyph.caret_right } else { k.glyph.chevron_down };
    let count = props.len();
    let title = if count == 1 { "1 property".into() } else { format!("{count} properties") };
    let trigger = row()
        .key(format!("frontmatter-toggle-{identity}"))
        .w_full()
        .min_w(0.)
        .h(28.)
        .center_y()
        .gap(6.)
        .px(8.)
        .radius(6.)
        .hover_fill(surface)
        .help(if collapsed { "Show frontmatter properties" } else { "Hide frontmatter properties" })
        .child(icon(glyph, 12.).color(muted).a11y_hidden())
        .child(
            text(title)
                .font(tok::type_::LABEL)
                .color(muted)
                .selectable(false)
        )
        .on_press(move |_: &mut State, tx: &mut Tx| { toggle_frontmatter(identity); tx.live_only(); });
    let mut card = col()
        .key(format!("frontmatter-{identity}"))
        .w_full()
        .min_w(0.)
        .mb(12.)
        .radius(8.)
        .border(1., border)
        .fill(surface)
        .child(trigger);
    if !collapsed {
        for prop in props {
            card = card.child(
                row()
                    .w_full()
                    .min_w(0.)
                    .px(10.)
                    .py(4.)
                    .gap(12.)
                    .child(
                        text(prop.key.clone())
                            .font(tok::type_::LABEL)
                            .color(muted)
                            .selectable(true)
                            .w(120.)
                    )
                    .child(
                        text(prop.value.clone())
                            .color(text_color)
                            .selectable(true)
                            .w(0.)
                            .grow(1.)
                            .wrap_anywhere()
                    ),
            );
        }
    }
    card
}

fn yaml_fallback_card(
    s: &State,
    k: &Kit,
    raw: &str,
    github: Option<preview_style::GitHub>,
) -> El {
    let tokens = s.theme_tokens();
    let (muted, border, surface) = if let Some(g) = github {
        (g.muted_color(), g.line_color(), g.surface_color())
    } else {
        (
            super::theme::color(tokens.text_muted),
            super::theme::color(tokens.divider),
            super::theme::color(tokens.surface_secondary),
        )
    };
    let fence = format!(
        "```yaml\n{}\n```",
        raw.trim_end_matches(['\r', '\n'])
    );
    let style = content_style(s, k, github);
    let md = Markdown::borrowed().dialect(dialect()).render_str(&style, &fence);
    col()
        .key("frontmatter-yaml-fallback")
        .w_full()
        .min_w(0.)
        .mb(12.)
        .radius(8.)
        .border(1., border)
        .fill(surface)
        .px(8.)
        .pt(6.)
        .pb(4.)
        .child(text("YAML").font(tok::type_::LABEL).color(muted).selectable(false))
        .child(md)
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

fn block_start_at(d: &Document, byte: usize) -> Option<usize> {
    let i = d.blocks.partition_point(|&start| start <= byte).checked_sub(1)?;
    d.blocks.get(i).copied()
}

pub(super) fn row_key_at(d: &Document, byte: usize) -> Option<String> {
    let start = block_start_at(d, byte)?;
    Some(match d.outline.binary_search_by_key(&start, |h| h.offset) {
        Ok(index) => format!("heading-{}-{index}", d.id),
        Err(_) => scroll_sync::key(d, start),
    })
}

fn content_style(s: &State, k: &Kit, github: Option<preview_style::GitHub>) -> MarkdownStyle {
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
        || preview_style::nomder_content(content_kit, s.is_dark(), family),
        |colors| colors.markdown_content(content_kit, family),
    );
    preview_style::consistent_tables(style, k, s, github)
}

pub(super) fn table_find_target(s: &State, d: &Document, byte: usize, outer: &str) -> Option<String> {
    let key = d.preview_key()?;
    let fm = frontmatter::split(d.preview_source());
    let start = block_start_at(d, byte)?.checked_sub(fm.rest_offset)?;
    let byte = byte.checked_sub(fm.rest_offset)?;
    let row = Markdown::cached_windowed_table_body_row(fm.body, key, dialect(), start, byte)?;
    let kit = super::theme::kit_for(s);
    let github = (s.preview_style.selected() == Style::GitHub).then(|| preview_style::GitHub::for_state(s, &kit));
    let style = content_style(s, &kit, github);
    let known_width = d.reading_position.body_widths[usize::from(d.mode == Mode::Split)].is_some();
    Some(Markdown::windowed_table_body_row_selector(outer, row, &style, known_width))
}

/// Horizontal inset of Preview content: compact industry-standard padding (#149).
pub(super) fn content_padding(split: bool) -> f32 {
    if split { 12. } else { 16. }
}

pub(super) fn pane(s: &State, k: &Kit, reading_bg: Color, hits: Option<&Hits>) -> El {
    let d = s.active_doc().expect("pane requires an active tab");
    // Same scope as async document Find; small and paged previews retain the
    // existing renderer entrypoint. A text-input commit is not a document
    // projection commit. Reuse the actual scrollport subtree for unchanged
    // presentation, preserving Rune's virtual rows, selection and handlers.
    if super::panels::find_visible(s) && crate::workspace::PreviewSearch::asynchronous(d)
        && windowed(d) && d.mode.preview() {
        let split = d.mode == Mode::Split;
        let revision = d.preview_revision;
        let style = s.preview_style.selected() == Style::GitHub;
        let color_bits = |c: Color| [c.r.to_bits(), c.g.to_bits(), c.b.to_bits(), c.a.to_bits()];
        let version = (
            (d.preview_identity(), revision, split, &d.path,
             d.reading_position.body_widths[usize::from(split)]),
            (s.theme.resolved(), style, s.appearance.preview_revision(), k.text_scale().to_bits(),
             color_bits(reading_bg), k.forced.map(color_bits)),
            (s.preview_search.surface_stamp(), s.remote_images_enabled,
             frontmatter_collapsed(d.preview_identity()),
             crate::animated_images::reduced_motion(),
             rune_kit::mermaid::web_ready_generation(),
             rune_kit::syntax::web_ready_generation()),
            (s.code_copy().visible(d), d.code_blocks.visible(revision, hits),
             d.code_blocks.wrap_overrides(revision)),
        );
        return rune::memo(format!("preview-retained-{}", d.id), version,
            || build_pane(s, k, reading_bg, hits)).grow(1.).h_full().min_w(0.);
    }
    build_pane(s, k, reading_bg, hits)
}

fn build_pane(s: &State, k: &Kit, reading_bg: Color, hits: Option<&Hits>) -> El {
    let t = super::theme::tok_for(s);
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
    let fm = frontmatter::split(d.preview_source());
    let rest = fm.rest_offset;
    let body = fm.body;
    let mut keys: Vec<_> = d
        .outline
        .iter()
        .enumerate()
        .filter_map(|(i, h)| h.offset.checked_sub(rest).map(|byte| (byte, format!("heading-{}-{i}", d.id))))
        .collect();
    keys.extend(
        d.blocks
            .iter()
            .filter_map(|&byte| byte.checked_sub(rest).map(|b| (b, scroll_sync::key(d, byte)))),
    );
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
        .then(|| preview_style::GitHub::for_state(s, k));
    let header = if disk_hit.is_none() && !d.literal_page() {
        frontmatter_header(s, k, d.preview_identity(), &fm, github)
    } else {
        None
    };
    let prefs = s.appearance.current();
    let style = content_style(s, k, github);
    let split = d.mode == Mode::Split;
    let body_width = d.reading_position.body_widths[usize::from(split)];
    let reading_bg = github.map_or(reading_bg, |colors| colors.background.alpha(reading_bg.a));
    let (mut md, has_table) = if let Some((before, hit, after)) = disk_hit {
        let source = |s: &str| text(s.to_owned()).color(t.text)
            .font(super::typography::literal_style(prefs))
            .wrap_anywhere().selectable(true).w_full();
        (
            col().key(d.key()).w_full()
                .child(source(before))
                .child(source(hit).key(format!("disk-hit-{}",d.id)).fill(t.card))
                .child(source(after)),
            false,
        )
    } else if d.literal_page() {
        (
            text(d.preview_source())
                .key(d.key())
                .color(t.text)
                .font(super::typography::literal_style(prefs))
                .wrap_anywhere()
                .selectable(true)
                .w_full(),
            false,
        )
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
        let copied = s.code_copy().visible(d);
        let code_folds = d.code_blocks.visible(d.preview_revision, hits);
        let diff_folds = code_folds.clone();
        // Leave Rune's default scroll path untouched until the user opts a block into wrap.
        let builder = if let Some(wrapped) = d.code_blocks.wrap_overrides(d.preview_revision) {
            builder.code_wrap_key(wrapped.clone()).code_wrap(move |index, _| wrapped.contains(&index))
        } else { builder };
        let r = s.theme.resolved();
    let code_frame_key = (preview_id, copied, r.id, r.dark, r.high_contrast, code_folds.clone());
        let dark = s.is_dark();
        let image_base = base.clone();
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
                    frame.language,
                    code_folds.at(frame.index, false),
                    Some(frame.wrapped),
                )
            })
            .code_frame_key(code_frame_key)
            .diff_frame(move |card, frame| {
                super::code_copy::frame(
                    card,
                    &diff_kit,
                    preview_id,
                    copied,
                    frame.index,
                    true,
                    frame.source,
                    Some("diff"),
                    diff_folds.at(frame.index, true),
                    None,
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
            .highlights(hits.into_iter().flat_map(|hits| {
                hits.iter().cloned().map(|fragments| {
                    if rest == 0 {
                        fragments
                    } else {
                        fragments
                            .into_iter()
                            .filter_map(|r| {
                                Some(r.start.checked_sub(rest)?..r.end.checked_sub(rest)?)
                            })
                            .collect()
                    }
                })
            }))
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
                // Each rendered placement owns its visibility: the same source embedded twice
                // must not share one playback slot, or scrolling one copy offscreen pauses the
                // other copy that is still visible (#162).
                let slot = if frame.placement.is_empty() {
                    format!("preview-{doc_id}-{src}")
                } else {
                    format!("preview-{doc_id}-{}", frame.placement)
                };
                let el = crate::animated_images::preview_frame(el, &image, slot);
                el.image_menu(menu).on_press(move |s: &mut State, _tx: &mut Tx| {
                    super::preview_media::open(s, image.clone(), size, alt.clone(), src.clone());
                })
            })
            .link_menu(false)
            .link_targets(State::preview_link_target)
            .link_help(|url| Some(url.to_owned()))
            .on_link_secondary(|s: &mut State, url, _, tx| {
                tx.copy(url.to_owned());
                s.status = "Copied link address".into();
            })
            .on_link_tx(|s: &mut State, url, tx| {
                // Never dispatch file://, executable, or other custom schemes from documents.
                // HTTP(S) opens in the browser; #anchors and relative documents navigate inside Nomder.
                s.follow_preview_link(url, tx);
            });
        // Preview surfaces (standalone Preview and Split's preview pane) are
        // strictly read-only (#252): never bind task toggles that mutate source.
        builder = builder.tasks_read_only();
        builder.render_str_with_table_width(&style, body, body_width.map(|w| w as f32))
    };
    if !windowed && disk_hit.is_none() && !d.literal_page() {
        scroll_sync::observe_blocks(&mut md, d);
    }
    let content = {
        let mut col = col()
            .w_full()
            .px(content_padding(split))
            .pt(16.)
            .pb(24.);
        if let Some(header) = header {
            col = col.child(header);
        }
        col.child(md)
    };
    let content = if !windowed && disk_hit.is_none() && !d.literal_page() {
        scroll_sync::observe_content(content, d)
    } else {
        content
    };
    let viewport = col()
        .key(format!("scroll-{}", d.id))
        .role("region")
        .label("Markdown preview")
        .focusable(true)
        .tab_index(-1)
        .grow(1.)
        .min_w(0.)
        .h_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .scroll_anchor()
        .fill(reading_bg)
        .child(content);
    let viewport = super::theme::material::surface(s, viewport);
    let layout = if disk_hit.is_some() {
        crate::workspace::PreviewLayout::DiskMatch
    } else if d.literal_page() {
        crate::workspace::PreviewLayout::Literal
    } else {
        crate::workspace::PreviewLayout::Markdown { github: github.is_some(), split }
    };
    let viewport = super::reading_position::viewport(
        viewport, d.id, layout, s.appearance.preview_revision(),
        body_width.filter(|_| has_table), has_table, (d.preview_identity(), d.preview_revision),
    );
    viewport
        .scroll_bar_styled(
            super::scroll_sync::document_scrollbar_tokens(s.theme_tokens()),
        )
        .grow(1.)
        .h_full()
        .min_w(0.)
}

