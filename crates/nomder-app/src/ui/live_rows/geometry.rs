//! Read and validate measured row boxes from the committed native text layout.
//! Transient viewport mismatches or geometry deferrals never downgrade the
//! semantic document projection to Markdown source (Issue #6 Framework 2).
use super::*;
use crate::workspace::live_edit::projection_diag;
use std::time::Instant;

pub(super) fn on_layout(s: &mut State, target: InputTarget, rect: [f32; 4], tx: &mut Tx) {
    let scale = tx.scale();
    let changed = active_rows_mut(s, target).is_some_and(|r| {
        if r.width.to_bits() != rect[2].to_bits() || r.scale.to_bits() != scale.to_bits() {
            r.width = rect[2];
            r.scale = scale;
            r.invalidate();
            true
        } else {
            false
        }
    });
    if !changed {
        tx.live_only();
        return;
    }
    if let Some(d) = active(s, target)
        && let Some(l) = d.live.as_ref()
    {
        let size = (15. * f32::from(s.appearance.current().preview_percent) / 100.).max(1.);
        let (clamped, hidden) = structural_indents(&l.view, size)
            .filter(|_| validate_structural_lines(&l.view.lines, &l.view.visible))
            .map(|ideal| {
                let f = fit_indents(&l.view.lines, &ideal, size, l.rows.width);
                (f.clamped_rows, f.hidden_markers)
            })
            .unwrap_or((0, 0));
        projection_diag::resize_reflow(
            rect[2].max(0.).round() as u64,
            (scale.max(0.) * 1000.).round() as u64,
            l.view.lines.len(),
            clamped,
            hidden,
            l.rows.retained.is_some(),
        );
    }
}

pub(super) fn near(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter()
        .zip(b)
        .all(|(x, y)| x.is_finite() && y.is_finite() && (*x - y).abs() <= EPS)
}

enum CertifyOutcome {
    Certified(Vec<Option<Placed>>),
    StaleViewport,
    GeometryMismatch(&'static str),
}

fn certify(
    ticket: &Ticket,
    lines: &[StructuralLine],
    fitted_indices: &[usize],
    batch: &HighlightLayoutBatch,
) -> CertifyOutcome {
    let Some(vp) = batch.viewport_rect else {
        return CertifyOutcome::StaleViewport;
    };
    if (vp[2] - f32::from_bits(ticket.width)).abs() > EPS {
        return CertifyOutcome::StaleViewport;
    }
    if batch.highlights.len() != fitted_indices.len() {
        return CertifyOutcome::GeometryMismatch("highlight_count_mismatch");
    }
    let mut out = vec![None; lines.len()];
    let mut prev: Option<Placed> = None;
    let size = f32::from_bits(ticket.size);
    let width = f32::from_bits(ticket.width);
    for (&line_idx, result) in fitted_indices.iter().zip(&batch.highlights) {
        let Some(line) = lines.get(line_idx) else {
            return CertifyOutcome::GeometryMismatch("line_index_out_of_bounds");
        };
        let Some(h) = result.as_ref() else {
            return CertifyOutcome::GeometryMismatch("missing_highlight");
        };
        if h.range != (line.body_start..line.body_start) || h.lines.len() != 1 {
            return CertifyOutcome::GeometryMismatch("highlight_range_mismatch");
        }
        let a = batch.content_rect(h);
        if !a.iter().all(|v| v.is_finite()) || a[2] <= 0. || a[3] <= 0. || a[0] < 0. || a[0] > width
        {
            return CertifyOutcome::GeometryMismatch("anchor_out_of_bounds");
        }
        if let Some(p) = prev {
            if p.owner != h.node || a[1] <= p.anchor[1] {
                return CertifyOutcome::GeometryMismatch("anchor_order_violation");
            }
        }
        let slot = slot_width(line, size);
        if slot > 0. && a[0] < slot + GAP {
            return CertifyOutcome::GeometryMismatch("marker_slot_clip");
        }
        let placed = Placed {
            owner: h.node,
            anchor: a,
        };
        prev = Some(placed);
        out[line_idx] = Some(placed);
    }
    CertifyOutcome::Certified(out)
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
    if !validate_structural_lines(&l.view.lines, &l.view.visible) {
        return;
    }
    let Some(ideal) = structural_indents(&l.view, size) else {
        return;
    };
    let n = l.view.lines.len();
    if n == 0 {
        return;
    }
    let fitted = fit_indents(&l.view.lines, &ideal, size, l.rows.width);
    let clamped_rows = fitted.clamped_rows;
    let hidden_markers = fitted.hidden_markers;
    let fitted_indices: Vec<usize> = fitted
        .marker_fits
        .iter()
        .enumerate()
        .filter_map(|(i, &ok)| ok.then_some(i))
        .collect();
    let width_px = f32::from_bits(ticket.width).max(0.).round() as u64;
    let started = Instant::now();
    let Some(r) = active_rows_mut(s, target) else {
        return;
    };
    r.serial = r.serial.wrapping_add(1);
    let serial = r.serial;
    if fitted_indices.is_empty() {
        r.ready = Some(Ready {
            target,
            ticket,
            rows: vec![None; n],
        });
        r.failed = None;
        projection_diag::rows_deferred("sliver_width", width_px, n, started);
        return;
    }
    let keys = fitted_indices
        .iter()
        .map(|&i| ticket.key(i))
        .collect::<Vec<_>>();
    tx.read_highlights_after_layout(
        viewport_key(ticket.doc, ticket.field_model),
        keys,
        move |s: &mut State, batch, _| {
            if Ticket::read(s, target, size).as_ref() != Some(&ticket) {
                projection_diag::rows_deferred("stale_ticket", width_px, n, started);
                return;
            }
            let outcome = active(s, target)
                .and_then(|d| d.live.as_ref())
                .map(|l| certify(&ticket, &l.view.lines, &fitted_indices, &batch));
            let Some(outcome) = outcome else {
                return;
            };
            let Some(d) = s.active_doc_mut().filter(|d| target.matches(d)) else {
                return;
            };
            let Some(l) = d.live.as_mut() else {
                return;
            };
            if l.rows.serial != serial {
                return;
            }
            match outcome {
                CertifyOutcome::Certified(rows) => {
                    let placed_count = rows.iter().filter(|p| p.is_some()).count();
                    l.rows.retained = Some(RetainedRows::from_certified(
                        ticket.doc,
                        ticket.field_model,
                        &l.view.lines,
                        &rows,
                    ));
                    l.rows.ready = Some(Ready {
                        target,
                        ticket,
                        rows,
                    });
                    l.rows.failed = None;
                    projection_diag::rows_certified(
                        width_px,
                        l.view.lines.len(),
                        placed_count,
                        clamped_rows,
                        hidden_markers,
                        started,
                    );
                }
                CertifyOutcome::StaleViewport => {
                    // Viewport changed mid-flight during resize; preserve
                    // visual continuity and let the next layout probe certify.
                    projection_diag::rows_deferred(
                        "stale_viewport",
                        width_px,
                        l.view.lines.len(),
                        started,
                    );
                }
                CertifyOutcome::GeometryMismatch(reason) => {
                    // Disable hit-test certification for this ticket without
                    // ever downgrading the semantic document projection.
                    l.rows.ready = None;
                    l.rows.failed = Some(ticket);
                    projection_diag::rows_deferred(reason, width_px, l.view.lines.len(), started);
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
