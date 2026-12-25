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
