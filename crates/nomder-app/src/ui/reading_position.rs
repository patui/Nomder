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
        let PreviewLayout::Markdown { split, .. } = layout else {
            return tx.live_only();
        };
        let Some(d) = s.active_doc_mut().filter(|d| d.id == id && d.mode.preview()
            && (d.mode == crate::workspace::Mode::Split) == split
            && (d.preview_identity(), d.preview_revision) == generation) else {
            return tx.live_only();
        };
        // Use the pane's actual inner measurement; no OS size guess, DPI or font multiplier.
        // Flooring to whole points avoids fractional layout feedback during animated resizing.
        let inner = (width - 2. * preview::content_padding(split)).floor();
        if !inner.is_finite() || inner < 1. {
            return tx.live_only();
        }
        let slot = &mut d.reading_position.body_widths[usize::from(split)];
        let next = Some(inner as u32);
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
        let selection = s.selection();
        let continuous = s.continuous_preview;
        let Some(d) = s.active_doc_mut().filter(|d| d.id == id) else {
            return;
        };
        if matches!(pos.source, ScrollSource::Direct | ScrollSource::Momentum) {
            d.reading_position.cancel_continuous();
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
                    tx.chain_step(|tx|{
                        if highlight&&byte.is_some_and(|byte|super::outline::mark_byte(d,byte as u64)){tx.local_only()}else{tx.live_only()}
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
