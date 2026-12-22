//! Bounded horizontal tab layout for expanded workspaces. The pinned Rune
//! version supports virtual rows vertically; this strip keeps an explicit
//! logical X extent and mounts only neighboring fixed-width cells.
use std::ops::Range;

pub(super) const WIDTH: f32 = 224.;
const NORMAL_LIMIT: usize = 96;
const OVERSCAN: usize = 3;
const ASSUMED_VIEWPORT: f32 = 1024.;

pub(super) fn enabled(count: usize) -> bool {
    count >= NORMAL_LIMIT
}

pub(super) fn viewport_extent(extent: f32) -> f32 {
    if extent.is_finite() && extent > 0. {
        extent
    } else {
        ASSUMED_VIEWPORT
    }
}

fn safe_offset(offset: f32) -> f32 {
    if offset.is_finite() {
        offset.max(0.)
    } else {
        0.
    }
}

pub(super) fn visible(count: usize, offset: f32, extent: f32) -> Range<usize> {
    if !enabled(count) {
        return 0..count;
    }
    let visible = viewport_extent(extent);
    let offset = safe_offset(offset).min((count as f32 * WIDTH - visible).max(0.));
    let first = (offset / WIDTH).floor() as usize;
    let after = ((offset + visible) / WIDTH).ceil() as usize;
    first.saturating_sub(OVERSCAN)..after.saturating_add(OVERSCAN).min(count)
}

pub(super) fn mount(
    count: usize,
    offset: f32,
    extent: f32,
    keep: [Option<usize>; 2],
) -> Vec<usize> {
    let mut indices: Vec<_> = visible(count, offset, extent).collect();
    for i in keep.into_iter().flatten().filter(|&i| i < count) {
        if let Err(slot) = indices.binary_search(&i) {
            // Retain foreground identity and pointer capture between viewport
            // windows, but never retain the intervening offscreen nodes.
            indices.insert(slot, i);
        }
    }
    indices
}

pub(super) fn reveal_offset(index: usize, offset: f32, extent: f32) -> Option<f32> {
    let offset = safe_offset(offset);
    let extent = viewport_extent(extent);
    let left = index as f32 * WIDTH;
    let right = left + WIDTH;
    if left <= offset || extent < WIDTH {
        ((left - offset).abs() > 0.5).then_some(left)
    } else if right > offset + extent {
        Some(right - extent)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_thousand_tabs_mount_only_viewport_neighbors_and_captured_ids() {
        let count = 1000;
        let mounted = mount(count, 500. * WIDTH + 18., 850., [Some(4), Some(998)]);
        assert_eq!(mounted.first().copied(), Some(4));
        assert_eq!(mounted.last().copied(), Some(998));
        assert!(mounted.contains(&500) && mounted.contains(&503));
        assert!(mounted.len() < 16);
        assert!(mounted.windows(2).all(|run| run[0] < run[1]));
        assert!(!mounted.contains(&200));
        assert_eq!(visible(count, 99_000_000., 850.).end, count);
        assert_eq!(visible(count, f32::NAN, 0.).start, 0);
        assert_eq!(visible(6, 75., 30.), 0..6);
    }

    #[test]
    fn keyboard_reveal_targets_the_logical_not_only_mounted_tab() {
        assert_eq!(reveal_offset(2, 0., 850.), None);
        let to = reveal_offset(999, 0., 850.).unwrap();
        assert!(visible(1000, to, 850.).contains(&999));
        assert_eq!(reveal_offset(999, to, 850.), None);
        assert_eq!(reveal_offset(0, to, 850.), Some(0.));
    }
}
