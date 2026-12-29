//! Idle polling cadence for `app::poll` (#203).
//!
//! Adapts OpenCode's tick-cadence ideas (narrow structural stamps, idle gates,
//! coarse/second clock) to Nomder without importing that crate:
//! - [`QuietStamp`] captures content-free structural activity.
//! - Non-urgent maintenance is skipped while the stamp is unchanged and the
//!   quiet interval has not elapsed (unless a second boundary forces a full pass).
//! - Autosave, recovery, file watching, #176 deferred startup, and the first
//!   accepted input are never delayed by the gate.
//!
//! ## Heap reclaim (explicitly unverified)
//! Pinned Rune exposes AnimRate, App::on_placement, and the Linux glibc
//! App::trim_c_heap_at_rest opt-in. This change keeps Rune's existing defaults;
//! no additional opt-in is enabled without per-platform measurements.
//! Windows `HeapCompact` / `HeapOptimizeResources`, Linux mimalloc tuning, and
//! macOS drawable caps are **not** implemented here and must not be claimed from
//! Linux-only evidence. Optional Linux `RssAnon` is read only for privacy-safe
//! diagnostics when available.

use std::time::{Duration, Instant};

use crate::app_log::{app_log, Level, Value};
use crate::state_slots::{CoarseClock, Slot};
use crate::workspace::{Mode, State};

/// Quiet frames re-check non-urgent maintenance at this cadence (OpenCode Quiet ≈ 80 ms).
pub(crate) const QUIET_FULL_INTERVAL: Duration = Duration::from_millis(80);

/// How often to emit a privacy-safe poll cadence summary while skipping.
const LOG_EVERY_SKIPS: u64 = 120;

static POLL_CADENCE: Slot<PollCadence> = Slot::new_untracked_mut();

/// Content-free structural snapshot. Never hashes document text, paths, or input.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct QuietStamp {
    pub docs_len: u32,
    pub active_id: u64,
    pub mode: u8,
    pub find_open: bool,
    pub query_len: u32,
    pub continuous: bool,
    pub settings_open: bool,
    pub history_open: bool,
    pub viewing_image: bool,
    pub pending_reload: bool,
    pub autosave_armed: bool,
    pub large_worker: bool,
    pub find_worker: bool,
    pub preview_pending: bool,
    pub startup_blocking: bool,
    pub folder_busy: bool,
    pub localizing: bool,
    pub overlay_timer: bool,
    pub session_reveal: bool,
}

impl QuietStamp {
    pub(crate) fn capture(s: &State) -> Self {
        let active = s.active_doc();
        let mode = active.map(|d| mode_code(d.mode)).unwrap_or(0);
        let mut pending_reload = false;
        let mut autosave_armed = false;
        let mut large_worker = false;
        let mut find_worker = false;
        let mut preview_pending = false;
        for d in &s.docs {
            pending_reload |= d.reading_position.pending_reload.is_some();
            autosave_armed |= d.autosave_due.is_some();
            if let Some(r) = d.large.as_ref() {
                large_worker |= r.worker.is_some();
                find_worker |= r.find.is_some();
            }
            preview_pending |= d.stale_preview();
        }
        let folder_busy = s.folders.scan_busy();
        let localizing = s.remote_images.borrow().localizing.is_some();
        let overlay_timer = crate::ui::typography::indicator_visible(s)
            || s.code_copy().copied_active()
            || !s.toasts().is_idle();
        Self {
            docs_len: s.docs.len() as u32,
            active_id: s.active_id().unwrap_or(0),
            mode,
            find_open: s.find_open,
            query_len: s.query.text.len() as u32,
            continuous: s.continuous_preview,
            settings_open: s.settings.is_open(),
            history_open: s.history.workbench.open(),
            viewing_image: s.viewing_image.is_some(),
            pending_reload,
            autosave_armed,
            large_worker,
            find_worker,
            preview_pending,
            startup_blocking: !s.startup_allows_deferred_work(),
            folder_busy,
            localizing,
            overlay_timer,
            session_reveal: s.docs.iter().any(|d| d.session_caret.is_some()),
        }
    }

    /// Systems that must not wait for the quiet interval.
    pub(crate) fn urgent(&self) -> bool {
        self.pending_reload
            || self.autosave_armed
            || self.large_worker
            || self.find_worker
            || self.preview_pending
            || self.startup_blocking
            || self.folder_busy
            || self.localizing
            || self.overlay_timer
            || self.find_open
            || self.viewing_image
            || self.session_reveal
    }

    pub(crate) fn wake_reason(&self, stamp_changed: bool, second_tick: bool) -> WakeReason {
        if self.startup_blocking {
            WakeReason::Startup
        } else if self.pending_reload {
            WakeReason::Recovery
        } else if self.autosave_armed {
            WakeReason::Autosave
        } else if self.large_worker || self.find_worker {
            WakeReason::Index
        } else if self.find_open {
            WakeReason::Find
        } else if self.folder_busy {
            WakeReason::Folders
        } else if self.localizing || self.viewing_image {
            WakeReason::Media
        } else if self.overlay_timer {
            WakeReason::Overlay
        } else if stamp_changed {
            WakeReason::Stamp
        } else if second_tick {
            WakeReason::Second
        } else {
            WakeReason::Quiet
        }
    }
}

fn mode_code(mode: Mode) -> u8 {
    match mode {
        Mode::Live => 1,
        Mode::Editor => 2,
        Mode::Split => 3,
        Mode::Preview => 4,
    }
}

/// Why a full maintenance poll ran (or why it stayed quiet).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum WakeReason {
    #[default]
    Quiet,
    Stamp,
    Second,
    Startup,
    Recovery,
    Autosave,
    Index,
    Find,
    Folders,
    Media,
    Overlay,
}

impl WakeReason {
    pub(crate) const fn code(self) -> &'static str {
        match self {
            Self::Quiet => "quiet",
            Self::Stamp => "stamp",
            Self::Second => "second",
            Self::Startup => "startup",
            Self::Recovery => "recovery",
            Self::Autosave => "autosave",
            Self::Index => "index",
            Self::Find => "find",
            Self::Folders => "folders",
            Self::Media => "media",
            Self::Overlay => "overlay",
        }
    }
}

/// Per-window cadence bookkeeping kept in [`StateSlots`].
#[derive(Debug, Default)]
pub(crate) struct PollCadence {
    last_stamp: QuietStamp,
    last_full: Option<Instant>,
    coarse: CoarseClock,
    skip_count: u64,
    full_count: u64,
    last_wake: WakeReason,
    skips_since_log: u64,
}

impl PollCadence {
    pub(crate) fn skip_count(&self) -> u64 {
        self.skip_count
    }

    pub(crate) fn full_count(&self) -> u64 {
        self.full_count
    }

    pub(crate) fn last_wake(&self) -> WakeReason {
        self.last_wake
    }
}

/// Decision for one `app::poll` invocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PollPlan {
    /// Run non-urgent docs scans, empty overlay polls, and remote image trim.
    pub run_maintenance: bool,
    pub wake: WakeReason,
    pub stamp: QuietStamp,
}

/// Pure decision used by tests and `begin_poll`.
pub(crate) fn decide(
    cadence: &PollCadence,
    stamp: QuietStamp,
    now: Instant,
    now_ms: i64,
) -> PollPlan {
    let stamp_changed = stamp != cadence.last_stamp;
    let mut coarse = cadence.coarse;
    let second_tick = coarse.refresh(now_ms);
    let urgent = stamp.urgent();
    let initial = cadence.last_full.is_none();
    let quiet_elapsed = initial
        || cadence
            .last_full
            .is_some_and(|t| now.saturating_duration_since(t) >= QUIET_FULL_INTERVAL);
    let run_maintenance = urgent || stamp_changed || second_tick || quiet_elapsed;
    let wake = if !run_maintenance {
        WakeReason::Quiet
    } else if initial {
        // First armed full poll — treat as a stamp/arm event, not a 1 Hz tick.
        WakeReason::Stamp
    } else {
        stamp.wake_reason(stamp_changed, second_tick)
    };
    PollPlan {
        run_maintenance,
        wake,
        stamp,
    }
}

pub(crate) fn register_slots(slots: &mut crate::state_slots::StateSlots) {
    slots.register(&POLL_CADENCE, PollCadence::default());
}

impl State {
    /// Capture the stamp and decide whether this tick runs non-urgent maintenance.
    pub(crate) fn begin_poll_cadence(&mut self, now: Instant) -> PollPlan {
        let stamp = QuietStamp::capture(self);
        let now_ms = crate::state_slots::wall_now_ms();
        let plan = {
            let cadence = self.slots.peek(&POLL_CADENCE);
            decide(cadence, stamp, now, now_ms)
        };
        let cadence = self.slots.poll_mut(&POLL_CADENCE);
        cadence.coarse.refresh(now_ms);
        if plan.run_maintenance {
            cadence.last_stamp = plan.stamp;
            cadence.last_full = Some(now);
            cadence.full_count = cadence.full_count.saturating_add(1);
            cadence.last_wake = plan.wake;
            cadence.skips_since_log = 0;
        } else {
            cadence.skip_count = cadence.skip_count.saturating_add(1);
            cadence.last_wake = WakeReason::Quiet;
            cadence.skips_since_log = cadence.skips_since_log.saturating_add(1);
            if cadence.skips_since_log >= LOG_EVERY_SKIPS {
                cadence.skips_since_log = 0;
                let skips = cadence.skip_count;
                let fulls = cadence.full_count;
                let rss = linux_rss_anon_kb();
                app_log!(
                    Level::Info,
                    "runtime",
                    "poll_cadence",
                    "skipped" => Value::Count(skips),
                    "full" => Value::Count(fulls),
                    "wake" => Value::Code(WakeReason::Quiet.code()),
                    "rss_anon_kb" => Value::Count(rss.unwrap_or(0)),
                    "rss_available" => Value::Flag(rss.is_some()),
                    "reclaim" => Value::Code("rune_default_unverified")
                );
            }
        }
        plan
    }

    pub(crate) fn poll_cadence_snapshot(&self) -> (u64, u64, WakeReason) {
        let c = self.slots.peek(&POLL_CADENCE);
        (c.skip_count(), c.full_count(), c.last_wake())
    }
}

/// Linux-only optional `RssAnon` (kB). Other platforms return `None` — do not invent values.
pub(crate) fn linux_rss_anon_kb() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        for line in status.lines() {
            let Some(rest) = line.strip_prefix("RssAnon:") else {
                continue;
            };
            let kb = rest.split_whitespace().next()?.parse::<u64>().ok()?;
            return Some(kb);
        }
        None
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

#[cfg(test)]
#[path = "poll_cadence_tests.rs"]
mod tests;
