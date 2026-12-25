//! Portable reading-position anchors and privacy-safe diagnostics for seamless
//! live reload of clean Preview documents (#101).
//!
//! Fingerprints are strictly in-memory hashes + lengths (never persisted, never
//! logged). Diagnostics emit only closed enum codes, counts, revisions, offsets
//! and durations through the unified local `app_log!` pipeline.
use super::{BlockId, Document};
use nomder_core::{disk_pages::Source, outline::Heading};
use std::time::Instant;

const SAMPLE_BYTES: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BlockFingerprint {
    pub(crate) hash: u64,
    pub(crate) len: usize,
}

/// Deterministic FNV-1a 64-bit hash over normalized block bytes (ignoring CR
/// before LF and trailing line endings so CRLF/LF changes preserve matches).
pub(crate) fn fingerprint_bytes(bytes: &[u8]) -> Option<BlockFingerprint> {
    let mut end = bytes.len();
    while end > 0 && matches!(bytes[end - 1], b'\r' | b'\n') {
        end -= 1;
    }
    let slice = &bytes[..end];
    if slice.is_empty() {
        return None;
    }
    let mut hash: u64 = 0xcbf29ce484222325;
    let mut len = 0usize;
    let mut i = 0usize;
    while i < slice.len() {
        let b = slice[i];
        if b == b'\r' && slice.get(i + 1) == Some(&b'\n') {
            i += 1;
            continue;
        }
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
        len += 1;
        i += 1;
    }
    (len > 0).then_some(BlockFingerprint { hash, len })
}

pub(crate) fn fingerprint_str(s: &str) -> Option<BlockFingerprint> {
    fingerprint_bytes(s.as_bytes())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CaptureKind {
    BlockAnchor,
    HeadingAnchor,
    PageOffset,
    None,
}

impl CaptureKind {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::BlockAnchor => "block_anchor",
            Self::HeadingAnchor => "heading_anchor",
            Self::PageOffset => "page_offset",
            Self::None => "none",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RelocationMethod {
    SameBytes,
    Shifted,
    Fingerprint,
    PreviousHeading,
    ClampedOffset,
    #[allow(dead_code)]
    Failed,
}

impl RelocationMethod {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::SameBytes => "same_bytes",
            Self::Shifted => "shifted",
            Self::Fingerprint => "fingerprint",
            Self::PreviousHeading => "previous_heading",
            Self::ClampedOffset => "clamped_offset",
            Self::Failed => "failed",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RestoreOutcome {
    Restored,
    CancelledByUserScroll,
    NotObserved,
}

impl RestoreOutcome {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::Restored => "restored",
            Self::CancelledByUserScroll => "cancelled_by_user_scroll",
            Self::NotObserved => "not_observed",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct CapturedReloadAnchor {
    pub(crate) kind: CaptureKind,
    pub(crate) old_byte: u64,
    pub(crate) local_offset: f32,
    pub(crate) scroll_offset: f32,
    pub(crate) scroll_x: f32,
    pub(crate) old_source_len: u64,
    pub(crate) block_fp: Option<BlockFingerprint>,
    pub(crate) prev_heading_fp: Option<(u8, BlockFingerprint)>,
    pub(crate) page_sample_fp: Option<BlockFingerprint>,
    pub(crate) page_sample_len: usize,
}

impl CapturedReloadAnchor {
    pub(crate) fn empty() -> Self {
        Self {
            kind: CaptureKind::None,
            old_byte: 0,
            local_offset: 0.,
            scroll_offset: 0.,
            scroll_x: 0.,
            old_source_len: 0,
            block_fp: None,
            prev_heading_fp: None,
            page_sample_fp: None,
            page_sample_len: 0,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct PendingReloadRestore {
    pub(crate) captured: CapturedReloadAnchor,
    pub(crate) target_revision: u64,
    pub(crate) target_byte: u64,
    pub(crate) local_offset: f32,
    pub(crate) fallback_scroll_y: f32,
    pub(crate) scroll_x: f32,
    pub(crate) method: RelocationMethod,
    pub(crate) target_page_pending: bool,
    pub(crate) issued: bool,
    pub(crate) expected_scroll_y: Option<f32>,
    pub(crate) reload_started_at: Instant,
    pub(crate) active_at_reload: bool,
    pub(crate) attempts: u8,
}

pub(crate) fn preview_tier(d: &Document) -> &'static str {
    if let Some(r) = &d.large {
        if r.continuous.is_some() || d.reading_position.continuous.is_some() {
            "continuous"
        } else {
            "paged"
        }
    } else if d.preview_key().is_some() {
        "windowed"
    } else {
        "normal"
    }
}

fn block_slice<'a>(source: &'a str, blocks: &[usize], start: usize) -> Option<&'a str> {
    let idx = blocks.binary_search(&start).ok()?;
    let end = blocks.get(idx + 1).copied().unwrap_or(source.len()).min(source.len());
    source.get(start..end)
}

fn heading_line_fp(source: &str, offset: usize) -> Option<BlockFingerprint> {
    let tail = source.get(offset..)?;
    let line = tail.split('\n').next().unwrap_or(tail);
    fingerprint_str(line)
}

fn nearest_preceding_heading(
    source: &str,
    outline: &[Heading],
    byte: usize,
) -> Option<(u8, BlockFingerprint)> {
    let idx = outline.partition_point(|h| h.offset <= byte).checked_sub(1)?;
    let h = &outline[idx];
    Some((h.level, heading_line_fp(source, h.offset)?))
}

fn snap_to_block(blocks: &[usize], byte: usize) -> usize {
    if blocks.is_empty() {
        return 0;
    }
    let idx = blocks.partition_point(|&b| b <= byte).saturating_sub(1);
    blocks[idx]
}

fn top_rendered_block(d: &Document, scroll_y: f32) -> Option<(usize, f32, bool)> {
    let origin = d.scroll_sync.preview.content_y.get()?;
    let blocks = d.scroll_sync.preview.block_y.borrow();
    if blocks.is_empty() {
        return None;
    }
    let mut entries: Vec<(f32, usize, bool)> = blocks
        .iter()
        .filter_map(|(&id, &y)| match id {
            BlockId::Heading(i) => Some((y - origin, d.outline.get(i)?.offset, true)),
            BlockId::Body(byte) => Some((y - origin, byte, false)),
        })
        .collect();
    if entries.is_empty() {
        return None;
    }
    entries.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let mut chosen = entries[0];
    for entry in &entries {
        if entry.0 <= scroll_y + 1.0 {
            chosen = *entry;
        } else {
            break;
        }
    }
    let local = (scroll_y - chosen.0).max(0.0);
    Some((chosen.1, local, chosen.2))
}

/// Capture the current reading position before replacing a clean document.
pub(crate) fn capture(d: &Document) -> CapturedReloadAnchor {
    // 1. Paged / continuous large files.
    if let Some(reader) = &d.large {
        let page = reader.pages[reader.current];
        let snap = d
            .reading_position
            .snapshot
            .as_ref()
            .filter(|s| s.page == Some(reader.current));
        let scroll_y = snap.map_or(0., |s| s.position.offset[1]);
        let scroll_x = snap.map_or(0., |s| s.position.offset[0]);

        if let Some(bm) = d.reading_position.continuous {
            let byte = bm.byte();
            let sample = reader.source.read_sample(byte, SAMPLE_BYTES);
            return CapturedReloadAnchor {
                kind: CaptureKind::PageOffset,
                old_byte: byte,
                local_offset: bm.local_offset(),
                scroll_offset: scroll_y,
                scroll_x,
                old_source_len: reader.source.len(),
                block_fp: None,
                prev_heading_fp: None,
                page_sample_fp: sample.as_deref().and_then(fingerprint_bytes),
                page_sample_len: sample.as_ref().map_or(0, Vec::len),
            };
        }

        if reader.current == 0 && scroll_y <= 0.5 {
            return CapturedReloadAnchor::empty();
        }

        // Prefer intra-page block byte when markdown page geometry is available.
        let (intra_byte, local_offset, block_fp) = if scroll_y > 0.5 && !d.literal_page() {
            if let Some((byte, local, _)) = top_rendered_block(d, scroll_y) {
                let fp = block_slice(&reader.text, &d.blocks, byte)
                    .and_then(fingerprint_str)
                    .or_else(|| {
                        reader
                            .text
                            .get(byte..)
                            .and_then(|s| s.split('\n').next())
                            .and_then(fingerprint_str)
                    });
                (byte, local, fp)
            } else {
                (0, 0., None)
            }
        } else {
            (0, 0., None)
        };
        let abs_byte = page.start.saturating_add(intra_byte as u64);
        let sample_slice = reader
            .text
            .as_bytes()
            .get(intra_byte..)
            .map(|b| &b[..b.len().min(SAMPLE_BYTES)])
            .unwrap_or(&[]);
        return CapturedReloadAnchor {
            kind: CaptureKind::PageOffset,
            old_byte: abs_byte,
            local_offset,
            scroll_offset: scroll_y,
                scroll_x,
            old_source_len: reader.source.len(),
            block_fp,
            prev_heading_fp: nearest_preceding_heading(&reader.text, &d.outline, intra_byte),
            page_sample_fp: fingerprint_bytes(sample_slice),
            page_sample_len: sample_slice.len(),
        };
    }

    // 2. Editable Markdown documents (normal & windowed preview).
    let Some(snap) = d.reading_position.snapshot.as_ref() else {
        return CapturedReloadAnchor::empty();
    };
    let scroll_y = snap.position.offset[1];
    let scroll_max = snap.position.max[1];
    let scroll_x = snap.position.offset[0];
    if scroll_y <= 0.5 {
        return CapturedReloadAnchor::empty();
    }
    let source = d.preview_source();
    let old_source_len = source.len() as u64;

    // 2a. Windowed preview: use captured ScrollAnchor if available.
    if d.preview_key().is_some()
        && let Some(anchor) = &snap.anchor
        && let Some((byte, local_q)) = crate::ui::reading_position::portable_anchor(d, anchor)
    {
        let byte = byte as usize;
        let is_heading = d.outline.binary_search_by_key(&byte, |h| h.offset).is_ok();
        let block_fp = block_slice(source, &d.blocks, byte)
            .and_then(fingerprint_str)
            .or_else(|| heading_line_fp(source, byte));
        return CapturedReloadAnchor {
            kind: if is_heading {
                CaptureKind::HeadingAnchor
            } else {
                CaptureKind::BlockAnchor
            },
            old_byte: byte as u64,
            local_offset: local_q as f32 / 4.,
            scroll_offset: scroll_y,
                scroll_x,
            old_source_len,
            block_fp,
            prev_heading_fp: nearest_preceding_heading(source, &d.outline, byte),
            page_sample_fp: None,
            page_sample_len: 0,
        };
    }

    // 2b. Normal preview: use rendered block layout geometry.
    if d.preview_key().is_none()
        && let Some((byte, local_offset, is_heading)) = top_rendered_block(d, scroll_y)
    {
        let block_fp = block_slice(source, &d.blocks, byte)
            .and_then(fingerprint_str)
            .or_else(|| heading_line_fp(source, byte));
        return CapturedReloadAnchor {
            kind: if is_heading {
                CaptureKind::HeadingAnchor
            } else {
                CaptureKind::BlockAnchor
            },
            old_byte: byte as u64,
            local_offset,
            scroll_offset: scroll_y,
                scroll_x,
            old_source_len,
            block_fp,
            prev_heading_fp: nearest_preceding_heading(source, &d.outline, byte),
            page_sample_fp: None,
            page_sample_len: 0,
        };
    }

    // 2c. Fallback when neither anchor nor block geometry was observed yet:
    // estimate source byte proportionally and snap to nearest top-level block.
    let approx = if scroll_max > 0.5 && !source.is_empty() {
        let frac = (scroll_y / scroll_max).clamp(0., 1.);
        ((frac as f64) * (source.len() as f64)).round() as usize
    } else {
        0
    };
    let byte = snap_to_block(&d.blocks, approx.min(source.len()));
    let is_heading = d.outline.binary_search_by_key(&byte, |h| h.offset).is_ok();
    let block_fp = block_slice(source, &d.blocks, byte).and_then(fingerprint_str);
    CapturedReloadAnchor {
        kind: if is_heading {
            CaptureKind::HeadingAnchor
        } else {
            CaptureKind::BlockAnchor
        },
        old_byte: byte as u64,
        local_offset: 0.,
        scroll_offset: scroll_y,
        scroll_x,
        old_source_len,
        block_fp,
        prev_heading_fp: nearest_preceding_heading(source, &d.outline, byte),
        page_sample_fp: None,
        page_sample_len: 0,
    }
}

/// Relocate a captured anchor into a newly loaded editable Markdown source.
pub(crate) fn relocate_editable(
    old_source: Option<&str>,
    new_source: &str,
    new_blocks: &[usize],
    new_outline: &[Heading],
    anchor: &CapturedReloadAnchor,
) -> (u64, f32, RelocationMethod) {
    if new_source.is_empty() {
        return (0, 0., RelocationMethod::ClampedOffset);
    }
    let old_byte = anchor.old_byte as usize;

    // 1. Unchanged prefix up to old_byte -> exact same byte.
    if let Some(old) = old_source
        && old_byte < new_source.len()
        && old_byte < old.len()
        && old.is_char_boundary(old_byte)
        && new_source.is_char_boundary(old_byte)
        && old[..old_byte] == new_source[..old_byte]
        && new_blocks.binary_search(&old_byte).is_ok()
    {
        let fp_ok = anchor.block_fp.is_none_or(|fp| {
            block_slice(new_source, new_blocks, old_byte).and_then(fingerprint_str) == Some(fp)
        });
        if fp_ok {
            return (old_byte as u64, anchor.local_offset, RelocationMethod::SameBytes);
        }
    }

    // 2. Unchanged suffix (insertion/deletion strictly above the anchor) -> byte delta shift.
    let delta = new_source.len() as isize - anchor.old_source_len as isize;
    if let Some(old) = old_source
        && old_byte <= old.len()
        && old.is_char_boundary(old_byte)
    {
        let shifted = old_byte as isize + delta;
        if shifted >= 0 && (shifted as usize) <= new_source.len() {
            let shifted = shifted as usize;
            if new_source.is_char_boundary(shifted)
                && old[old_byte..] == new_source[shifted..]
                && new_blocks.binary_search(&shifted).is_ok()
            {
                let method = if delta == 0 {
                    RelocationMethod::SameBytes
                } else {
                    RelocationMethod::Shifted
                };
                return (shifted as u64, anchor.local_offset, method);
            }
        }
    }

    // 3. Fingerprint relocation across top-level blocks.
    let expected = (old_byte as isize + delta).clamp(0, new_source.len() as isize) as usize;
    if let Some(target_fp) = anchor.block_fp {
        let mut best: Option<(bool, usize, usize)> = None; // (heading_match, dist, byte)
        for &start in new_blocks {
            let matches = block_slice(new_source, new_blocks, start)
                .and_then(fingerprint_str)
                == Some(target_fp);
            if !matches {
                continue;
            }
            let heading_match = anchor.prev_heading_fp.is_some()
                && nearest_preceding_heading(new_source, new_outline, start)
                    == anchor.prev_heading_fp;
            let dist = start.abs_diff(expected).min(start.abs_diff(old_byte));
            let replace = match best {
                None => true,
                Some((best_h, best_d, _)) => {
                    (heading_match && !best_h) || (heading_match == best_h && dist < best_d)
                }
            };
            if replace {
                best = Some((heading_match, dist, start));
            }
        }
        if let Some((_, _, byte)) = best {
            return (byte as u64, anchor.local_offset, RelocationMethod::Fingerprint);
        }
    }

    // 4. Nearest preceding heading fallback.
    if let Some((level, target_h_fp)) = anchor.prev_heading_fp {
        let mut best: Option<(usize, usize)> = None;
        for h in new_outline {
            if h.level != level {
                continue;
            }
            if heading_line_fp(new_source, h.offset) == Some(target_h_fp) {
                let dist = h.offset.abs_diff(expected).min(h.offset.abs_diff(old_byte));
                if best.is_none_or(|(d, _)| dist < d) {
                    best = Some((dist, h.offset));
                }
            }
        }
        if let Some((_, byte)) = best {
            return (byte as u64, 0., RelocationMethod::PreviousHeading);
        }
    }

    // 5. Clamped offset fallback (on a valid block / char boundary).
    let clamped = old_byte.min(new_source.len().saturating_sub(1));
    let byte = if !new_blocks.is_empty() {
        snap_to_block(new_blocks, clamped)
    } else {
        let mut b = clamped;
        while b > 0 && !new_source.is_char_boundary(b) {
            b -= 1;
        }
        b
    };
    (byte as u64, 0., RelocationMethod::ClampedOffset)
}

/// Relocate a captured anchor into a newly opened >16 MiB disk-backed `Source`.
pub(crate) fn relocate_large(
    old_len: u64,
    new_source: &Source,
    anchor: &CapturedReloadAnchor,
) -> (u64, RelocationMethod) {
    let new_len = new_source.len();
    let start = new_source.content_start();
    if new_len <= start {
        return (start, RelocationMethod::ClampedOffset);
    }
    let max_byte = new_len.saturating_sub(1);
    let same = anchor.old_byte.clamp(start, max_byte);
    let delta = new_len as i128 - old_len as i128;
    let shifted = (anchor.old_byte as i128 + delta).clamp(start as i128, max_byte as i128) as u64;

    if let Some(sample_fp) = anchor.page_sample_fp
        && anchor.page_sample_len > 0
    {
        // Prefer shifted byte when file length changed (insertion/deletion above),
        // or same byte when bytes at the old offset still match (edit below).
        if delta != 0
            && new_source
                .read_sample(shifted, anchor.page_sample_len)
                .as_deref()
                .and_then(fingerprint_bytes)
                == Some(sample_fp)
        {
            return (shifted, RelocationMethod::Shifted);
        }
        if new_source
            .read_sample(same, anchor.page_sample_len)
            .as_deref()
            .and_then(fingerprint_bytes)
            == Some(sample_fp)
        {
            return (same, RelocationMethod::SameBytes);
        }
    }

    if delta == 0 {
        (same, RelocationMethod::SameBytes)
    } else {
        (same, RelocationMethod::ClampedOffset)
    }
}

pub(crate) fn log_disk_refresh(
    trigger: &'static str,
    tier: &'static str,
    outcome: &'static str,
    active: bool,
    old_rev: u64,
    new_rev: u64,
    old_bytes: u64,
    new_bytes: u64,
    duration_ms: u64,
) {
    crate::app_log::app_log!(
        if matches!(outcome, "unreadable_kept_last" | "large_tab_limit") {
            crate::app_log::Level::Warn
        } else {
            crate::app_log::Level::Info
        },
        "reload",
        "disk_refresh",
        "trigger" => crate::app_log::Value::Code(trigger),
        "tier" => crate::app_log::Value::Code(tier),
        "outcome" => crate::app_log::Value::Code(outcome),
        "active" => crate::app_log::Value::Flag(active),
        "old_rev" => crate::app_log::Value::Count(old_rev),
        "new_rev" => crate::app_log::Value::Count(new_rev),
        "old_bytes" => crate::app_log::Value::Count(old_bytes),
        "new_bytes" => crate::app_log::Value::Count(new_bytes),
        "duration_ms" => crate::app_log::Value::Count(duration_ms),
    );
}

pub(crate) fn log_preview_reload_anchor(
    capture: CaptureKind,
    relocation: RelocationMethod,
    restore: RestoreOutcome,
    tier: &'static str,
    active: bool,
    old_offset: u64,
    new_offset: u64,
    elapsed_ms: u64,
) {
    crate::app_log::app_log!(
        if matches!(restore, RestoreOutcome::NotObserved) || matches!(relocation, RelocationMethod::Failed) {
            crate::app_log::Level::Warn
        } else {
            crate::app_log::Level::Info
        },
        "reload",
        "preview_reload_anchor",
        "capture" => crate::app_log::Value::Code(capture.code()),
        "relocation" => crate::app_log::Value::Code(relocation.code()),
        "restore" => crate::app_log::Value::Code(restore.code()),
        "tier" => crate::app_log::Value::Code(tier),
        "active" => crate::app_log::Value::Flag(active),
        "old_offset" => crate::app_log::Value::Count(old_offset),
        "new_offset" => crate::app_log::Value::Count(new_offset),
        "elapsed_ms" => crate::app_log::Value::Count(elapsed_ms),
    );
}
