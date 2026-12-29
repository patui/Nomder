//! Per-window incremental Markdown index host & Live Edit span cache (#223).
//!
//! Stored inside `StateSlots` so `State` and `Document` field counts stay unchanged.
//! Coordinates:
//! - Revision-bound `IncrementalMdIndex` + `IncrementalScheduler` per open tab
//! - Visible-first invalidation and semantic fence/frontmatter propagation
//! - Scroll/resize same-revision cache hits (zero re-parsing)
//! - Bounded idle-fill stepping during `app::poll` (skipped during active IME composition)
//! - Per-revision Live Edit inline + code-block span cache (no per-frame re-lexing on scroll/caret)
//! - Privacy-safe `app_log` diagnostics (typed counts/codes only; never logs text or paths)

#[cfg(test)]
mod tests;

use crate::app_log::{Level, Value, app_log};
use crate::state_slots::{Slot, StateSlots};
use crate::workspace::State;
use nomder_core::incremental_md::{
    DEFAULT_VIEWPORT_MARGIN, EditDelta, IncrementalMdIndex, IncrementalScheduler,
    InvalidationScope, RevisionStamp, StepBudget, UpdateReport, VisibleWindow,
};
use rune::{ScrollPos, Span, TextDecoration, TextEdit, Tx};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::time::Duration;

const EDIT_STEP_BUDGET: StepBudget = StepBudget::new(512);
const IDLE_STEP_BUDGET: StepBudget = StepBudget::new(256);
const MAX_LIVE_SPAN_ENTRIES: usize = 8;

static INCREMENTAL_MD: Slot<IncrementalMdHost> = Slot::new_untracked_mut();

pub(crate) fn register_slots(slots: &mut StateSlots) {
    slots.register(&INCREMENTAL_MD, IncrementalMdHost::default());
}

struct DocIncrementalState {
    index: IncrementalMdIndex,
    scheduler: IncrementalScheduler,
    last_visible: VisibleWindow,
    last_report: Option<UpdateReport>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct LiveSpanKey {
    pub(crate) doc_id: u64,
    pub(crate) source_model: u64,
    pub(crate) source_revision: u64,
    pub(crate) dark: bool,
    pub(crate) theme_sig: [nomder_core::theme::Rgb; 2],
    pub(crate) font_size_bits: u32,
    pub(crate) runs_len: usize,
    pub(crate) code_blocks_len: usize,
    pub(crate) raw_blocks_len: usize,
}

#[derive(Default)]
struct LiveSpanCache {
    entries: Vec<(LiveSpanKey, Vec<Span>, Vec<TextDecoration>)>,
    hits: u64,
    misses: u64,
}

#[derive(Default)]
pub(crate) struct IncrementalMdHost {
    docs: BTreeMap<u64, DocIncrementalState>,
    live_spans: RefCell<LiveSpanCache>,
}

fn latency_bucket(us: u64) -> &'static str {
    match us {
        0..=999 => "lt_1ms",
        1_000..=4_999 => "1_5ms",
        5_000..=19_999 => "5_20ms",
        20_000..=99_999 => "20_100ms",
        _ => "gte_100ms",
    }
}

fn log_report(event: &'static str, r: UpdateReport, stale_dropped: u64) {
    app_log!(
        Level::Info,
        "incremental_md",
        event,
        "revision" => Value::Count(r.revision),
        "scope" => Value::Code(r.scope.code()),
        "visible_lines" => Value::Count(r.visible_lines as u64),
        "cached_hit_lines" => Value::Count(r.cached_hit_lines as u64),
        "recomputed_lines" => Value::Count(r.recomputed_lines as u64),
        "propagated_lines" => Value::Count(r.propagated_lines as u64),
        "dirty_remaining" => Value::Count(r.dirty_remaining as u64),
        "stale_dropped" => Value::Count(stale_dropped),
        "latency_bucket" => Value::Code(latency_bucket(r.latency_us))
    );
}

/// Compute the visible logical line window from scroll position and editor line height.
pub(crate) fn visible_window_from_scroll(
    pos: ScrollPos,
    line_px: f32,
    caret_line: usize,
) -> VisibleWindow {
    let lh = line_px.max(12.0);
    if pos.viewport[1] > 1.0 {
        let start = (pos.offset[1].max(0.0) / lh).floor() as usize;
        let vis_count = ((pos.viewport[1] / lh).ceil() as usize).max(16);
        VisibleWindow::new(start, start.saturating_add(vis_count), DEFAULT_VIEWPORT_MARGIN)
    } else {
        VisibleWindow::around(caret_line, 40)
    }
}

fn edit_delta_from_text_edit(edit: &TextEdit, prev_rev: u64) -> Option<EditDelta> {
    let last = edit.last_edit()?;
    let cur_rev = edit.content_revision();
    if last.new_rev != cur_rev || last.prev_rev != prev_rev {
        return None;
    }
    let start = last.at as usize;
    let old_end = start.checked_add(last.removed as usize)?;
    let new_end = start.checked_add(last.inserted as usize)?;
    Some(EditDelta {
        start,
        old_end,
        new_end,
        new_revision: cur_rev,
    })
}

fn caret_line_hint(text: &str, focus: usize) -> usize {
    let clamped = focus.min(text.len());
    let end = if text.is_char_boundary(clamped) {
        clamped
    } else {
        text.floor_char_boundary(clamped)
    };
    text.as_bytes()[..end].iter().filter(|&&b| b == b'\n').count()
}

/// Observe a canonical source edit for `doc_id` without altering text, undo, or IME state.
pub(crate) fn observe_source_edit(s: &mut State, doc_id: u64) -> Option<UpdateReport> {
    let line_px = (f32::from(s.appearance.current().editor_size) * 1.5).max(14.0);
    let doc = s.docs.iter().find(|d| d.id == doc_id)?;
    if !doc.resident() || doc.large.is_some() {
        return None;
    }
    let edit = doc.editor();
    // Do not disrupt active IME preedit/composition.
    if edit.is_composing() {
        return None;
    }
    let rev = edit.content_revision();
    let pos = doc.scroll_sync.positions[0];
    let caret_line = caret_line_hint(&edit.text, edit.focus);
    let visible = visible_window_from_scroll(pos, line_px, caret_line);
    let live_ids: Vec<u64> = s.docs.iter().map(|d| d.id).collect();

    let host = s.slots.poll_mut(&INCREMENTAL_MD);
    host.docs.retain(|id, _| live_ids.contains(id));

    let doc = s.docs.iter().find(|d| d.id == doc_id)?;
    let edit = doc.editor();

    let (report, stale_dropped) = if let Some(entry) = host.docs.get_mut(&doc_id) {
        let hint = edit_delta_from_text_edit(edit, entry.index.revision());
        let stamp = entry.scheduler.schedule(doc_id, rev);
        let report = entry.index.sync_source(
            &edit.text,
            rev,
            stamp.generation,
            hint,
            visible,
            EDIT_STEP_BUDGET,
        );
        let _ = entry.scheduler.accept(stamp);
        entry.last_visible = visible;
        entry.last_report = Some(report);
        (report, entry.scheduler.stats().stale_dropped)
    } else {
        let mut scheduler = IncrementalScheduler::new();
        let stamp = scheduler.schedule(doc_id, rev);
        let (index, report) = IncrementalMdIndex::build(
            doc_id,
            rev,
            stamp.generation,
            &edit.text,
            visible,
            EDIT_STEP_BUDGET,
        );
        let _ = scheduler.accept(stamp);
        let stale = scheduler.stats().stale_dropped;
        host.docs.insert(
            doc_id,
            DocIncrementalState {
                index,
                scheduler,
                last_visible: visible,
                last_report: Some(report),
            },
        );
        (report, stale)
    };

    if report.scope != InvalidationScope::None || report.recomputed_lines > 0 {
        log_report("update", report, stale_dropped);
    }
    Some(report)
}

/// Observe a scroll/resize event on the Source editor viewport.
/// When the canonical revision is unchanged and visible lines are cached, does ZERO re-parsing.
pub(crate) fn observe_source_scroll(s: &mut State, doc_id: u64, pos: ScrollPos) -> Option<UpdateReport> {
    let line_px = (f32::from(s.appearance.current().editor_size) * 1.5).max(14.0);
    let doc = s.docs.iter().find(|d| d.id == doc_id)?;
    if !doc.resident() || doc.large.is_some() {
        return None;
    }
    let edit = doc.editor();
    let rev = edit.content_revision();
    let caret_line = caret_line_hint(&edit.text, edit.focus);
    let visible = visible_window_from_scroll(pos, line_px, caret_line);

    let host = s.slots.poll_mut(&INCREMENTAL_MD);
    let entry = host.docs.get_mut(&doc_id)?;
    entry.last_visible = visible;
    if entry.index.revision() != rev || entry.index.byte_len() != edit.text.len() {
        return None;
    }
    let report = entry.index.ensure_visible(&edit.text, visible, EDIT_STEP_BUDGET);
    entry.last_report = Some(report);
    if report.recomputed_lines > 0 {
        log_report("scroll_fill", report, entry.scheduler.stats().stale_dropped);
    }
    Some(report)
}

/// Bounded idle-fill step called from `app::poll`.
/// Returns `false` so background tokenization of off-screen lines does not trigger a UI re-layout.
pub(crate) fn poll_idle(s: &mut State, tx: &mut Tx) -> bool {
    let Some(active_id) = s.active_id() else { return false };
    let Some(doc) = s.docs.iter().find(|d| d.id == active_id) else { return false };
    if !doc.resident() || doc.large.is_some() || doc.editor().is_composing() {
        return false;
    }
    let rev = doc.editor().content_revision();
    let text_len = doc.editor().text.len();

    let host = s.slots.poll_mut(&INCREMENTAL_MD);
    let Some(entry) = host.docs.get_mut(&active_id) else {
        return false;
    };
    if entry.index.revision() != rev || entry.index.byte_len() != text_len || entry.index.dirty_count() == 0 {
        return false;
    }
    let visible = entry.last_visible;
    let doc = s.docs.iter().find(|d| d.id == active_id).expect("active doc");
    let report = entry.index.step_idle(&doc.editor().text, visible, IDLE_STEP_BUDGET);
    entry.last_report = Some(report);
    if report.recomputed_lines > 0 {
        log_report("idle_step", report, entry.scheduler.stats().stale_dropped);
    }
    if entry.index.dirty_count() > 0 {
        tx.wake_after(Duration::from_millis(16));
    }
    false
}

/// Attempt to apply a deferred/background stamp against the live scheduler for `doc_id`.
/// Stale stamps are rejected and logged via `app_log`.
#[allow(dead_code)]
pub(crate) fn accept_stamp(s: &mut State, stamp: RevisionStamp) -> bool {
    let host = s.slots.poll_mut(&INCREMENTAL_MD);
    let Some(entry) = host.docs.get_mut(&stamp.doc_id) else {
        app_log!(
            Level::Info,
            "incremental_md",
            "stale_dropped",
            "revision" => Value::Count(stamp.revision),
            "stale_dropped" => Value::Count(1)
        );
        return false;
    };
    let accepted = entry.scheduler.accept(stamp);
    if !accepted {
        app_log!(
            Level::Info,
            "incremental_md",
            "stale_dropped",
            "revision" => Value::Count(stamp.revision),
            "stale_dropped" => Value::Count(entry.scheduler.stats().stale_dropped)
        );
    }
    accepted
}

/// Cached per-revision Live Edit inline + code-block spans so scroll, caret movement,
/// focus changes, and window resizes reuse attribute spans without re-lexing every frame.
pub(crate) fn cached_live_spans(
    s: &State,
    key: LiveSpanKey,
    build: impl FnOnce() -> (Vec<Span>, Vec<TextDecoration>),
) -> (Vec<Span>, Vec<TextDecoration>) {
    let host = s.slots.get(&INCREMENTAL_MD);
    let mut cache = host.live_spans.borrow_mut();
    if let Some(pos) = cache.entries.iter().position(|(k, _, _)| *k == key) {
        cache.hits = cache.hits.saturating_add(1);
        let entry = cache.entries.remove(pos);
        let out = (entry.1.clone(), entry.2.clone());
        cache.entries.push(entry);
        return out;
    }
    drop(cache);
    let (spans, decorations) = build();
    let mut cache = host.live_spans.borrow_mut();
    cache.misses = cache.misses.saturating_add(1);
    cache.entries.retain(|(k, _, _)| k.doc_id != key.doc_id);
    if cache.entries.len() >= MAX_LIVE_SPAN_ENTRIES {
        cache.entries.remove(0);
    }
    cache.entries.push((key, spans.clone(), decorations.clone()));
    (spans, decorations)
}

#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn last_report(s: &State, doc_id: u64) -> Option<UpdateReport> {
    s.slots
        .get(&INCREMENTAL_MD)
        .docs
        .get(&doc_id)
        .and_then(|d| d.last_report)
}

#[cfg(test)]
pub(crate) fn live_span_cache_stats(s: &State) -> (u64, u64) {
    let c = s.slots.get(&INCREMENTAL_MD).live_spans.borrow();
    (c.hits, c.misses)
}

#[cfg(test)]
pub(crate) fn doc_dirty_count(s: &State, doc_id: u64) -> Option<usize> {
    s.slots
        .get(&INCREMENTAL_MD)
        .docs
        .get(&doc_id)
        .map(|d| d.index.dirty_count())
}
