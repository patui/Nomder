//! Privacy-safe structured diagnostics for the multi-root file tree (#224).
//!
//! Emits only bounded fixed event/outcome codes and numeric metrics to `app_log`
//! under target `"files_tree"`. Never logs paths, folder names, or file names.

use crate::app_log::{Level, Value, app_log};

pub(super) fn latency_bucket(us: u64) -> &'static str {
    match us {
        0..=999 => "lt_1ms",
        1_000..=4_999 => "1_5ms",
        5_000..=19_999 => "5_20ms",
        20_000..=99_999 => "20_100ms",
        _ => "gte_100ms",
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn log_event(
    event: &'static str,
    visible_rows: usize,
    realized_rows: usize,
    total_nodes: usize,
    invalidated_folders: usize,
    coalesced_events: u64,
    generation: u64,
    outcome: &'static str,
    latency_us: u64,
) {
    app_log!(
        Level::Info,
        "files_tree",
        event,
        "visible_rows" => Value::Count(visible_rows as u64),
        "realized_rows" => Value::Count(realized_rows as u64),
        "total_nodes" => Value::Count(total_nodes as u64),
        "invalidated_folders" => Value::Count(invalidated_folders as u64),
        "coalesced_events" => Value::Count(coalesced_events),
        "generation" => Value::Count(generation),
        "outcome" => Value::Code(outcome),
        "latency_bucket" => Value::Code(latency_bucket(latency_us))
    );
}
