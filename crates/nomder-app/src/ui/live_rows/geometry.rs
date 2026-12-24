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
