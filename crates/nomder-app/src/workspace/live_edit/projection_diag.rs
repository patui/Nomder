//! Bounded, local, content-free diagnostics for the Live Edit Document
//! Projection Layer (Issue #6 Framework 2: semantic structure decoupled from
//! viewport dimensions and transient layout passes).
//! Uses the unified app_log queue and static Value schema — never logs
//! document text, paths, URLs, clipboard/IME payloads, or user input.
use crate::app_log::{self, Level, Value as V};
use nomder_core::live_edit::Projection;
use std::time::Instant;

fn count(x: usize) -> V {
    V::Count(x as u64)
}

fn micros(started: Instant) -> u64 {
    started.elapsed().as_micros().min(u64::MAX as u128) as u64
}

pub(crate) fn projection_update(
    strategy: &'static str,
    source_rev: u64,
    view: &Projection,
    started: Instant,
) {
    app_log::log(
        Level::Info,
        "live_projection",
        "projection_update",
        &[
            ("strategy", V::Code(strategy)),
            ("source_rev", V::Count(source_rev)),
            ("lines", count(view.lines.len())),
            ("tables", count(view.tables.len())),
            ("images", count(view.images.len())),
            ("math", count(view.math_objects.len())),
            ("diagrams", count(view.diagram_objects.len())),
            ("raw_blocks", count(view.raw_blocks.len())),
            ("elapsed_us", V::Count(micros(started))),
        ],
    );
}

pub(crate) fn resize_reflow(
    width_px: u64,
    scale_milli: u64,
    lines: usize,
    clamped_rows: usize,
    hidden_markers: usize,
    retained_present: bool,
) {
    app_log::log(
        Level::Info,
        "live_projection",
        "resize_reflow",
        &[
            ("reason", V::Code("viewport_resize")),
            ("width_px", V::Count(width_px)),
            ("scale_milli", V::Count(scale_milli)),
            ("lines", count(lines)),
            ("clamped_rows", count(clamped_rows)),
            ("hidden_markers", count(hidden_markers)),
            ("retained_present", V::Flag(retained_present)),
            ("semantic_preserved", V::Flag(true)),
        ],
    );
}

pub(crate) fn rows_certified(
    width_px: u64,
    lines: usize,
    placed: usize,
    clamped_rows: usize,
    hidden_markers: usize,
    started: Instant,
) {
    app_log::log(
        Level::Info,
        "live_projection",
        "rows_certified",
        &[
            ("outcome", V::Code("certified")),
            ("width_px", V::Count(width_px)),
            ("lines", count(lines)),
            ("placed", count(placed)),
            ("clamped_rows", count(clamped_rows)),
            ("hidden_markers", count(hidden_markers)),
            ("semantic_preserved", V::Flag(true)),
            ("elapsed_us", V::Count(micros(started))),
        ],
    );
}

pub(crate) fn rows_deferred(
    reason: &'static str,
    width_px: u64,
    lines: usize,
    started: Instant,
) {
    let level = match reason {
        "stale_ticket" | "stale_viewport" | "sliver_width" => Level::Info,
        _ => Level::Warn,
    };
    app_log::log(
        level,
        "live_projection",
        "rows_deferred",
        &[
            ("outcome", V::Code("deferred")),
            ("reason", V::Code(reason)),
            ("width_px", V::Count(width_px)),
            ("lines", count(lines)),
            ("semantic_preserved", V::Flag(true)),
            ("elapsed_us", V::Count(micros(started))),
        ],
    );
}
