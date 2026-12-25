//! Unified View State Layer (#6 Framework 4, #95, #108):
//! Shared source-domain document position anchor across all four modes
//! (Preview, Live Edit, Split, Source/Editor) with privacy-safe P0 diagnostics.
use super::{BlockId, Document, Mode};
use crate::app_log::{Level, Value};
use nomder_core::outline::Heading;
use rune::ScrollPos;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AnchorKind {
    SourceByte,
    Heading,
    Fraction,
    Top,
}

impl AnchorKind {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::SourceByte => "source_byte",
            Self::Heading => "heading",
            Self::Fraction => "fraction",
            Self::Top => "top",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RestoreOutcome {
    Restored,
    CancelledByUserScroll,
    Superseded,
    #[allow(dead_code)]
    Fallback,
    NotObserved,
}

impl RestoreOutcome {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::Restored => "restored",
            Self::CancelledByUserScroll => "cancelled_by_user_scroll",
            Self::Superseded => "superseded",
            Self::Fallback => "fallback",
            Self::NotObserved => "not_observed",
        }
    }
}

/// Source-domain document position anchor shared across all four modes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DocumentAnchor {
    pub(crate) source_byte: usize,
    pub(crate) source_line: usize,
    pub(crate) local_offset: f32,
    pub(crate) fraction: f32,
    pub(crate) at_bottom: bool,
    pub(crate) kind: AnchorKind,
    pub(crate) scroll_y: f32,
    pub(crate) captured_from: Mode,
}

impl DocumentAnchor {
    pub(crate) fn top(mode: Mode) -> Self {
        Self {
            source_byte: 0,
            source_line: 1,
            local_offset: 0.,
            fraction: 0.,
            at_bottom: false,
            kind: AnchorKind::Top,
            scroll_y: 0.,
            captured_from: mode,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct PendingViewRestore {
    pub(crate) from_mode: Mode,
    pub(crate) to_mode: Mode,
    pub(crate) anchor: DocumentAnchor,
    pub(crate) need_editor: bool,
    pub(crate) need_preview: bool,
    pub(crate) need_live: bool,
    pub(crate) attempts: u8,
    pub(crate) preview_applied_y: Option<f32>,
    pub(crate) editor_applied_y: Option<f32>,
    pub(crate) live_applied_y: Option<f32>,
    pub(crate) live_serial: u64,
}

impl PendingViewRestore {
    pub(crate) fn is_done(&self) -> bool {
        !self.need_editor && !self.need_preview && !self.need_live
    }
}

/// Pending Outline heading jump while in Live Edit (#108).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PendingLiveJump {
    pub(crate) revision: u64,
    pub(crate) index: usize,
    pub(crate) source_byte: usize,
    pub(crate) input: &'static str,
    pub(crate) filtered: bool,
    pub(crate) applied_y: Option<f32>,
    pub(crate) serial: u64,
}

/// Cached content-Y coordinates of sampled source landmarks in Live Edit.
#[derive(Default, Clone, Debug)]
pub(crate) struct LiveLandmarkCache {
    pub(crate) key: u64,
    pub(crate) serial: u64,
    pub(crate) points: Vec<(usize, f32)>,
}

/// Per-document unified view-state anchor and mode-transition restoration state.
#[derive(Default)]
pub(crate) struct ViewAnchorState {
    pub(crate) current: Option<DocumentAnchor>,
    pub(crate) pending: Option<PendingViewRestore>,
    pub(crate) live_pos: ScrollPos,
    pub(crate) live_landmarks: LiveLandmarkCache,
    pub(crate) live_jump: Option<PendingLiveJump>,
    pub(crate) live_serial: u64,
    /// Last Split pane scrolled directly by the user (0 = Source, 1 = Preview).
    pub(crate) last_split_side: usize,
    /// Source/Split editor anchor restored by the latest mode switch, kept until the
    /// user scrolls the editor so a later wrap-width change (Editor <-> Split changes
    /// the source pane width) can re-place the same source line at the viewport top.
    pub(crate) editor_watch: Option<EditorAnchorWatch>,
    /// The shared anchor (`current`) is canonical: it was established by a mode
    /// switch or an Outline jump, and the user has not scrolled (or edited) since.
    /// While set, the next mode switch reuses it instead of re-deriving a new
    /// anchor from the intermediate mode's layout, whose block/landmark mapping
    /// is only approximate and would otherwise drift a little on every switch (#95).
    pub(crate) canonical: bool,
    /// Editor content revision the canonical anchor was recorded against.
    pub(crate) canonical_revision: u64,
}

/// Editor restore that must follow source layout changes after a mode switch.
#[derive(Clone, Copy, Debug)]
pub(crate) struct EditorAnchorWatch {
    pub(crate) anchor: DocumentAnchor,
    /// `(text width, content height)` bits of the source layout the restore used.
    pub(crate) layout_sig: Option<(u32, u32)>,
}

impl ViewAnchorState {
    pub(crate) fn next_live_serial(&mut self) -> u64 {
        self.live_serial = self.live_serial.wrapping_add(1);
        self.live_serial
    }

    pub(crate) fn reset_for_reload(&mut self) {
        self.canonical = false;
        self.editor_watch = None;
        self.current = None;
        self.pending = None;
        self.live_pos = ScrollPos::default();
        self.live_landmarks = LiveLandmarkCache::default();
        self.live_jump = None;
    }
}

pub(crate) fn clamp_char_boundary(text: &str, byte: usize) -> usize {
    let mut b = byte.min(text.len());
    while b > 0 && !text.is_char_boundary(b) {
        b -= 1;
    }
    b
}

pub(crate) fn line_number_at_byte(text: &str, byte: usize) -> usize {
    let b = clamp_char_boundary(text, byte);
    text[..b].bytes().filter(|&c| c == b'\n').count() + 1
}

pub(crate) fn approx_byte_for_fraction(text: &str, fraction: f32) -> usize {
    if text.is_empty() || fraction <= 0. {
        return 0;
    }
    let f = fraction.clamp(0., 1.);
    let raw = ((text.len() as f32) * f) as usize;
    let b = clamp_char_boundary(text, raw);
    // Snap to start of line for cleaner cross-mode landmarks.
    text[..b].rfind('\n').map_or(0, |i| i + 1)
}

/// Build up to `max_points` sorted, deduplicated source byte landmarks from headings + blocks.
pub(crate) fn sample_live_landmarks(
    outline: &[Heading],
    blocks: &[usize],
    source_len: usize,
    max_points: usize,
) -> Vec<usize> {
    if max_points == 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(max_points.min(outline.len() + blocks.len() + 1));
    out.push(0);

    let heading_cap = (max_points * 2 / 3).max(16).min(max_points);
    if outline.len() <= heading_cap {
        for h in outline {
            if h.offset <= source_len {
                out.push(h.offset);
            }
        }
    } else {
        for i in 0..heading_cap {
            let idx = i * (outline.len() - 1) / (heading_cap - 1).max(1);
            let off = outline[idx].offset;
            if off <= source_len {
                out.push(off);
            }
        }
    }

    let remaining = max_points.saturating_sub(out.len());
    if remaining > 0 && !blocks.is_empty() {
        if blocks.len() <= remaining {
            for &b in blocks {
                if b <= source_len {
                    out.push(b);
                }
            }
        } else {
            for i in 0..remaining {
                let idx = i * (blocks.len() - 1) / (remaining - 1).max(1);
                let b = blocks[idx];
                if b <= source_len {
                    out.push(b);
                }
            }
        }
    }

    out.sort_unstable();
    out.dedup();
    out.truncate(max_points);
    out
}

/// Compute a `DocumentAnchor` from measured `(source_byte, content_y)` landmarks and a scroll position.
pub(crate) fn anchor_from_landmarks(
    text: &str,
    points: &[(usize, f32)],
    scroll_y: f32,
    max_y: f32,
    mode: Mode,
) -> DocumentAnchor {
    if scroll_y <= 0.5 {
        return DocumentAnchor::top(mode);
    }
    let fraction = if max_y > 0.5 {
        (scroll_y / max_y).clamp(0., 1.)
    } else {
        0.
    };
    let at_bottom = max_y > 0.5 && scroll_y >= max_y - 1.0;

    if !points.is_empty() {
        let i = points.partition_point(|&(_, y)| y <= scroll_y + 4.0);
        if i == 0 {
            let (byte_a, _) = points[0];
            let byte = clamp_char_boundary(text, byte_a);
            return DocumentAnchor {
                source_byte: byte,
                source_line: line_number_at_byte(text, byte),
                local_offset: 0.,
                fraction,
                at_bottom,
                kind: AnchorKind::SourceByte,
                scroll_y,
                captured_from: mode,
            };
        }
        let (byte_a, y_a) = points[i - 1];
        if i < points.len() {
            let (byte_b, y_b) = points[i];
            let dy = y_b - y_a;
            if dy > 1.0 && byte_b > byte_a && scroll_y > y_a + 4.0 {
                let t = ((scroll_y - y_a) / dy).clamp(0., 1.);
                let interp = byte_a + (((byte_b - byte_a) as f32) * t) as usize;
                let byte = clamp_char_boundary(text, interp);
                return DocumentAnchor {
                    source_byte: byte,
                    source_line: line_number_at_byte(text, byte),
                    local_offset: 0.,
                    fraction,
                    at_bottom,
                    kind: AnchorKind::SourceByte,
                    scroll_y,
                    captured_from: mode,
                };
            }
        }
        let byte = clamp_char_boundary(text, byte_a);
        return DocumentAnchor {
            source_byte: byte,
            source_line: line_number_at_byte(text, byte),
            local_offset: (scroll_y - y_a).max(0.),
            fraction,
            at_bottom,
            kind: AnchorKind::SourceByte,
            scroll_y,
            captured_from: mode,
        };
    }

    let byte = approx_byte_for_fraction(text, fraction);
    DocumentAnchor {
        source_byte: byte,
        source_line: line_number_at_byte(text, byte),
        local_offset: 0.,
        fraction,
        at_bottom,
        kind: AnchorKind::Fraction,
        scroll_y,
        captured_from: mode,
    }
}

/// Resolve a target scroll Y from measured `(source_byte, content_y)` landmarks.
pub(crate) fn y_from_landmarks(
    points: &[(usize, f32)],
    anchor: &DocumentAnchor,
    max_y: f32,
    source_len: usize,
) -> f32 {
    if max_y <= 0.5 || (anchor.source_byte == 0 && anchor.local_offset <= 0.5 && !anchor.at_bottom) {
        return 0.;
    }
    if points.is_empty() {
        return (anchor.fraction * max_y).clamp(0., max_y);
    }
    let i = points.partition_point(|&(b, _)| b <= anchor.source_byte);
    if i == 0 {
        return 0.;
    }
    let (byte_a, y_a) = points[i - 1];
    if i < points.len() {
        let (byte_b, y_b) = points[i];
        if byte_b > byte_a && anchor.source_byte > byte_a {
            let t = (anchor.source_byte - byte_a) as f32 / (byte_b - byte_a) as f32;
            return (y_a + t * (y_b - y_a)).clamp(0., max_y);
        }
        return (y_a + anchor.local_offset).clamp(0., max_y);
    }
    if anchor.source_byte > byte_a && source_len > byte_a && max_y > y_a {
        let t = (anchor.source_byte - byte_a) as f32 / (source_len - byte_a) as f32;
        return (y_a + t * (max_y - y_a)).clamp(0., max_y);
    }
    (y_a + anchor.local_offset).clamp(0., max_y)
}

/// Extract sorted `(source_byte, content_y)` landmarks from the mounted Preview geometry.
pub(crate) fn preview_landmarks(d: &Document) -> Vec<(usize, f32)> {
    let Some(origin) = d.scroll_sync.preview.content_y.get() else {
        return Vec::new();
    };
    let mut blocks: Vec<(usize, f32)> = d
        .scroll_sync
        .preview
        .block_y
        .borrow()
        .iter()
        .filter_map(|(&id, &y)| {
            let byte = match id {
                BlockId::Heading(i) => d.outline.get(i)?.offset,
                BlockId::Body(byte) => byte,
            };
            Some((byte, (y - origin).max(0.)))
        })
        .collect();
    blocks.sort_unstable_by_key(|&(byte, _)| byte);
    blocks.dedup_by_key(|(byte, _)| *byte);
    blocks
}

pub(crate) fn capture_from_preview(d: &Document, pos: ScrollPos) -> DocumentAnchor {
    let text = if d.resident() { d.editor().text.as_str() } else { "" };
    if pos.offset[1] <= 0.5 {
        return DocumentAnchor::top(d.mode);
    }
    // Check windowed virtual anchor first if available.
    if let Some(snapshot) = d.reading_position.snapshot.as_ref()
        && let Some(anchor) = snapshot.anchor.as_ref()
        && let Some(byte) = crate::ui::scroll_sync::block_byte(d, &anchor.key)
    {
        let b = clamp_char_boundary(text, byte);
        let fraction = if pos.max[1] > 0.5 {
            (pos.offset[1] / pos.max[1]).clamp(0., 1.)
        } else {
            0.
        };
        return DocumentAnchor {
            source_byte: b,
            source_line: line_number_at_byte(text, b),
            local_offset: (anchor.local_offset as f32).max(0.),
            fraction,
            at_bottom: pos.max[1] > 0.5 && pos.offset[1] >= pos.max[1] - 1.0,
            kind: AnchorKind::SourceByte,
            scroll_y: pos.offset[1],
            captured_from: d.mode,
        };
    }
    let points = preview_landmarks(d);
    anchor_from_landmarks(text, &points, pos.offset[1], pos.max[1], d.mode)
}

pub(crate) fn capture_from_editor(d: &Document, pos: ScrollPos) -> DocumentAnchor {
    let text = if d.resident() { d.editor().text.as_str() } else { "" };
    if pos.offset[1] <= 0.5 {
        return DocumentAnchor::top(d.mode);
    }
    let fraction = if pos.max[1] > 0.5 {
        (pos.offset[1] / pos.max[1]).clamp(0., 1.)
    } else {
        0.
    };
    let at_bottom = pos.max[1] > 0.5 && pos.offset[1] >= pos.max[1] - 1.0;
    if let Some(source) = d.scroll_sync.source.snapshot()
        && d.scroll_sync.source.is_wrap_settled()
    {
        let a = source.anchor_at_scroll_y(pos.offset[1]);
        let byte = clamp_char_boundary(text, a.byte);
        let line_y = source.y_for_byte(byte) + source.pad_y();
        return DocumentAnchor {
            source_byte: byte,
            source_line: line_number_at_byte(text, byte),
            local_offset: (pos.offset[1] - line_y).max(0.),
            fraction,
            at_bottom,
            kind: AnchorKind::SourceByte,
            scroll_y: pos.offset[1],
            captured_from: d.mode,
        };
    }
    let byte = approx_byte_for_fraction(text, fraction);
    DocumentAnchor {
        source_byte: byte,
        source_line: line_number_at_byte(text, byte),
        local_offset: 0.,
        fraction,
        at_bottom,
        kind: AnchorKind::Fraction,
        scroll_y: pos.offset[1],
        captured_from: d.mode,
    }
}

pub(crate) fn capture_from_live(d: &Document, pos: ScrollPos) -> DocumentAnchor {
    let text = if d.resident() { d.editor().text.as_str() } else { "" };
    anchor_from_landmarks(
        text,
        &d.view_anchor.live_landmarks.points,
        pos.offset[1],
        pos.max[1],
        Mode::Live,
    )
}

/// Capture the active mode's current reading position before switching `from -> to`.
/// If a prior mode-switch restore is still pending (the user switched modes rapidly
/// without scrolling), preserve that original anchor instead of overwriting with y=0.
pub(crate) fn prepare_mode_switch(d: &mut Document, from: Mode, to: Mode) {
    if from == to || d.large.is_some() || !d.resident() {
        return;
    }
    let revision = d.editor().content_revision();
    let unfinished = d
        .view_anchor
        .pending
        .as_ref()
        .filter(|p| !p.is_done())
        .map(|p| p.anchor);
    let anchor = if let Some(pending_anchor) = unfinished {
        pending_anchor
    } else if d.view_anchor.canonical
        && d.view_anchor.canonical_revision == revision
        && let Some(kept) = d.view_anchor.current
    {
        // No user scroll or edit since the anchor was established: keep the exact
        // canonical anchor rather than re-capturing an approximate one (#95).
        kept
    } else {
        let fresh = match from {
            Mode::Preview => d
                .reading_position
                .snapshot
                .as_ref()
                .map(|s| capture_from_preview(d, s.position)),
            Mode::Editor => {
                let pos = d.scroll_sync.positions[0];
                if pos.viewport[1] > 0.5 || pos.offset[1] > 0.5 {
                    Some(capture_from_editor(d, pos))
                } else {
                    None
                }
            }
            Mode::Split => {
                if d.view_anchor.last_split_side == 0 {
                    let pos = d.scroll_sync.positions[0];
                    if pos.viewport[1] > 0.5 || pos.offset[1] > 0.5 {
                        Some(capture_from_editor(d, pos))
                    } else {
                        d.reading_position
                            .snapshot
                            .as_ref()
                            .map(|s| capture_from_preview(d, s.position))
                    }
                } else {
                    d.reading_position
                        .snapshot
                        .as_ref()
                        .map(|s| capture_from_preview(d, s.position))
                        .or_else(|| {
                            let pos = d.scroll_sync.positions[0];
                            (pos.viewport[1] > 0.5 || pos.offset[1] > 0.5)
                                .then(|| capture_from_editor(d, pos))
                        })
                }
            }
            Mode::Live => {
                let pos = d.view_anchor.live_pos;
                if pos.viewport[1] > 0.5 || pos.offset[1] > 0.5 {
                    Some(capture_from_live(d, pos))
                } else {
                    None
                }
            }
        };
        fresh
            .or(d.view_anchor.current)
            .unwrap_or_else(|| DocumentAnchor::top(from))
    };

    d.view_anchor.current = Some(anchor);
    d.view_anchor.canonical = true;
    d.view_anchor.canonical_revision = revision;
    // Editor <-> Split changes the source pane width, and the source layout snapshot
    // can still describe the previous width when the editor restore first runs.
    // Keep the anchor so the restore can be redone once the new layout is published.
    d.view_anchor.editor_watch =
        matches!(to, Mode::Editor | Mode::Split).then_some(EditorAnchorWatch {
            anchor,
            layout_sig: None,
        });
    // Supersede any stale Preview-only snapshot restore so returning to Preview
    // uses the unified anchor rather than an outdated pre-switch Preview offset.
    d.reading_position.needs_restore = false;
    d.view_anchor.live_jump = None;

    let live_serial = d.view_anchor.next_live_serial();
    d.view_anchor.pending = Some(PendingViewRestore {
        from_mode: from,
        to_mode: to,
        anchor,
        need_editor: matches!(to, Mode::Editor | Mode::Split),
        need_preview: matches!(to, Mode::Preview | Mode::Split),
        need_live: to == Mode::Live,
        attempts: 0,
        preview_applied_y: None,
        editor_applied_y: None,
        live_applied_y: None,
        live_serial,
    });

    log_capture(d.id, from, to, &anchor);
}

pub(crate) fn record_heading_anchor(d: &mut Document, source_byte: usize) {
    if !d.resident() {
        return;
    }
    let byte = clamp_char_boundary(d.editor().text.as_str(), source_byte);
    let len = d.editor().text.len();
    d.view_anchor.canonical = true;
    d.view_anchor.canonical_revision = d.editor().content_revision();
    d.view_anchor.current = Some(DocumentAnchor {
        source_byte: byte,
        source_line: line_number_at_byte(d.editor().text.as_str(), byte),
        local_offset: 0.,
        fraction: if len == 0 {
            0.
        } else {
            (byte as f32 / len as f32).clamp(0., 1.)
        },
        at_bottom: false,
        kind: AnchorKind::Heading,
        scroll_y: 0.,
        captured_from: d.mode,
    });
}

/// A link jump or other explicit navigation moved the viewport without a user
/// scroll gesture; the next mode switch must capture the new position.
pub(crate) fn release_canonical_anchor(d: &mut Document) {
    d.view_anchor.canonical = false;
}

pub(crate) fn cancel_pending_by_user_scroll(d: &mut Document, pane: &'static str, scroll_y_after: f32) {
    // The user moved the viewport: the next mode switch captures a fresh anchor.
    d.view_anchor.canonical = false;
    d.view_anchor.editor_watch = None;
    if let Some(pending) = d.view_anchor.pending.take() {
        if !pending.is_done() {
            log_restore(
                d.id,
                pending.from_mode,
                pending.to_mode,
                pane,
                &pending.anchor,
                scroll_y_after,
                RestoreOutcome::CancelledByUserScroll,
            );
        }
    }
}

pub(crate) fn supersede_pending(d: &mut Document, pane: &'static str) {
    // Outline navigation moves the viewport; `record_heading_anchor` then stores
    // the heading as the new canonical anchor when the heading is known.
    d.view_anchor.canonical = false;
    d.view_anchor.editor_watch = None;
    if let Some(pending) = d.view_anchor.pending.take() {
        if !pending.is_done() {
            log_restore(
                d.id,
                pending.from_mode,
                pending.to_mode,
                pane,
                &pending.anchor,
                0.,
                RestoreOutcome::Superseded,
            );
        }
    }
}

pub(crate) fn log_capture(doc_id: u64, from_mode: Mode, to_mode: Mode, anchor: &DocumentAnchor) {
    crate::op_log::operation(
        Level::Info,
        "view_anchor_capture",
        &[
            ("doc", Value::Count(doc_id)),
            ("from_mode", Value::Code(crate::op_log::mode_name(from_mode))),
            ("to_mode", Value::Code(crate::op_log::mode_name(to_mode))),
            ("anchor_kind", Value::Code(anchor.kind.code())),
            ("source_line", Value::Count(anchor.source_line as u64)),
            ("source_byte", Value::Count(anchor.source_byte as u64)),
            ("scroll_y_before", Value::Count(anchor.scroll_y.max(0.).round() as u64)),
        ],
    );
}

pub(crate) fn log_restore(
    doc_id: u64,
    from_mode: Mode,
    to_mode: Mode,
    pane: &'static str,
    anchor: &DocumentAnchor,
    scroll_y_after: f32,
    outcome: RestoreOutcome,
) {
    crate::op_log::operation(
        Level::Info,
        "view_anchor_restore",
        &[
            ("doc", Value::Count(doc_id)),
            ("from_mode", Value::Code(crate::op_log::mode_name(from_mode))),
            ("to_mode", Value::Code(crate::op_log::mode_name(to_mode))),
            ("pane", Value::Code(pane)),
            ("anchor_kind", Value::Code(anchor.kind.code())),
            ("source_line", Value::Count(anchor.source_line as u64)),
            ("source_byte", Value::Count(anchor.source_byte as u64)),
            ("scroll_y_before", Value::Count(anchor.scroll_y.max(0.).round() as u64)),
            ("scroll_y_after", Value::Count(scroll_y_after.max(0.).round() as u64)),
            ("outcome", Value::Code(outcome.code())),
        ],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn landmarks_round_trip_middle_and_bottom() {
        let mut text = String::new();
        let mut points = Vec::new();
        for i in 0..20 {
            let byte = text.len();
            points.push((byte, (i as f32) * 120.0));
            text.push_str(&format!("## Section {i}\n\nParagraph line for section {i}.\n\n"));
        }
        let max_y = 2000.0;
        let mid = anchor_from_landmarks(&text, &points, 1020.0, max_y, Mode::Preview);
        assert_eq!(mid.kind, AnchorKind::SourceByte);
        assert!(mid.source_byte > 0 && mid.source_line > 1);
        let restored_y = y_from_landmarks(&points, &mid, max_y, text.len());
        assert!((restored_y - 1020.0).abs() < 15.0, "got {restored_y}");

        let top = anchor_from_landmarks(&text, &points, 0.0, max_y, Mode::Preview);
        assert_eq!(top.kind, AnchorKind::Top);
        assert_eq!(top.source_byte, 0);
        assert_eq!(y_from_landmarks(&points, &top, max_y, text.len()), 0.0);
    }

    #[test]
    fn sample_landmarks_caps_and_deduplicates() {
        let headings: Vec<Heading> = (0..100)
            .map(|i| Heading { level: 2, title: format!("H{i}"), offset: i * 100 })
            .collect();
        let blocks: Vec<usize> = (0..300).map(|i| i * 40).collect();
        let sampled = sample_live_landmarks(&headings, &blocks, 15_000, 96);
        assert!(sampled.len() <= 96);
        assert_eq!(sampled[0], 0);
        assert!(sampled.windows(2).all(|w| w[0] < w[1]));
    }
}
