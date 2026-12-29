//! Keep each mounted document's reading position without retaining its preview tree.
use super::{preview, scroll_sync};
use crate::workspace::{Document, PreviewLayout, ReadingSnapshot, Selection, State};
use rune::{El, ScrollAnchor, ScrollPos, ScrollSource, Tx};

pub(super) fn prepare_reflow(d: &mut Document) {
    d.reading_position.needs_restore = d.reading_position.snapshot.is_some();
}

pub(super) fn viewport(
    view: El,
    id: u64,
    layout: PreviewLayout,
    typography: u64,
    body_width: Option<u32>,
    has_table: bool,
    generation: (u64, u64),
) -> El {
    view.on_layout_tx(move |s: &mut State, [_, _, width, _], tx| {
        let PreviewLayout::Markdown { split, github } = layout else {
            return tx.live_only();
        };
        let font_percent = u64::from(s.appearance.current().preview_percent);
        let Some(d) = s.active_doc_mut().filter(|d| d.id == id && d.mode.preview()
            && (d.mode == crate::workspace::Mode::Split) == split
            && (d.preview_identity(), d.preview_revision) == generation) else {
            return tx.live_only();
        };
        // Use the pane's actual inner measurement; no OS size guess, DPI or font multiplier.
        // Flooring to whole points avoids fractional layout feedback during animated resizing.
        let inner = (width - 2. * preview::content_padding(split)).floor();
        if has_table {
            super::preview_style::preview_table_diag::record(super::preview_style::preview_table_diag::Layout {
                model: id,
                revision: generation.1,
                split,
                github,
                width: (inner.is_finite() && inner >= 1.).then_some(inner as u32),
                font_percent,
            });
        }
        if !inner.is_finite() || inner < 1. {
            return tx.live_only();
        }
        if d.view_anchor.pending.as_ref().is_some_and(|p| p.need_preview && p.preview_applied_y.is_none()) {
            poll_preview_view_anchor_restore(d, tx);
        }
        let next = Some(inner as u32);
        super::panels::reveal_find_match_after_mode_switch(s, id, tx);
        let Some(d) = s.active_doc_mut().filter(|d| d.id == id) else {
            return tx.live_only();
        };
        let slot = &mut d.reading_position.body_widths[usize::from(split)];
        if *slot == next {
            return tx.live_only();
        }
        *slot = next;
        // The live Rune scrollport owns width-only reflow. Reusing the
        // document-block restoration here can override a nested table row
        // anchor with a pixel offset from the start of its whole table.
        if has_table { tx.local_only(); } else { tx.live_only(); }
    }).on_mount(move |s: &mut State, tx| {
        s.note_preview_mount(id, true);
        s.apply_pending_anchor(id, tx);
        s.apply_pending_top(id, tx);
        if s.active_doc().is_some_and(|d| d.id == id && d.reading_position.pending_reload.is_some()) {
            tx.wake_after(std::time::Duration::from_millis(16));
        }
        tx.live_only();
    })
    .on_unmount(move |s: &mut State, tx| {
        s.note_preview_mount(id, false);
        tx.wake_after(std::time::Duration::ZERO);
        tx.live_only();
        // The new tab is already active; look up the departing document by ID.
        if let Some(d) = s.docs.iter_mut().find(|d| d.id == id) {
            d.reading_position.needs_restore = d.reading_position.snapshot.is_some();
        }
    })
    .on_scroll_offset_state(move |s: &mut State, pos, tx| {
        tx.live_only();
        if matches!(pos.source, ScrollSource::Direct | ScrollSource::Momentum) {
            // The user moved the viewport; do not pull the Find match back.
            s.preview_search.reveal_after_mode.set(None);
            s.preview_search.reveal_epoch.set(s.preview_search.reveal_epoch.get().wrapping_add(1));
        }
        let selection = s.selection();
        let continuous = s.continuous_preview;
        let Some(d) = s.active_doc_mut().filter(|d| d.id == id) else {
            return;
        };
        if matches!(pos.source, ScrollSource::Direct | ScrollSource::Momentum) {
            d.reading_position.cancel_continuous();
            crate::workspace::view_anchor::cancel_pending_by_user_scroll(d, "preview", pos.offset[1]);
            d.view_anchor.current = Some(crate::workspace::view_anchor::capture_from_preview(d, pos));
            if d.mode == crate::workspace::Mode::Split {
                d.view_anchor.last_split_side = 1;
            }
            if let Some(pending) = d.reading_position.pending_reload.take() {
                crate::workspace::reload_anchor::log_preview_reload_anchor(
                    pending.captured.kind,
                    pending.method,
                    crate::workspace::reload_anchor::RestoreOutcome::CancelledByUserScroll,
                    crate::workspace::reload_anchor::preview_tier(d),
                    true,
                    pending.captured.old_byte,
                    pending.target_byte,
                    pending.reload_started_at.elapsed().as_millis() as u64,
                );
            }
        }
        if pos.offset[1] > 0.5 && pos.source != ScrollSource::None {
            // Reading or explicitly navigating the provisional page wins over a queued bookmark.
            d.reading_position.session = None;
        }
        if !continuous || !d.reading_position.resume_continuous {
            d.apply_session_reading(pos, Some(layout), tx);
        }
        let link_jump = s.pending_anchor.as_ref().is_some_and(|p| p.doc == id) || s.pending_top == Some(id);
        let Some(d) = s.active_doc_mut().filter(|d| d.id == id) else {
            return;
        };
        // An internal link jump decides the position; a tab's saved position must not override it.
        observe(d, selection, layout, typography, body_width, pos, link_jump, tx);
        scroll_sync::observe_scroll(d, 1, pos, tx);
        super::panels::reveal_find_match_after_mode_switch(s, id, tx);
        tx.chain_step(|tx|super::outline::observe_position(s,id,pos,tx));
    })
}

fn observe(
    d: &mut Document,
    selection: Selection,
    layout: PreviewLayout,
    typography: u64,
    body_width: Option<u32>,
    pos: ScrollPos,
    link_jump: bool,
    tx: &mut Tx,
) {
    let id = d.id;
    let page = d.large.as_ref().map(|reader| reader.current);
    let revision = d.preview_revision;
    let virtualized = preview::windowed(d);
    if link_jump
        && let Some(pending) = d.reading_position.pending_reload.take()
    {
        crate::workspace::reload_anchor::log_preview_reload_anchor(
            pending.captured.kind,
            pending.method,
            crate::workspace::reload_anchor::RestoreOutcome::NotObserved,
            crate::workspace::reload_anchor::preview_tier(d),
            true,
            pending.captured.old_byte,
            pending.target_byte,
            pending.reload_started_at.elapsed().as_millis() as u64,
        );
    }
    if try_apply_reload_restore(d, pos, tx) {
        d.reading_position.needs_restore = false;
        return;
    }
    if try_apply_view_anchor_preview(d, pos, link_jump, tx) {
        d.reading_position.needs_restore = false;
        return;
    }
    let restore = std::mem::take(&mut d.reading_position.needs_restore) && !link_jump;
    let previous = d
        .reading_position
        .snapshot
        .as_ref()
        .filter(|s| s.page == page);
    if restore
        && !matches!(pos.source, ScrollSource::Direct | ScrollSource::Momentum)
        && let Some(previous) = previous
    {
        let old = previous.position;
        let reflow = previous.typography != typography || previous.body_width != body_width;
        if old.offset[1] > 0.5 && (reflow || pos.offset[1] < 0.5) && pos.max[1] > 0.5 {
            if virtualized
                && previous.revision == revision
                && let Some(anchor) = &previous.anchor
            {
                tx.scroll_to_anchor(anchor.clone());
            } else {
                let target = if previous.revision == revision
                    && previous.layout == layout
                    && !reflow
                    && (old.viewport[0] - pos.viewport[0]).abs() < 0.5
                {
                    old.offset[1]
                } else {
                    old.offset[1] / old.max[1].max(1.) * pos.max[1]
                };
                tx.scroll_to_instant(
                    format!("scroll-{id}"),
                    old.offset[0],
                    target.clamp(0., pos.max[1]),
                );
            }
            // Store the next actual offset, after the native scroll request clamps it.
            return;
        }
    }
    let old_anchor = previous
        .filter(|s| s.revision == revision && (s.position.offset[1] - pos.offset[1]).abs() < 0.5)
        .and_then(|s| s.anchor.clone());
    let capture = virtualized && old_anchor.is_none() && pos.offset[1] > 0.5;
    d.reading_position.snapshot = Some(ReadingSnapshot {
        position: pos,
        revision,
        page,
        layout,
        typography,
        body_width,
        anchor: old_anchor,
    });
    if capture {
        tx.read_anchors(
            format!("{}/vblocks", d.key()),
            1,
            move |s: &mut State, anchors, tx| {
                tx.live_only();
                if s.selection() != selection {
                    return;
                }
                let highlight=super::outline::shown(s) && matches!(pos.source,ScrollSource::Direct|ScrollSource::Momentum);
                if let Some(d) = s
                    .active_doc_mut()
                    .filter(|d| d.id == id && d.preview_revision == revision)
                    && let Some(saved) = &mut d.reading_position.snapshot
                    && (saved.position.offset[1] - pos.offset[1]).abs() < 0.5
                {
                    saved.anchor = anchors.into_iter().next();
                    let key=saved.anchor.as_ref().map(|anchor|anchor.key().to_owned());
                    let byte=key.as_deref().and_then(|key|scroll_sync::block_byte(d,key));
                    let marked=highlight&&byte.is_some_and(|byte|super::outline::mark_byte(d,byte as u64));
                    let _=d;
                    if highlight{super::outline::note_reading_scroll(s,id,tx);}
                    tx.chain_step(move |tx|{
                        if marked{tx.local_only()}else{tx.live_only()}
                    });
                }
            },
        );
    }
}

/// Store a source byte, not the transient Rune row key or a tab ID.
pub(crate) fn portable_anchor(d: &Document, anchor: &ScrollAnchor) -> Option<(u32, i32)> {
    let byte = scroll_sync::block_byte(d, anchor.key())?.try_into().ok()?;
    Some((byte, (anchor.local_offset() * 4.).round() as i32))
}

pub(crate) fn restore_anchor(d: &Document, (byte, local_q): (u32, i32)) -> Option<ScrollAnchor> {
    let byte = byte as usize;
    if !preview::windowed(d) || d.blocks.binary_search(&byte).is_err() {
        return None;
    }
    Some(ScrollAnchor::new(
        preview::row_key_at(d, byte)?,
        f64::from(local_q) / 4.,
    ))
}

/// Apply or confirm a pending live-reload reading-position restoration once the
/// reloaded document's layout is observed. Returns `true` while restoration is
/// still in progress so normal snapshot updates do not clobber the pending state.
pub(crate) fn try_apply_reload_restore(d: &mut Document, pos: ScrollPos, tx: &mut Tx) -> bool {
    use crate::workspace::reload_anchor::{self, RestoreOutcome};

    let Some(pending) = d.reading_position.pending_reload.as_ref() else {
        return false;
    };
    if pending.target_page_pending
        || pending.target_revision != d.preview_revision
        || pos.viewport[1] <= 0.
    {
        return false;
    }

    if pending.issued {
        let observed = match pending.expected_scroll_y {
            Some(exp) => (pos.offset[1] - exp).abs() <= 2.5 || pos.max[1] <= 0.5,
            None => matches!(pos.source, ScrollSource::Programmatic | ScrollSource::None)
                || pos.max[1] <= 0.5,
        };
        if observed {
            let pending = d.reading_position.pending_reload.take().unwrap();
            reload_anchor::log_preview_reload_anchor(
                pending.captured.kind,
                pending.method,
                RestoreOutcome::Restored,
                reload_anchor::preview_tier(d),
                pending.active_at_reload,
                pending.captured.old_byte,
                pending.target_byte,
                pending.reload_started_at.elapsed().as_millis() as u64,
            );
            return false;
        }
        if let Some(p) = d.reading_position.pending_reload.as_mut() {
            p.attempts = p.attempts.saturating_add(1);
            if p.attempts >= 12 {
                let p = d.reading_position.pending_reload.take().unwrap();
                reload_anchor::log_preview_reload_anchor(
                    p.captured.kind,
                    p.method,
                    RestoreOutcome::NotObserved,
                    reload_anchor::preview_tier(d),
                    p.active_at_reload,
                    p.captured.old_byte,
                    p.target_byte,
                    p.reload_started_at.elapsed().as_millis() as u64,
                );
                return false;
            }
        }
        return true;
    }

    if pos.max[1] <= 0.5 {
        let pending = d.reading_position.pending_reload.take().unwrap();
        reload_anchor::log_preview_reload_anchor(
            pending.captured.kind,
            pending.method,
            RestoreOutcome::Restored,
            reload_anchor::preview_tier(d),
            pending.active_at_reload,
            pending.captured.old_byte,
            pending.target_byte,
            pending.reload_started_at.elapsed().as_millis() as u64,
        );
        return false;
    }

    let id = d.id;
    let scroll_x = pending.scroll_x.clamp(0., pos.max[0]);
    let target_byte = pending.target_byte;
    let local_offset = pending.local_offset;
    let fallback_y = pending.fallback_scroll_y;

    let local_byte = d.large.as_ref().map_or(target_byte as usize, |r| {
        target_byte.saturating_sub(r.pages[r.current].start) as usize
    });
    let use_page_offset_fallback =
        d.large.is_some() && local_byte == 0 && local_offset <= 0.5 && fallback_y > 0.5;

    if !d.literal_page()
        && !use_page_offset_fallback
        && let Some(row_key) = preview::row_key_at(d, local_byte.min(d.preview_source().len()))
    {
        // Rune's anchored scroll places any keyed block (heading or top-level body,
        // normal or virtualized, onscreen or offscreen) at exact local_offset in one jump.
        tx.scroll_to_anchor(ScrollAnchor::new(row_key, f64::from(local_offset)));
        if let Some(p) = d.reading_position.pending_reload.as_mut() {
            p.issued = true;
            p.expected_scroll_y = None;
        }
        return true;
    }

    let target_y = fallback_y.clamp(0., pos.max[1]);
    if (pos.offset[1] - target_y).abs() <= 1.0 {
        let pending = d.reading_position.pending_reload.take().unwrap();
        reload_anchor::log_preview_reload_anchor(
            pending.captured.kind,
            pending.method,
            RestoreOutcome::Restored,
            reload_anchor::preview_tier(d),
            pending.active_at_reload,
            pending.captured.old_byte,
            pending.target_byte,
            pending.reload_started_at.elapsed().as_millis() as u64,
        );
        return false;
    }

    tx.scroll_to_instant(format!("scroll-{id}"), scroll_x, target_y);
    if let Some(p) = d.reading_position.pending_reload.as_mut() {
        p.issued = true;
        p.expected_scroll_y = Some(target_y);
    }
    true
}

fn try_apply_view_anchor_preview(
    d: &mut Document,
    pos: ScrollPos,
    link_jump: bool,
    tx: &mut Tx,
) -> bool {
    use crate::workspace::view_anchor::{self, RestoreOutcome};
    let Some(pending) = d.view_anchor.pending.as_mut().filter(|p| p.need_preview) else {
        return false;
    };
    let id = d.id;
    let from = pending.from_mode;
    let to = pending.to_mode;
    let anchor = pending.anchor;
    if link_jump {
        pending.need_preview = false;
        view_anchor::log_restore(id, from, to, "preview", &anchor, pos.offset[1], RestoreOutcome::Superseded);
        if pending.is_done() {
            d.view_anchor.pending = None;
        }
        return false;
    }
    if matches!(pos.source, ScrollSource::Direct | ScrollSource::Momentum) {
        view_anchor::cancel_pending_by_user_scroll(d, "preview", pos.offset[1]);
        return false;
    }
    if let Some(target_y) = pending.preview_applied_y {
        let clamped = target_y.min(pos.max[1].max(0.));
        if (pos.offset[1] - clamped).abs() <= 2.5 || pos.max[1] <= 0.5 {
            pending.need_preview = false;
            view_anchor::log_restore(id, from, to, "preview", &anchor, pos.offset[1], RestoreOutcome::Restored);
            if pending.is_done() {
                d.view_anchor.pending = None;
            }
            return false;
        }
        pending.attempts = pending.attempts.saturating_add(1);
        if pending.attempts >= 12 {
            pending.need_preview = false;
            view_anchor::log_restore(id, from, to, "preview", &anchor, pos.offset[1], RestoreOutcome::NotObserved);
            if pending.is_done() {
                d.view_anchor.pending = None;
            }
            return false;
        }
        return true;
    }
    if anchor.source_byte == 0 && anchor.local_offset <= 0.5 && !anchor.at_bottom {
        if pos.offset[1] <= 0.5 {
            pending.need_preview = false;
            view_anchor::log_restore(id, from, to, "preview", &anchor, pos.offset[1], RestoreOutcome::Restored);
            if pending.is_done() {
                d.view_anchor.pending = None;
            }
            return false;
        }
        pending.preview_applied_y = Some(0.);
        tx.scroll_to_instant(format!("scroll-{id}"), 0., 0.);
        return true;
    }
    if pos.max[1] <= 0.5 {
        if d.scroll_sync.preview.content_y.get().is_none() && pending.attempts < 4 {
            pending.attempts = pending.attempts.saturating_add(1);
            tx.wake_after(std::time::Duration::from_millis(16));
            return true;
        }
        pending.need_preview = false;
        view_anchor::log_restore(id, from, to, "preview", &anchor, pos.offset[1], RestoreOutcome::Restored);
        if pending.is_done() {
            d.view_anchor.pending = None;
        }
        return false;
    }
    if preview::windowed(d) {
        let start = d
            .blocks
            .get(d.blocks.partition_point(|&p| p <= anchor.source_byte).saturating_sub(1))
            .copied();
        if let Some(row) = start.and_then(|s| preview::row_key_at(d, s)) {
            let pending = d.view_anchor.pending.as_mut().unwrap();
            pending.need_preview = false;
            if pending.is_done() {
                d.view_anchor.pending = None;
            }
            tx.scroll_to_anchor(ScrollAnchor::new(row, f64::from(anchor.local_offset)));
            view_anchor::log_restore(id, from, to, "preview", &anchor, pos.offset[1], RestoreOutcome::Restored);
            return true;
        }
        let target = (anchor.fraction * pos.max[1]).clamp(0., pos.max[1]);
        d.view_anchor.pending.as_mut().unwrap().preview_applied_y = Some(target);
        tx.scroll_to_instant(format!("scroll-{id}"), 0., target);
        return true;
    }
    let points = view_anchor::preview_landmarks(d);
    if points.is_empty() && !d.blocks.is_empty() && d.view_anchor.pending.as_ref().is_some_and(|p| p.attempts < 6) {
        if let Some(p) = d.view_anchor.pending.as_mut() {
            p.attempts = p.attempts.saturating_add(1);
        }
        tx.wake_after(std::time::Duration::from_millis(16));
        return true;
    }
    let source_len = if d.resident() { d.editor().text.len() } else { 0 };
    let target_y = view_anchor::y_from_landmarks(&points, &anchor, pos.max[1], source_len);
    if let Some(p) = d.view_anchor.pending.as_mut() {
        p.preview_applied_y = Some(target_y);
        if (pos.offset[1] - target_y).abs() <= 1.0 {
            p.need_preview = false;
            view_anchor::log_restore(id, from, to, "preview", &anchor, pos.offset[1], RestoreOutcome::Restored);
            if p.is_done() {
                d.view_anchor.pending = None;
            }
            return false;
        }
    }
    tx.scroll_to_instant(format!("scroll-{id}"), 0., target_y);
    true
}

/// Retry a pending Preview view-anchor restore once Preview block geometry has laid out.
pub(crate) fn poll_preview_view_anchor_restore(d: &mut Document, tx: &mut Tx) {
    use crate::workspace::view_anchor::{self, RestoreOutcome};
    if !d.mode.preview() {
        return;
    }
    let Some(pending) = d.view_anchor.pending.as_ref().filter(|p| p.need_preview && p.preview_applied_y.is_none()) else {
        return;
    };
    let id = d.id;
    let from = pending.from_mode;
    let to = pending.to_mode;
    let anchor = pending.anchor;
    if anchor.source_byte == 0 && anchor.local_offset <= 0.5 && !anchor.at_bottom {
        if let Some(p) = d.view_anchor.pending.as_mut() {
            p.need_preview = false;
            if p.is_done() {
                d.view_anchor.pending = None;
            }
        }
        view_anchor::log_restore(id, from, to, "preview", &anchor, 0., RestoreOutcome::Restored);
        return;
    }
    if preview::windowed(d) {
        let start = d
            .blocks
            .get(d.blocks.partition_point(|&p| p <= anchor.source_byte).saturating_sub(1))
            .copied();
        if let Some(row) = start.and_then(|s| preview::row_key_at(d, s)) {
            if let Some(p) = d.view_anchor.pending.as_mut() {
                p.need_preview = false;
                if p.is_done() {
                    d.view_anchor.pending = None;
                }
            }
            tx.scroll_to_anchor(ScrollAnchor::new(row, f64::from(anchor.local_offset)));
            view_anchor::log_restore(id, from, to, "preview", &anchor, 0., RestoreOutcome::Restored);
        }
        return;
    }
    let points = view_anchor::preview_landmarks(d);
    if points.is_empty() && !d.blocks.is_empty() {
        if let Some(p) = d.view_anchor.pending.as_mut() {
            if p.attempts < 12 {
                p.attempts = p.attempts.saturating_add(1);
                tx.wake_after(std::time::Duration::from_millis(16));
                return;
            }
        }
    }
    let source_len = if d.resident() { d.editor().text.len() } else { 0 };
    let max_y = d.scroll_sync.positions[1]
        .max[1]
        .max(d.reading_position.snapshot.as_ref().map_or(0., |s| s.position.max[1]));
    let eff_max = if max_y > 0.5 { max_y } else { f32::MAX / 2. };
    let target_y = view_anchor::y_from_landmarks(&points, &anchor, eff_max, source_len);
    if let Some(p) = d.view_anchor.pending.as_mut() {
        p.preview_applied_y = Some(target_y);
    }
    tx.scroll_to_instant(format!("scroll-{id}"), 0., target_y);
}
