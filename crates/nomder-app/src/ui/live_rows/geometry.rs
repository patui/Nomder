//! Read and validate measured row boxes from the committed native text layout.
use super::*;
pub(super) fn on_layout(s: &mut State, target: InputTarget, rect: [f32; 4], tx: &mut Tx) {
    let scale = tx.scale();
    let Some(r) = active_rows_mut(s, target) else {
        tx.live_only();
        return;
    };
    // Scroll translation is shared by field + pinned children. Only shape
    // inputs affect content-relative anchor validity here.
    if r.width.to_bits() != rect[2].to_bits() || r.scale.to_bits() != scale.to_bits() {
        r.width = rect[2];
        r.scale = scale;
        r.invalidate();
        // A new keyed sentinel in the next committed view requests geometry.
    } else {
        tx.live_only();
    }
}

pub(super) fn near(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter()
        .zip(b)
        .all(|(x, y)| x.is_finite() && y.is_finite() && (*x - y).abs() <= EPS)
}

fn certify(
    ticket: &Ticket,
    lines: &[StructuralLine],
    batch: &HighlightLayoutBatch,
) -> Option<Vec<Placed>> {
    let vp = batch.viewport_rect?;
    if (vp[2] - f32::from_bits(ticket.width)).abs() > EPS || batch.highlights.len() != lines.len() {
        return None;
    }
    let mut out = Vec::<Placed>::with_capacity(lines.len());
    let size = f32::from_bits(ticket.size);
    let width = f32::from_bits(ticket.width);
    for (line, result) in lines.iter().zip(&batch.highlights) {
        let h = result.as_ref()?;
        if h.range != (line.body_start..line.body_start) || h.lines.len() != 1 {
            return None;
        }
        let a = batch.content_rect(h);
        if !a.iter().all(|v| v.is_finite()) || a[2] <= 0. || a[3] <= 0. || a[0] < 0. || a[0] > width
        {
            return None;
        }
        if let Some(prev) = out.last() {
            if prev.owner != h.node || a[1] <= prev.anchor[1] {
                return None;
            }
        }
        let slot = slot_width(line, size);
        if slot > 0. && a[0] < slot + GAP {
            return None;
        }
        out.push(Placed {
            owner: h.node,
            anchor: a,
        });
    }
    Some(out)
}

pub(super) fn queue_read(
    s: &mut State,
    target: InputTarget,
    size: f32,
    ticket: Ticket,
    tx: &mut Tx,
) {
    if Ticket::read(s, target, size).as_ref() != Some(&ticket) {
        return;
    }
    let Some(d) = active(s, target) else { return };
    let Some(l) = d.live.as_ref() else { return };
    let Some(indents) = structural_indents(&l.view, size) else {
        return;
    };
    if !eligible(&l.view.lines, &l.view.visible, size, l.rows.width, &indents) {
        return;
    }
    let n = l.view.lines.len();
    if n == 0 {
        return;
    }
    let Some(r) = active_rows_mut(s, target) else {
        return;
    };
    r.serial = r.serial.wrapping_add(1);
    let serial = r.serial;
    let keys = (0..n).map(|i| ticket.key(i)).collect::<Vec<_>>();
    tx.read_highlights_after_layout(
        viewport_key(ticket.doc, ticket.field_model),
        keys,
        move |s: &mut State, batch, _| {
            if Ticket::read(s, target, size).as_ref() != Some(&ticket) {
                return;
            }
            let result = active(s, target)
                .and_then(|d| d.live.as_ref())
                .and_then(|l| certify(&ticket, &l.view.lines, &batch));
            let Some(r) = active_rows_mut(s, target) else {
                return;
            };
            if r.serial != serial {
                return;
            }
            match result {
                Some(rows) => {
                    r.ready = Some(Ready {
                        target,
                        ticket,
                        rows,
                    });
                    r.failed = None;
                }
                None => {
                    r.ready = None;
                    r.failed = Some(ticket);
                    s.fallback_live_rows(target);
                }
            }
        },
    );
}

pub(super) fn on_live_scroll(s: &mut State, target: InputTarget, pos: rune::ScrollPos, tx: &mut Tx) {
    use crate::workspace::{Mode, view_anchor::{self, RestoreOutcome}};
    tx.live_only();
    let Some(d) = s.active_doc_mut().filter(|d| target.matches(d)) else {
        return;
    };
    let id = d.id;
    d.view_anchor.live_pos = pos;
    if matches!(pos.source, rune::ScrollSource::Direct | rune::ScrollSource::Momentum) {
        view_anchor::cancel_pending_by_user_scroll(d, "live", pos.offset[1]);
        d.view_anchor.live_jump = None;
        d.view_anchor.current = Some(view_anchor::capture_from_live(d, pos));
        crate::ui::outline::observe_live_position(s, id, pos, tx);
        return;
    }
    let mut completed_jump = None;
    if let Some(jump) = d.view_anchor.live_jump.as_ref()
        && let Some(target_y) = jump.applied_y
    {
        let clamped = target_y.min(pos.max[1].max(0.));
        if (pos.offset[1] - clamped).abs() <= 3.0 || pos.max[1] <= 0.5 {
            completed_jump = d.view_anchor.live_jump.take();
        }
    }
    if let Some(jump) = completed_jump {
        crate::ui::outline::log_navigate_in_mode(
            id,
            jump.revision,
            Mode::Live,
            jump.input,
            jump.filtered,
            Some(jump.index),
            "jumped",
        );
    }
    let mut restored_live = false;
    if let Some(pending) = d.view_anchor.pending.as_mut().filter(|p| p.need_live)
        && let Some(target_y) = pending.live_applied_y
    {
        let clamped = target_y.min(pos.max[1].max(0.));
        if (pos.offset[1] - clamped).abs() <= 3.0 || pos.max[1] <= 0.5 {
            let from = pending.from_mode;
            let to = pending.to_mode;
            let anchor = pending.anchor;
            pending.need_live = false;
            view_anchor::log_restore(id, from, to, "live", &anchor, pos.offset[1], RestoreOutcome::Restored);
            if pending.is_done() {
                d.view_anchor.pending = None;
            }
            restored_live = true;
        }
    }
    if restored_live {
        crate::ui::outline::observe_live_position(s, id, pos, tx);
    }
}

pub(super) fn queue_landmark_read(
    s: &mut State,
    target: InputTarget,
    layout_key: u64,
    landmarks: Vec<(usize, String)>,
    tx: &mut Tx,
) {
    let Some(d) = s.active_doc_mut().filter(|d| target.matches(d)) else {
        return;
    };
    let Some(l) = d.live.as_ref() else { return };
    if landmarks.is_empty() || d.view_anchor.live_landmarks.key == layout_key {
        return;
    }
    let vp = viewport_key(d.id, l.field.model_id());
    let serial = d.view_anchor.live_landmarks.serial.wrapping_add(1);
    d.view_anchor.live_landmarks.serial = serial;
    let bytes: Vec<usize> = landmarks.iter().map(|(b, _)| *b).collect();
    let keys: Vec<String> = landmarks.into_iter().map(|(_, k)| k).collect();
    tx.read_highlights_after_layout(vp, keys, move |s: &mut State, batch, tx| {
        let Some(d) = s.active_doc_mut().filter(|d| target.matches(d)) else {
            return;
        };
        if d.view_anchor.live_landmarks.serial != serial {
            return;
        }
        let mut points = Vec::with_capacity(bytes.len());
        for (byte, result) in bytes.into_iter().zip(&batch.highlights) {
            if let Some(h) = result.as_ref() {
                let y = (batch.content_rect(h)[1] - 12.).max(0.);
                if y.is_finite() {
                    points.push((byte, y));
                }
            }
        }
        points.sort_unstable_by_key(|&(b, _)| b);
        points.dedup_by_key(|(b, _)| *b);
        d.view_anchor.live_landmarks.key = layout_key;
        d.view_anchor.live_landmarks.points = points;
        let id = d.id;
        let pos = d.view_anchor.live_pos;
        crate::ui::outline::observe_live_position(s, id, pos, tx);
    });
}

pub(super) fn queue_target_scroll_read(
    s: &mut State,
    target: InputTarget,
    is_jump: bool,
    serial: u64,
    local_offset: f32,
    highlight_key: String,
    tx: &mut Tx,
) {
    use crate::workspace::{Mode, view_anchor::{self, RestoreOutcome}};
    let Some(d) = s.active_doc().filter(|d| target.matches(d)) else {
        return;
    };
    let Some(l) = d.live.as_ref() else { return };
    let vp = viewport_key(d.id, l.field.model_id());
    let vp_for_scroll = vp.clone();
    tx.read_highlights_after_layout(vp, vec![highlight_key], move |s: &mut State, batch, tx| {
        let Some(d) = s.active_doc_mut().filter(|d| target.matches(d)) else {
            return;
        };
        let id = d.id;
        let pos = d.view_anchor.live_pos;
        let Some(h) = batch.highlights.first().and_then(|o| o.as_ref()) else {
            // Fallback to fraction if highlight could not be resolved.
            if !is_jump
                && let Some(p) = d.view_anchor.pending.as_mut().filter(|p| p.need_live && p.live_serial == serial)
            {
                let target_y = if pos.max[1] > 0.5 {
                    (p.anchor.fraction * pos.max[1]).clamp(0., pos.max[1])
                } else {
                    0.
                };
                p.live_applied_y = Some(target_y);
                tx.scroll_to_instant(vp_for_scroll, 0., target_y);
            }
            return;
        };
        let raw_y = (batch.content_rect(h)[1] - 12. + local_offset).max(0.);
        let target_y = if pos.max[1] > 0.5 {
            raw_y.min(pos.max[1])
        } else {
            raw_y
        };
        if is_jump {
            let Some(jump) = d.view_anchor.live_jump.as_mut().filter(|j| j.serial == serial) else {
                return;
            };
            jump.applied_y = Some(target_y);
            tx.scroll_to_instant(vp_for_scroll, 0., target_y);
            if pos.viewport[1] > 0.5 && (pos.offset[1] - target_y).abs() <= 2.0 {
                let jump = d.view_anchor.live_jump.take().unwrap();
                crate::ui::outline::log_navigate_in_mode(
                    id,
                    jump.revision,
                    Mode::Live,
                    jump.input,
                    jump.filtered,
                    Some(jump.index),
                    "jumped",
                );
            }
        } else {
            let Some(p) = d.view_anchor.pending.as_mut().filter(|p| p.need_live && p.live_serial == serial) else {
                return;
            };
            let from = p.from_mode;
            let to = p.to_mode;
            let anchor = p.anchor;
            p.live_applied_y = Some(target_y);
            tx.scroll_to_instant(vp_for_scroll, 0., target_y);
            if pos.viewport[1] > 0.5 && (pos.offset[1] - target_y).abs() <= 2.0 {
                p.need_live = false;
                view_anchor::log_restore(id, from, to, "live", &anchor, pos.offset[1], RestoreOutcome::Restored);
                if p.is_done() {
                    d.view_anchor.pending = None;
                }
            }
        }
    });
}
