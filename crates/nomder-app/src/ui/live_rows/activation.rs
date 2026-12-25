//! A painted checkbox sends an intent, not a write. Revalidate its actual geometry.
use super::geometry::near;
use super::*;
pub(super) fn try_task(
    s: &mut State,
    target: InputTarget,
    size: f32,
    ticket: Ticket,
    index: usize,
    placed: Placed,
    tx: &mut Tx,
) {
    if Ticket::read(s, target, size).as_ref() != Some(&ticket) {
        return;
    }
    let valid = active(s, target).is_some_and(|d| {
        let Some(l) = d.live.as_ref() else {
            return false;
        };
        !d.has_disk_conflict()
            && l.rows.ready.as_ref().is_some_and(|r| {
                r.ticket == ticket
                    && r.target.matches(d)
                    && r.rows
                        .get(index)
                        .and_then(|p| *p)
                        .is_some_and(|p| p.owner == placed.owner && near(p.anchor, placed.anchor))
            })
            && l.view
                .lines
                .get(index)
                .is_some_and(|line| matches!(line.kind, LineKind::Task { .. }))
    });
    if !valid {
        return;
    }
    // The native control preserves editor focus on pointer press; a preceding
    // click in blank space can instead have left nothing focused. On keyboard
    // activation remember the actual checkbox, not just that a task was clicked.
    let row_key = active(s, target)
        .and_then(|d| d.live.as_ref())
        .and_then(|l| l.view.lines.get(index))
        .map(|line| format!("live-task-{}", line.row));
    let keep_keyboard = row_key.as_deref().is_some_and(|k| tx.focused() == Some(k));
    let Some(r) = active_rows_mut(s, target) else {
        return;
    };
    if r.activation.is_some() {
        return;
    }
    r.serial = r.serial.wrapping_add(1);
    let serial = r.serial;
    r.activation = Some(serial);
    // Re-read actual current body-start anchor, after any focus/scroll/layout
    // changes, before dispatching the semantic canonical transaction.
    tx.read_highlights_after_layout(
        viewport_key(ticket.doc, ticket.field_model),
        [ticket.key(index)],
        move |s: &mut State, batch, tx| {
            // Clear the outstanding latch even if its tab has become inactive.
            // This bookkeeping cannot authorize a write: active ticket is checked
            // below. Never leave a reactivated tab permanently disabled.
            let armed = s
                .docs
                .iter_mut()
                .find(|d| target.matches(d))
                .and_then(|d| d.live.as_mut())
                .is_some_and(|l| {
                    if l.rows.activation != Some(serial) {
                        return false;
                    }
                    l.rows.activation = None;
                    true
                });
            if !armed || Ticket::read(s, target, size).as_ref() != Some(&ticket) {
                return;
            }
            let still = active(s, target).is_some_and(|d| {
                let Some(l) = d.live.as_ref() else {
                    return false;
                };
                let Some(line) = l.view.lines.get(index) else {
                    return false;
                };
                if d.has_disk_conflict() || !matches!(line.kind, LineKind::Task { .. }) {
                    return false;
                }
                let Some(Some(h)) = batch.highlights.first() else {
                    return false;
                };
                let Some(vp) = batch.viewport_rect else {
                    return false;
                };
                h.node == placed.owner
                    && h.range == (line.body_start..line.body_start)
                    && h.lines.len() == 1
                    && (vp[2] - f32::from_bits(ticket.width)).abs() <= EPS
                    && near(batch.content_rect(h), placed.anchor)
            });
            if !still {
                return;
            }
            // Geometry slot uses vector index; canonical API is keyed by physical
            // LF-delimited StructuralLine.row (sparse across nonstructural rows).
            let Some(row) = active(s, target)
                .and_then(|d| d.live.as_ref())
                .and_then(|l| l.view.lines.get(index))
                .map(|line| line.row)
            else {
                return;
            };
            let before = ticket.source_rev;
            s.apply_live_task(target, row, tx);
            // toggle_task certified *all* text, runs, anchors and row geometry
            // equal except checked state. Preserve the existing semantic nodes;
            // do not unmount the user's focused checkbox for an identical layout.
            // Newly keyed anchors are still read after this frame and every next
            // activation independently rereads its own current target.
            if let Some(now) = Ticket::read(s, target, size) {
                let mut same_except_revision = ticket.clone();
                same_except_revision.source_rev = now.source_rev;
                if now.source_rev != before && now == same_except_revision {
                    if let Some(ready) = active_rows_mut(s, target).and_then(|r| r.ready.as_mut())
                        && ready.ticket == ticket
                    {
                        ready.ticket = now;
                    }
                    if !keep_keyboard && (tx.focused().is_none() || tx.focused() == Some("input")) {
                        tx.focus("input", false);
                    }
                }
            }
        },
    );
}
