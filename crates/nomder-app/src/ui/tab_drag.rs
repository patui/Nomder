//! Horizontal document-tab gestures. Keep the document order untouched until drop; a drag
//! only moves pixels. Stable tab IDs preserve the editor buffer and focus across the commit.
use crate::workspace::State;
use rune::{Drag, El, Phase, ScrollPos, Tx};
use std::collections::HashMap;

const SLOP: f32 = 5.;
const EDGE: f32 = 28.;
const ACROSS: f32 = 16.;
pub(super) const SCROLL_KEY: &str = "tabs-scroll";

pub(crate) const MOTION: rune::Spring = rune::Spring::new(0.17, 0.0);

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
    held: bool,
}

#[derive(Default)]
pub(crate) struct TabDrag {
    widths: HashMap<u64, f32>,
    viewport: [f32; 4],
    scroll: ScrollPos,
    lift: Option<Lift>,
}

impl TabDrag {
    pub(super) fn lifted(&self, id: u64) -> bool {
        self.lift.as_ref().is_some_and(|l| l.held && l.id == id)
    }

    pub(super) fn offset(&self, index: usize) -> f32 {
        let Some(l) = self.lift.as_ref().filter(|l| l.held) else {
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
    }

    fn update(&mut self) {
        if let Some(l) = self.lift.as_mut().filter(|l| l.held) {
            l.shifted = l.dx + self.scroll.offset[0] - l.start_scroll;
            l.to = destination(&l.widths, l.from, l.shifted).clamp(l.min, l.max);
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

pub(super) fn viewport(el: El) -> El {
    el.on_layout_tx(|s: &mut State, rect, tx| {
        s.tab_drag.viewport = rect;
        tx.live_only();
    })
    .on_scroll_offset_state(|s: &mut State, pos, tx| {
        let dx = s.tab_drag.scroll.offset[0] - pos.offset[0];
        s.tab_drag.scroll = pos;
        if dx.abs() > 0.1 && s.tab_drag.lift.as_ref().is_some_and(|l| l.held) {
            s.tab_drag.update();
            tx.animated();
        } else {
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

pub(super) fn gesture(s: &mut State, id: u64, d: &Drag, tx: &mut Tx) {
    match d.phase {
        Phase::Down => {
            if s.docs.len() < 2 {
                tx.live_only();
                return;
            }
            let ids: Vec<_> = s.docs.iter().map(|doc| doc.id).collect();
            let from = ids.iter().position(|&key| key == id);
            let widths: Option<Vec<_>> = ids
                .iter()
                .map(|id| s.tab_drag.widths.get(id).copied())
                .collect();
            s.tab_drag.lift = from.zip(widths).map(|(from, widths)| Lift {
                id,
                widths,
                from,
                to: from,
                min: if s.docs[from].pinned {
                    0
                } else {
                    s.docs.partition_point(|doc| doc.pinned)
                },
                max: if s.docs[from].pinned {
                    s.docs.partition_point(|doc| doc.pinned) - 1
                } else {
                    ids.len() - 1
                },
                start_scroll: s.tab_drag.scroll.offset[0],
                dx: 0.,
                shifted: 0.,
                held: false,
                ids,
            });
            tx.live_only();
        }
        Phase::Move => {
            let Some(l) = s.tab_drag.lift.as_mut().filter(|l| l.id == id) else {
                tx.live_only();
                return;
            };
            if !d.dx.is_finite() || (!l.held && (d.dx.abs() < SLOP || d.dx.abs() < d.dy.abs())) {
                tx.live_only();
                return;
            }
            l.held = true;
            l.dx = d.dx;
            s.tab_drag.scroll_step(d.window_point(), tx);
            s.tab_drag.update();
            s.hovered_tab = None;
            tx.animated();
        }
        Phase::Up => {
            if !s.tab_drag.lift.as_ref().is_some_and(|l| l.id == id) {
                tx.live_only();
                return;
            }
            let Some(l) = s.tab_drag.lift.take().filter(|l| l.held) else {
                tx.live_only();
                return;
            };
            if !d.cancelled()
                && s.tab_drag.inside(d.window_point()[1])
                && s.docs.iter().map(|x| x.id).eq(l.ids.iter().copied())
            {
                let to = if d.dx.is_finite() {
                    destination(
                        &l.widths,
                        l.from,
                        d.dx + s.tab_drag.scroll.offset[0] - l.start_scroll,
                    )
                } else {
                    l.to
                };
                if s.move_tab(id, to.clamp(l.min, l.max)) {
                    s.persist_session();
                }
            }
            tx.animated();
        }
    }
}

/// The centre of the held tab must pass the centre of each neighbour it replaces.
fn destination(widths: &[f32], from: usize, dx: f32) -> usize {
    let center = widths[..from].iter().sum::<f32>() + widths[from] * 0.5 + dx;
    let mut start = 0.;
    let mut target = 0;
    for (index, &width) in widths.iter().enumerate() {
        if index != from && center > start + width * 0.5 {
            target += 1;
        }
        start += width;
    }
    target
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unequal_widths_use_visual_midpoints_and_clamp_at_both_ends() {
        let widths = [70., 180., 100., 110.];
        assert_eq!(destination(&widths, 1, 0.), 1);
        assert_eq!(destination(&widths, 1, 139.), 1);
        assert_eq!(destination(&widths, 1, 141.), 2);
        assert_eq!(destination(&widths, 1, 500.), 3);
        assert_eq!(destination(&widths, 1, -126.), 0);
        assert_eq!(destination(&widths, 3, -1000.), 0);
    }
}
