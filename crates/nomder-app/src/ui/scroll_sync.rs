//! Map the two split viewports through corresponding Markdown blocks, not raw pixels.
//! Only user scroll gestures drive the other pane; mirrored jumps cannot echo back.
use super::preview;
use crate::workspace::{BlockId, Document, Mode, State};
use rune::{El, ScrollAnchor, ScrollPos, ScrollSource, Tx};

/// The one document scrollbar shared by the Editor, Preview, Continuous and Live
/// Edit viewports: native, inside, always visible, 8 px. `hover_width` matches
/// `width`, so hovering or dragging the thumb never changes its width (Rune's
/// `native` default `hover_width` is 4 px). Equal widths also keep Rune's
/// certified `PoseOnly` GPU scroll-chrome fast path.
pub(super) fn document_scrollbar(dark: bool) -> rune_kit::ScrollBarStyle {
    let t = nomder_core::theme::generated::lookup(nomder_core::theme::ThemeId::Neutral, dark, false);
    document_scrollbar_tokens(t)
}

pub(super) fn document_scrollbar_tokens(t: &nomder_core::theme::ThemeTokens) -> rune_kit::ScrollBarStyle {
    rune_kit::ScrollBarStyle::native(
        super::theme::color(t.scrollbar_thumb),
        super::theme::color(t.scrollbar_thumb_hover),
    )
    .inside()
    .always_visible()
    .width(8.)
    .hover_width(8.)
}

pub(super) fn viewport(el: El, id: u64, side: usize) -> El {
    el.on_scroll_offset_state(move |s: &mut State, pos, tx| {
        let dismissed = matches!(pos.source, ScrollSource::Direct | ScrollSource::Momentum)
            && s.dismiss_slash_on_scroll(id);
        if !dismissed { tx.live_only(); }
        if side == 0 {
            if matches!(pos.source, ScrollSource::Direct | ScrollSource::Momentum) {
                if let Some(d) = s.active_doc_mut().filter(|d| d.id == id) {
                    d.scroll_sync.editor_reflow = None;
                    // A manual editor scroll supersedes a deferred Outline reveal.
                    d.scroll_sync.outline_reveal = None;
                    crate::workspace::view_anchor::cancel_pending_by_user_scroll(d, "editor", pos.offset[1]);
                    d.view_anchor.current = Some(crate::workspace::view_anchor::capture_from_editor(d, pos));
                    if d.mode == Mode::Split {
                        d.view_anchor.last_split_side = 0;
                    }
                }
            }
            if restore_editor_font(s, id, Some(pos), tx) { return; }
            if let Some(offset) = s.history.workbench.editor_mounted(id, pos.max[1]).or_else(||s.settings.editor_mounted(id, pos.max[1])) {
                tx.scroll_to_instant(format!("editor-scroll-{id}"), offset[0], offset[1]);
                return;
            }
            if let Some(d) = s.active_doc_mut().filter(|d| d.id == id) {
                reconcile_editor_anchor_after_layout(d, tx);
                if try_apply_editor_restore(d, Some(pos), tx) {
                    d.scroll_sync.positions[0] = pos;
                    return;
                }
            }
        }
        if let Some(d) = s.active_doc_mut().filter(|d| d.id == id) {
            if d.mode == Mode::Editor && side == 0 {
                d.scroll_sync.positions[0] = pos;
            } else {
                observe_scroll(d, side, pos, tx);
            }
        }
        if side == 0 {
            crate::workspace::incremental_md::observe_source_scroll(s, id, pos);
        }
    })
}

pub(super) fn restore_editor_font(
    s: &mut State, id: u64, position: Option<ScrollPos>, tx: &mut Tx,
) -> bool {
    let Some(d) = s.active_doc_mut().filter(|d| d.id == id && d.mode.editor()) else {
        return false;
    };
    let Some(reflow) = &d.scroll_sync.editor_reflow else { return false; };
    let viewport = format!("editor-scroll-{id}");
    let completed = if let Some(anchor) = reflow.anchor {
        d.scroll_sync.source.is_wrap_settled()
            && d.scroll_sync.source.scroll_to_anchor(tx, viewport, anchor).is_some()
    } else if let Some(pos) = position.filter(|p| p.max[1] > 0.5) {
        tx.scroll_to_instant(viewport, pos.offset[0], (reflow.fraction * pos.max[1]).clamp(0., pos.max[1]));
        true
    } else {
        false
    };
    if completed {
        d.scroll_sync.editor_reflow = None;
        // A settings return may also have queued the old pixel offset. Prefer the
        // reflow bookmark after a font changes wrapping or line heights.
        let _ = s.settings.editor_mounted(id, f32::MAX);
    }
    true
}

pub(super) fn observe_scroll(d: &mut Document, side: usize, pos: ScrollPos, tx: &mut Tx) {
    if d.mode != Mode::Split {
        return;
    }
    let id = d.id;
    let before = d.scroll_sync.positions[side];
    d.scroll_sync.positions[side] = pos;
    if d.stale_preview() {
        return;
    }
    if !matches!(pos.source, ScrollSource::Direct | ScrollSource::Momentum)
        || (before.offset[1] - pos.offset[1]).abs() < 0.01
    {
        return;
    }
    if preview::windowed(d) {
        follow_virtual(d, side, pos, tx);
        return;
    }
    let other = d.scroll_sync.positions[1 - side];
    let target = mapped_y(d, side, pos, other);
    if (other.offset[1] - target).abs() > 0.5 {
        let key = if side == 0 {
            format!("scroll-{id}")
        } else {
            format!("editor-scroll-{id}")
        };
        tx.scroll_to_instant(key, other.offset[0], target);
    }
}

// Long previews do not have layout rectangles for offscreen blocks. Resolve a
// keyed virtual row when the editor drives the preview, and read the live visible
// row anchors when the preview drives the editor. Never retain offscreen rectangles.
fn follow_virtual(d: &Document, side: usize, pos: ScrollPos, tx: &mut Tx) {
    let id = d.id;
    let other = d.scroll_sync.positions[1 - side];
    let other_view = if side == 0 {
        format!("scroll-{id}")
    } else {
        format!("editor-scroll-{id}")
    };
    if pos.offset[1] <= 0.5 || pos.offset[1] > pos.max[1] - 0.5 {
        let end = if pos.offset[1] <= 0.5 {
            0.
        } else {
            other.max[1]
        };
        if (other.offset[1] - end).abs() > 0.5 {
            tx.scroll_to_instant(other_view, other.offset[0], end);
        }
        return;
    }
    if let Some(source) = d.scroll_sync.source.snapshot()
        && d.scroll_sync.source.is_wrap_settled()
    {
        if side == 0 {
            let anchor = source.anchor_at_scroll_y(pos.offset[1]);
            if let Some(start) = d
                .blocks
                .get(
                    d.blocks
                        .partition_point(|&p| p <= anchor.byte)
                        .saturating_sub(1),
                )
                .copied()
                && let Some(row) = preview::row_key_at(d, start)
            {
                let y = source.y_for_byte(start) + source.pad_y();
                let local = (pos.offset[1] - y).max(0.);
                tx.scroll_to_anchor(ScrollAnchor::new(row, f64::from(local)));
                return;
            }
        } else {
            tx.read_anchors(
                format!("{}/vblocks", d.key()),
                2,
                move |s: &mut State, anchors, tx| {
                    let Some(d) = s.active_doc() else { return };
                    if d.id != id
                        || d.mode != Mode::Split
                        || !preview::windowed(d)
                        || d.stale_preview()
                        || (d.scroll_sync.positions[1].offset[1] - pos.offset[1]).abs() > 0.5
                    {
                        return;
                    }
                    let other = d.scroll_sync.positions[0];
                    let mut target = mapped_y(d, 1, pos, other);
                    if let Some(source) = d.scroll_sync.source.snapshot()
                        && d.scroll_sync.source.is_wrap_settled()
                    {
                        let mut points = anchors.iter().filter_map(|anchor| {
                            let byte = block_byte(d, anchor.key())?;
                            Some((
                                anchor.local_offset() as f32,
                                source.y_for_byte(byte) + source.pad_y(),
                            ))
                        });
                        if let Some((a, y)) = points.next() {
                            target = y + a.max(0.);
                            if let Some((b, next_y)) = points.next()
                                && a >= 0.
                                && b < 0.
                                && next_y >= y
                            {
                                target = y + (next_y - y) * (a / (a - b));
                            }
                        }
                    }
                    if (target - other.offset[1]).abs() > 0.5 {
                        tx.live_only();
                        tx.scroll_to_instant(
                            other_view,
                            other.offset[0],
                            target.clamp(0., other.max[1]),
                        );
                    }
                },
            );
            return;
        }
    }
    let target = mapped_y(d, side, pos, other);
    if (target - other.offset[1]).abs() > 0.5 {
        tx.scroll_to_instant(other_view, other.offset[0], target);
    }
}

pub(crate) fn block_byte(d: &Document, key: &str) -> Option<usize> {
    if let Some(offset) = key.strip_prefix(&format!("scroll-block-{}-", d.id)) {
        return offset.parse().ok();
    }
    let offset = key.strip_prefix(&format!("heading-{}-", d.id))?;
    d.outline
        .get(offset.parse::<usize>().ok()?)
        .map(|h| h.offset)
}

fn mapped_y(d: &Document, side: usize, pos: ScrollPos, other: ScrollPos) -> f32 {
    let sync = &d.scroll_sync;
    let mut end = [0.; 2];
    end[side] = pos.max[1];
    end[1 - side] = other.max[1];
    let mut anchors = vec![[0., 0.]];
    if let (Some(origin), Some(source)) = (sync.preview.content_y.get(), sync.source.snapshot())
        && sync.source.is_wrap_settled()
    {
        let mut blocks: Vec<_> = sync
            .preview
            .block_y
            .borrow()
            .iter()
            .filter_map(|(&id, &y)| {
                let byte = match id {
                    BlockId::Heading(i) => d.outline.get(i)?.offset,
                    BlockId::Body(byte) => byte,
                };
                Some((byte, y))
            })
            .collect();
        blocks.sort_unstable_by_key(|(byte, _)| *byte);
        for (byte, y) in blocks {
            let point = [source.y_for_byte(byte) + source.pad_y(), y - origin];
            let prev = anchors.last().unwrap();
            if point[0] > prev[0] && point[1] > prev[1] && point[0] < end[0] && point[1] < end[1] {
                anchors.push(point);
            }
        }
    }
    anchors.push(end);
    interpolate(&anchors, side, pos.offset[1])
}

fn interpolate(anchors: &[[f32; 2]], side: usize, y: f32) -> f32 {
    let end = anchors[anchors.len() - 1];
    if end[side] <= 0. || end[1 - side] <= 0. {
        return 0.;
    }
    let y = y.clamp(0., end[side]);
    let i = anchors.partition_point(|a| a[side] < y).max(1);
    let (a, b) = (anchors[i - 1], anchors[i]);
    let k = (y - a[side]) / (b[side] - a[side]);
    a[1 - side] + k * (b[1 - side] - a[1 - side])
}

pub(super) fn key(d: &Document, byte: usize) -> String {
    format!("scroll-block-{}-{byte}", d.id)
}

/// Observe the laid-out rectangles of keyed Markdown blocks and their common
/// content origin. Rune's render tree is touched only here, at the pinned toolkit boundary.
pub(super) fn observe_blocks(el: &mut El, d: &Document) {
    let prefix = format!("scroll-block-{}-", d.id);
    let headings = format!("heading-{}-", d.id);
    let mut stack = vec![el];
    while let Some(el) = stack.pop() {
        let id = el.key_ref().and_then(|key| {
            key.strip_prefix(&prefix)
                .and_then(|s| s.parse().ok())
                .map(BlockId::Body)
                .or_else(|| {
                    key.strip_prefix(&headings)
                        .and_then(|s| s.parse().ok())
                        .map(BlockId::Heading)
                })
        });
        if let Some(id) = id {
            let geometry = d.scroll_sync.preview.clone();
            let revision = d.preview_revision;
            let mut block = std::mem::replace(el, rune::el());
            block = block.chain_on_layout_tx(move |_: &mut State, rect, tx: &mut Tx| {
                geometry.prepare_revision(revision);
                geometry.block_y.borrow_mut().insert(id, rect[1]);
                tx.live_only();
            });
            *el = block;
        } else {
            stack.extend(el.children.iter_mut());
        }
    }
}

pub(super) fn observe_content(el: El, d: &Document) -> El {
    let geometry = d.scroll_sync.preview.clone();
    let revision = d.preview_revision;
    el.on_layout_tx(move |_: &mut State, rect, tx: &mut Tx| {
        geometry.prepare_revision(revision);
        geometry.content_y.set(Some(rect[1]));
        tx.live_only();
    })
}

/// Signature of the source layout: laid-out text width and content height.
fn editor_layout_sig(d: &Document) -> Option<(u32, u32)> {
    let rect = d.scroll_sync.source.text_rect()?;
    Some((rect[2].to_bits(), rect[3].to_bits()))
}

fn editor_layout_changed_since_restore(d: &Document) -> bool {
    let Some(watch) = d.view_anchor.editor_watch.as_ref() else {
        return false;
    };
    if !d.scroll_sync.source.is_wrap_settled() {
        return false;
    }
    match (watch.layout_sig, editor_layout_sig(d)) {
        (Some(before), Some(now)) => before != now,
        _ => false,
    }
}

/// After a mode-switch restore finished, the source pane can still be re-wrapped
/// (Editor -> Split narrows it, Split -> Editor widens it). Re-place the anchor
/// once the new layout is published, unless the user scrolled meanwhile.
pub(crate) fn reconcile_editor_anchor_after_layout(d: &mut Document, tx: &mut Tx) {
    if !d.mode.editor() || d.mode == Mode::Live {
        return;
    }
    if d.view_anchor
        .pending
        .as_ref()
        .is_some_and(|p| p.need_editor)
    {
        return;
    }
    if !editor_layout_changed_since_restore(d) {
        return;
    }
    let Some(watch) = d.view_anchor.editor_watch else {
        return;
    };
    let Some(layout) = d.scroll_sync.source.snapshot() else {
        return;
    };
    let anchor = watch.anchor;
    let target_y = if anchor.source_byte == 0 && anchor.local_offset <= 0.5 && !anchor.at_bottom {
        0.
    } else {
        let byte = anchor.source_byte.min(d.editor().text.len());
        (layout.y_for_byte(byte) + layout.pad_y() + anchor.local_offset).max(0.)
    };
    let sig = editor_layout_sig(d);
    if let Some(w) = d.view_anchor.editor_watch.as_mut() {
        w.layout_sig = sig;
    }
    tx.scroll_to_instant(format!("editor-scroll-{}", d.id), 0., target_y);
}

/// Restore the Source/Editor viewport to the shared mode-switch anchor (#95).
pub(crate) fn try_apply_editor_restore(
    d: &mut Document,
    position: Option<ScrollPos>,
    tx: &mut Tx,
) -> bool {
    use crate::workspace::view_anchor::{self, RestoreOutcome};
    if !d.mode.editor() || d.mode == Mode::Live {
        return false;
    }
    let Some(pending) = d.view_anchor.pending.as_mut().filter(|p| p.need_editor) else {
        return false;
    };
    let id = d.id;
    let from = pending.from_mode;
    let to = pending.to_mode;
    let anchor = pending.anchor;
    let relayout = editor_layout_changed_since_restore(d);
    let Some(pending) = d.view_anchor.pending.as_mut().filter(|p| p.need_editor) else {
        return false;
    };
    if let Some(target_y) = pending.editor_applied_y {
        if relayout {
            // The source layout was re-wrapped (Editor <-> Split changes the pane
            // width) after this target was computed from the previous width.
            d.view_anchor.pending.as_mut().unwrap().editor_applied_y = None;
            return try_apply_editor_restore(d, position, tx);
        }
        if let Some(pos) = position {
            let clamped = target_y.min(pos.max[1].max(0.));
            if (pos.offset[1] - clamped).abs() <= 2.5 || pos.max[1] <= 0.5 {
                pending.need_editor = false;
                view_anchor::log_restore(id, from, to, "editor", &anchor, pos.offset[1], RestoreOutcome::Restored);
                if pending.is_done() {
                    d.view_anchor.pending = None;
                }
                return false;
            }
            pending.attempts = pending.attempts.saturating_add(1);
            if pending.attempts >= 12 {
                pending.need_editor = false;
                view_anchor::log_restore(id, from, to, "editor", &anchor, pos.offset[1], RestoreOutcome::NotObserved);
                if pending.is_done() {
                    d.view_anchor.pending = None;
                }
                return false;
            }
            // The viewport has not reached the anchor yet (for example it was
            // remounted at the top after the command was issued); apply again.
            tx.scroll_to_instant(format!("editor-scroll-{id}"), 0., clamped);
            return true;
        }
        return true;
    }
    if anchor.source_byte == 0 && anchor.local_offset <= 0.5 && !anchor.at_bottom {
        if position.is_some_and(|p| p.offset[1] > 0.5) {
            pending.editor_applied_y = Some(0.);
            tx.scroll_to_instant(format!("editor-scroll-{id}"), 0., 0.);
            return true;
        }
        pending.need_editor = false;
        view_anchor::log_restore(id, from, to, "editor", &anchor, 0., RestoreOutcome::Restored);
        if pending.is_done() {
            d.view_anchor.pending = None;
        }
        return false;
    }
    if let Some(layout) = d.scroll_sync.source.snapshot().filter(|_| d.scroll_sync.source.is_wrap_settled()) {
        let byte = anchor.source_byte.min(d.editor().text.len());
        let raw_y = (layout.y_for_byte(byte) + layout.pad_y()).max(0.);
        // Only a live scroll callback reports where the editor viewport really is.
        // `positions[0]` can still describe the previous Split pane after the
        // Source viewport was remounted at the top (Split -> Source, #95), so it
        // may clamp the target but must never confirm that the restore landed.
        let cached = (d.scroll_sync.positions[0].max[1] > 0.5).then_some(d.scroll_sync.positions[0]);
        let target_y = position
            .or(cached)
            .filter(|p| p.max[1] > 0.5)
            .map_or(raw_y, |p| raw_y.min(p.max[1]));
        let sig = editor_layout_sig(d);
        if let Some(w) = d.view_anchor.editor_watch.as_mut() {
            w.layout_sig = sig;
            }
        let pending = d.view_anchor.pending.as_mut().unwrap();
        pending.editor_applied_y = Some(target_y);
        if position.is_some_and(|p| (p.offset[1] - target_y).abs() <= 1.0) {
            pending.need_editor = false;
            view_anchor::log_restore(id, from, to, "editor", &anchor, target_y, RestoreOutcome::Restored);
            if pending.is_done() {
                d.view_anchor.pending = None;
            }
            return false;
        }
        tx.scroll_to_instant(format!("editor-scroll-{id}"), 0., target_y);
        return true;
    }
    if d.mode == Mode::Editor && d.editor().text.len() > 256 * 1024 {
        if let Some(pos) = position.filter(|p| p.max[1] > 0.5) {
            let target_y = (anchor.fraction * pos.max[1]).clamp(0., pos.max[1]);
            let pending = d.view_anchor.pending.as_mut().unwrap();
            pending.editor_applied_y = Some(target_y);
            tx.scroll_to_instant(format!("editor-scroll-{id}"), 0., target_y);
            return true;
        }
    }
    tx.wake_after(std::time::Duration::from_millis(25));
    false
}

/// Retry pending view-anchor restores from the periodic app tick while layouts settle.
pub(crate) fn poll_view_anchor_restores(s: &mut State, tx: &mut Tx) {
    if let Some(d) = s.active_doc_mut() {
        if d.view_anchor.pending.as_ref().is_some_and(|p| p.need_editor)
            && d.mode.editor()
            && d.mode != Mode::Live
        {
            try_apply_editor_restore(d, None, tx);
        }
        reconcile_editor_anchor_after_layout(d, tx);
        if d.view_anchor.pending.as_ref().is_some_and(|p| p.need_preview && p.preview_applied_y.is_none())
            && d.mode.preview()
        {
            crate::ui::reading_position::poll_preview_view_anchor_restore(d, tx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::interpolate;

    #[test]
    fn same_block_both_ways_and_ends_even_when_layouts_differ() {
        let anchors = [[0., 0.], [100., 300.], [900., 600.], [1000., 1000.]];
        assert_eq!(interpolate(&anchors, 0, 100.), 300.);
        assert_eq!(interpolate(&anchors, 1, 450.), 500.);
        assert_eq!(interpolate(&anchors, 1, -20.), 0.);
        assert_eq!(interpolate(&anchors, 0, 1050.), 1000.);
        assert_eq!(interpolate(&[[0., 0.], [40., 0.]], 0, 20.), 0.);
    }
}
