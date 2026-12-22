//! Horizontal document-tab gestures. Keep the document order untouched until drop; a drag
//! only moves pixels. Stable tab IDs preserve the editor buffer and focus across the commit.
use super::tab_window;
use crate::workspace::State;
use rune::{Drag, El, Phase, ScrollPos, Tx};
use std::collections::HashMap;

const SLOP: f32 = 5.;
const EDGE: f32 = 28.;
const RELEASE_SLOP: f32 = 5.;
const ACROSS: f32 = 16.;
const PIN_FIRST: &str = "Can't move into pinned tabs. Pin this tab first.";
const UNPIN_FIRST: &str = "Can't move out of pinned tabs. Unpin this tab first.";
pub(super) const SCROLL_KEY: &str = "tabs-scroll";

pub(crate) const MOTION: rune::Spring = rune::Spring::new(0.17, 0.0);

#[derive(Clone, Copy, Debug)]
enum PinBoundary {
    PinnedOnLeft,
    RegularOnRight,
}

#[derive(Debug)]
struct Lift {
    id: u64,
    ids: Vec<u64>,
    widths: Vec<f32>,
    from: usize,
    to: usize,
    start_scroll: f32,
    min: usize,
    max: usize,
    dx: f32,
    shifted: f32,
    boundary: Option<PinBoundary>,
}

#[derive(Default)]
pub(crate) struct TabDrag {
    widths: HashMap<u64, f32>,
    viewport: [f32; 4],
    scroll: ScrollPos,
    lift: Option<Lift>,
    press: Option<(u64, f32)>,
}

impl TabDrag {
    pub(super) fn clear_boundary_status(s: &mut State) -> bool {
        if matches!(s.status.as_str(), PIN_FIRST | UNPIN_FIRST) {
            s.status.clear();
            true
        } else {
            false
        }
    }

    pub(super) fn boundary_hint(&self) -> Option<&'static str> {
        let lift = self.lift.as_ref()?;
        boundary_hint(lift, self.scroll.offset[0], lift.dx)
    }

    pub(super) fn lifted(&self, id: u64) -> bool {
        self.lift.as_ref().is_some_and(|l| l.id == id)
    }

    pub(super) fn offset(&self, index: usize) -> f32 {
        let Some(l) = self.lift.as_ref() else {
            return 0.;
        };
        if index == l.from {
            l.shifted
        } else if (l.from + 1..=l.to).contains(&index) {
            -l.widths[l.from]
        } else if (l.to..l.from).contains(&index) {
            l.widths[l.from]
        } else {
            0.
        }
    }

    pub(crate) fn forget(&mut self, id: u64) {
        self.widths.remove(&id);
        self.cancel();
    }

    #[cfg(test)]
    pub(crate) fn scroll_x(&self) -> f32 {
        self.scroll.offset[0]
    }

    pub(crate) fn cancel(&mut self) {
        self.lift = None;
        self.press = None;
    }

    fn update(&mut self) {
        if let Some(l) = self.lift.as_mut() {
            l.shifted = shift(l, self.scroll.offset[0], l.dx);
            l.to = stable_destination(l, l.shifted);
        }
    }

    fn inside(&self, y: f32) -> bool {
        let [_, top, _, height] = self.viewport;
        height > 0. && (top - ACROSS..=top + height + ACROSS).contains(&y)
    }

    fn scroll_step(&mut self, point: [f32; 2], tx: &mut Tx) {
        if !self.inside(point[1]) {
            return;
        }
        let [left, _, width, _] = self.viewport;
        let band = EDGE.min(width * 0.20);
        if band <= 0. {
            return;
        }
        let pointer = point[0] - left;
        let direction = if pointer < band {
            -((band - pointer) / band).clamp(0., 1.)
        } else {
            ((pointer - width + band) / band).clamp(0., 1.)
        };
        let before = self.scroll.offset[0];
        let next = (before + 16. * direction).clamp(0., self.scroll.max[0]);
        if (before - next).abs() > 0.1 {
            self.scroll.offset[0] = next;
            tx.scroll_to_instant(SCROLL_KEY, next, 0.);
            tx.drag_repeat_next_frame();
        }
    }
}

pub(crate) fn reveal(s: &State, id: u64, tx: &mut Tx) {
    if !tab_window::enabled(s.docs.len()) {
        tx.scroll_into_view(format!("tab-{id}"));
        return;
    }
    let Some(index) = s.docs.iter().position(|d| d.id == id) else { return };
    if let Some(target) = tab_window::reveal_offset(index, s.tab_drag.scroll.offset[0], s.tab_drag.viewport[2]) {
        tx.scroll_to_instant(SCROLL_KEY, target, 0.);
    }
}

pub(super) fn mounted(s: &State) -> Vec<usize> {
    let captured = s.tab_drag.press.and_then(|(id, _)| s.docs.iter().position(|d| d.id == id));
    tab_window::mount(
        s.docs.len(),
        s.tab_drag.scroll.offset[0],
        s.tab_drag.viewport[2],
        [s.active_index(), captured],
    )
}

pub(super) fn viewport(el: El) -> El {
    el.on_layout_tx(|s: &mut State, rect, tx| {
        let before = s.tab_drag.viewport[2];
        s.tab_drag.viewport = rect;
        if tab_window::enabled(s.docs.len()) && before <= 0. && rect[2] > 0. {
            // The startup selection can be farther than the first mounted
            // window. Its logical offset is known even before rendering it.
            s.reveal_active_tab(tx);
        }
        if tab_window::visible(s.docs.len(), s.tab_drag.scroll.offset[0], before)
            == tab_window::visible(s.docs.len(), s.tab_drag.scroll.offset[0], rect[2])
        {
            tx.live_only();
        }
    })
    .on_scroll_offset_state(|s: &mut State, pos, tx| {
        let before = s.tab_drag.scroll.offset[0];
        let dx = before - pos.offset[0];
        s.tab_drag.scroll = pos;
        if dx.abs() > 0.1 && s.tab_drag.lift.is_some() {
            s.tab_drag.update();
            tx.animated();
        } else if tab_window::visible(s.docs.len(), before, s.tab_drag.viewport[2])
            == tab_window::visible(s.docs.len(), pos.offset[0], s.tab_drag.viewport[2])
        {
            tx.live_only();
        }
    })
}

pub(super) fn measure(el: El, id: u64) -> El {
    el.on_layout_tx(move |s: &mut State, [_, _, width, _], tx| {
        if width.is_finite() && width > 0. {
            s.tab_drag.widths.insert(id, width);
        }
        tx.live_only();
    })
}

fn create_lift(s: &State, id: u64, start_scroll: f32, dx: f32) -> Option<Lift> {
    let from = s.docs.iter().position(|d| d.id == id)?;
    let boundary = s.docs.partition_point(|d| d.pinned);
    let (min, max) = if s.docs[from].pinned {
        (0, boundary - 1)
    } else {
        (boundary, s.docs.len() - 1)
    };
    let widths: Vec<_> = if tab_window::enabled(s.docs.len()) {
        vec![tab_window::WIDTH; s.docs.len()]
    } else {
        s.docs
            .iter()
            .map(|d| s.tab_drag.widths.get(&d.id).copied().unwrap_or(0.))
            .collect()
    };
    // Layout can still be settling after an open/restore. Retry on the first
    // actual move and accept any measured contiguous area of the same lane.
    if widths[from] <= 0. {
        return None;
    }
    let min = (min..from)
        .rev()
        .find(|&i| widths[i] <= 0.)
        .map_or(min, |i| i + 1);
    let max = (from + 1..=max)
        .find(|&i| widths[i] <= 0.)
        .map_or(max, |i| i - 1);
    Some(Lift {
        id,
        widths,
        from,
        to: from,
        start_scroll,
        min,
        max,
        dx,
        shifted: 0.,
        boundary: if s.docs[from].pinned && boundary < s.docs.len() && max + 1 == boundary {
            Some(PinBoundary::RegularOnRight)
        } else if !s.docs[from].pinned && boundary > 0 && min == boundary {
            Some(PinBoundary::PinnedOnLeft)
        } else {
            None
        },
        ids: s.docs.iter().map(|d| d.id).collect(),
    })
}

fn threshold(d: &Drag) -> bool {
    d.dx.is_finite() && d.dx.abs() >= SLOP && d.dx.abs() >= d.dy.abs()
}

pub(super) fn gesture(s: &mut State, id: u64, d: &Drag, tx: &mut Tx) {
    match d.phase {
        Phase::Down => {
            s.tab_drag.cancel();
            if s.docs.len() > 1 {
                s.tab_drag.press = Some((id, s.tab_drag.scroll.offset[0]));
            }
            if !TabDrag::clear_boundary_status(s) {
                tx.live_only();
            }
        }
        Phase::Move => {
            let Some((_, start_scroll)) = s.tab_drag.press.filter(|(key, _)| *key == id) else {
                tx.live_only();
                return;
            };
            if !d.dx.is_finite() {
                tx.live_only();
                return;
            }
            if s.tab_drag.lift.is_none() && threshold(d) {
                s.tab_drag.lift = create_lift(s, id, start_scroll, d.dx);
            }
            let Some(l) = s.tab_drag.lift.as_mut() else {
                tx.live_only();
                return;
            };
            l.dx = d.dx;
            s.tab_drag.scroll_step(d.window_point(), tx);
            s.tab_drag.update();
            s.hovered_tab = None;
            tx.animated();
        }
        Phase::Up => {
            let Some((_, start_scroll)) = s.tab_drag.press.filter(|(key, _)| *key == id) else {
                tx.live_only();
                return;
            };
            s.tab_drag.press = None;
            let lift = s.tab_drag.lift.take();
            let shown = lift.is_some();
            if d.cancelled() || !s.tab_drag.inside(d.window_point()[1]) {
                if shown {
                    tx.animated();
                } else {
                    tx.live_only();
                }
                return;
            }
            // Some native paths coalesce the final motion into pointer-up.
            let lift = lift.or_else(|| {
                threshold(d)
                    .then(|| create_lift(s, id, start_scroll, d.dx))
                    .flatten()
            });
            let Some(l) = lift else {
                tx.live_only();
                return;
            };
            if s.docs.iter().map(|x| x.id).eq(l.ids.iter().copied()) {
                let to = if shown && (!d.dx.is_finite() || (d.dx - l.dx).abs() <= RELEASE_SLOP) {
                    // Commit the insertion slot the user just saw, not a 1-pixel mouse-up wobble.
                    l.to
                } else {
                    stable_destination(&l, shift(&l, s.tab_drag.scroll.offset[0], d.dx))
                };
                if let Some(hint) = boundary_hint(&l, s.tab_drag.scroll.offset[0], d.dx) {
                    s.status = hint.into();
                }
                if s.move_tab(id, to) {
                    s.persist_session();
                }
            }
            tx.animated();
        }
    }
}

fn shift_limits(l: &Lift) -> (f32, f32) {
    (
        -l.widths[l.min..l.from].iter().sum::<f32>(),
        l.widths[l.from + 1..=l.max].iter().sum::<f32>(),
    )
}

fn boundary_hint(l: &Lift, scroll: f32, dx: f32) -> Option<&'static str> {
    let boundary = l.boundary?;
    let (min, max) = shift_limits(l);
    let raw = if dx.is_finite() { dx } else { l.dx } + scroll - l.start_scroll;
    match boundary {
        PinBoundary::PinnedOnLeft if raw < min - SLOP => Some(PIN_FIRST),
        PinBoundary::RegularOnRight if raw > max + SLOP => Some(UNPIN_FIRST),
        _ => None,
    }
}

fn shift(l: &Lift, scroll: f32, pointer_dx: f32) -> f32 {
    let (min, max) = shift_limits(l);
    // Keep the floating tab itself inside its legal group, not just its
    // eventual destination. Otherwise a prohibited cross-group drop looks real.
    (pointer_dx + scroll - l.start_scroll).clamp(min, max)
}

fn stable_destination(l: &Lift, dx: f32) -> usize {
    let next = destination(&l.widths, l.from, dx).clamp(l.min, l.max);
    // Rune may synthesize a Move from the release coordinate before dispatching
    // Up. Keep the neighboring slot until the pointer clearly retreats across
    // its midpoint, rather than basing hysteresis on the size of a Move event.
    if l.to > l.from && next < l.to && next >= l.from && dx > 0. {
        destination(&l.widths, l.from, dx + RELEASE_SLOP).clamp(next, l.to)
    } else if l.to < l.from && next > l.to && next <= l.from && dx < 0. {
        destination(&l.widths, l.from, dx - RELEASE_SLOP).clamp(l.to, next)
    } else {
        next
    }
}

/// Cross a neighboring tab's midpoint with the leading edge of the carried
/// tab. This lets a wide tab trade places with a narrow one before overshoot.
fn destination(widths: &[f32], from: usize, dx: f32) -> usize {
    let mut to = from;
    let mut distance = 0.;
    if dx > 0. {
        for (i, &width) in widths.iter().enumerate().skip(from + 1) {
            if dx < distance + width * 0.5 {
                break;
            }
            to = i;
            distance += width;
        }
    } else if dx < 0. {
        for (i, &width) in widths[..from].iter().enumerate().rev() {
            if -dx < distance + width * 0.5 {
                break;
            }
            to = i;
            distance += width;
        }
    }
    to
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unequal_widths_use_the_neighbor_midpoint_without_requiring_overshoot() {
        let widths = [70., 180., 100., 110.];
        assert_eq!(destination(&widths, 1, 0.), 1);
        assert_eq!(destination(&widths, 1, 49.), 1);
        assert_eq!(destination(&widths, 1, 51.), 2);
        assert_eq!(destination(&widths, 1, 500.), 3);
        assert_eq!(destination(&widths, 1, -126.), 0);
        assert_eq!(destination(&widths, 3, -1000.), 0);
    }
}
