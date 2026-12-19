//! Map the two split viewports through corresponding Markdown blocks, not raw pixels.
//! Only user scroll gestures drive the other pane; mirrored jumps cannot echo back.
use crate::workspace::{BlockId, Document, Mode, State};
use rune::{El, ScrollPos, ScrollSource, Tx};
pub(super) fn viewport(el: El, id: u64, side: usize) -> El {
    el.on_scroll_offset_state(move |s: &mut State, pos, tx| {
        tx.live_only();
        let d = &mut s.docs[s.active];
        if d.id != id || d.mode != Mode::Split {
            return;
        }
        let before = d.scroll_sync.positions[side];
        d.scroll_sync.positions[side] = pos;
        if !matches!(pos.source, ScrollSource::Direct | ScrollSource::Momentum)
            || (before.offset[1] - pos.offset[1]).abs() < 0.01
        {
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
    })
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
            let mut block = std::mem::replace(el, rune::el());
            block = block.chain_on_layout_tx(move |_: &mut State, rect, tx: &mut Tx| {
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
    el.on_layout_tx(move |_: &mut State, rect, tx: &mut Tx| {
        geometry.content_y.set(Some(rect[1]));
        tx.live_only();
    })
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
