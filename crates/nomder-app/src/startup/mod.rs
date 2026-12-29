//! Staged native Rune startup state machine (#176).
//!
//! Separates startup into explicit stages so the very first displayed frame shows
//! real interactive content (never a blank splash) while nonessential background
//! work runs in bounded post-first-frame ticks:
//!
//! - **Stage 0 (Pre-first-frame, minimal & synchronous)**: essential settings,
//!   theme, dirty-draft recovery, and active tab hydration.
//! - **Stage 1 (First useful interactive frame)**: `view()` renders real active
//!   document content; marks `first_frame_seen`.
//! - **Stage 2 (Deferred hydration, bounded per-tick)**: starts `FileWatch`
//!   off-blocking, unlocks folder-tree expansion restore, coordinates inactive
//!   restored tabs with #179 Active/Hot/Parked residency (without eager full disk
//!   reads), and warms up the #201 Quick Open path index.
//! - **Stage 3 (Interactive ready)**: all deferred startup work finished; zero
//!   idle polling overhead.
//!
//! Early user interactions (typing, scrolling, switching to a pending tab,
//! resizing, or closing/saving before Stage 3) are never lost: switching to a
//! pending tab promotes and hydrates it immediately on demand, and closing
//! flushes all session tabs and dirty drafts cleanly.

pub(crate) mod gpu_policy;
#[cfg(test)]
mod tests;

use crate::{
    app_log::{Level, Value, app_log},
    state_slots::{Slot, StateSlots},
    workspace::State,
};
use gpu_policy::{GpuPolicy, HandoverOutcome};
use rune::Tx;
use std::{
    cell::Cell,
    collections::VecDeque,
    time::{Duration, Instant},
};

/// Maximum inactive restored tabs coordinated per deferred startup tick.
const DEFERRED_TABS_PER_TICK: usize = 8;

/// Explicit lifecycle stages of Nomder's staged native Rune startup.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum StartupStage {
    Stage0PreFirstFrame,
    Stage1FirstFrameRendered,
    Stage2DeferredHydration,
    Stage3InteractiveReady,
}

impl StartupStage {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::Stage0PreFirstFrame => "stage0_pre_first_frame",
            Self::Stage1FirstFrameRendered => "stage1_first_frame",
            Self::Stage2DeferredHydration => "stage2_deferred_hydration",
            Self::Stage3InteractiveReady => "stage3_interactive_ready",
        }
    }
}

/// Per-window staged startup state stored in `StateSlots` (zero fields added to `State`).
pub(crate) struct StartupTracker {
    launched_at: Instant,
    stage: StartupStage,
    first_frame_seen: Cell<bool>,
    first_frame_at: Option<Instant>,
    first_input_at: Option<Instant>,
    active_doc_ready_at: Option<Instant>,
    deferred_started_at: Option<Instant>,
    deferred_done_at: Option<Instant>,
    policy: GpuPolicy,
    handover_outcome: HandoverOutcome,
    pending_wake: Option<rune::Waker>,
    deferred_file_watch_pending: bool,
    deferred_search_warmup_pending: bool,
    deferred_tabs_pending: VecDeque<u64>,
    total_restored_tabs: usize,
    promoted_on_demand_count: u64,
    deferred_ticks: u64,
    search_warmed: bool,
    file_watch_started: bool,
}

impl Default for StartupTracker {
    /// Default `State::default()` starts in `Stage3InteractiveReady` so unit tests
    /// that construct `State::default()` directly keep existing immediate behavior.
    /// Real launches (`app::init`) and staged startup tests call `startup_begin_launch`.
    fn default() -> Self {
        let policy = GpuPolicy::current();
        Self {
            launched_at: Instant::now(),
            stage: StartupStage::Stage3InteractiveReady,
            first_frame_seen: Cell::new(true),
            first_frame_at: None,
            first_input_at: None,
            active_doc_ready_at: None,
            deferred_started_at: None,
            deferred_done_at: None,
            handover_outcome: policy.initial_handover_outcome(),
            policy,
            pending_wake: None,
            deferred_file_watch_pending: false,
            deferred_search_warmup_pending: false,
            deferred_tabs_pending: VecDeque::new(),
            total_restored_tabs: 0,
            promoted_on_demand_count: 0,
            deferred_ticks: 0,
            search_warmed: false,
            file_watch_started: false,
        }
    }
}

impl StartupTracker {
    pub(crate) fn stage(&self) -> StartupStage {
        self.stage
    }

    #[allow(dead_code)]
    pub(crate) fn policy(&self) -> GpuPolicy {
        self.policy
    }

    pub(crate) fn handover_outcome(&self) -> HandoverOutcome {
        self.handover_outcome
    }

    pub(crate) fn pending_deferred_tabs(&self) -> usize {
        self.deferred_tabs_pending.len()
    }

    pub(crate) fn promoted_on_demand_count(&self) -> u64 {
        self.promoted_on_demand_count
    }

    pub(crate) fn deferred_ticks(&self) -> u64 {
        self.deferred_ticks
    }

    pub(crate) fn search_warmed(&self) -> bool {
        self.search_warmed
    }

    pub(crate) fn first_frame_recorded(&self) -> bool {
        self.first_frame_at.is_some()
    }

    pub(crate) fn first_input_recorded(&self) -> bool {
        self.first_input_at.is_some()
    }

    pub(crate) fn active_doc_ready_recorded(&self) -> bool {
        self.active_doc_ready_at.is_some()
    }

    fn elapsed_ms(&self) -> u64 {
        self.launched_at.elapsed().as_millis().min(u64::MAX as u128) as u64
    }
}

static STARTUP: Slot<StartupTracker> = Slot::new_untracked_mut();

pub(crate) fn register_slots(slots: &mut StateSlots) {
    slots.register(&STARTUP, StartupTracker::default());
}

impl State {
    pub(crate) fn startup_state(&self) -> &StartupTracker {
        self.slots.peek(&STARTUP)
    }

    fn startup_mut(&mut self) -> &mut StartupTracker {
        self.slots.poll_mut(&STARTUP)
    }

    /// Enter Stage 0 (pre-first-frame) at application launch.
    pub(crate) fn startup_begin_launch(&mut self, policy: GpuPolicy) {
        let now = Instant::now();
        let outcome = policy.initial_handover_outcome();
        {
            let st = self.startup_mut();
            st.launched_at = now;
            st.stage = StartupStage::Stage0PreFirstFrame;
            st.first_frame_seen.set(false);
            st.first_frame_at = None;
            st.first_input_at = None;
            st.active_doc_ready_at = None;
            st.deferred_started_at = None;
            st.deferred_done_at = None;
            st.policy = policy;
            st.handover_outcome = outcome;
            st.pending_wake = None;
            st.deferred_file_watch_pending = false;
            st.deferred_search_warmup_pending = false;
            st.deferred_tabs_pending.clear();
            st.total_restored_tabs = 0;
            st.promoted_on_demand_count = 0;
            st.deferred_ticks = 0;
            st.search_warmed = false;
            st.file_watch_started = false;
        }
        app_log!(
            Level::Info,
            "startup",
            "launch",
            "stage" => Value::Code(StartupStage::Stage0PreFirstFrame.code()),
            "target" => Value::Code(policy.target.code())
        );
        app_log!(
            Level::Info,
            "startup",
            "gpu_policy",
            "policy" => Value::Code(policy.policy_code()),
            "cpu_first" => Value::Code(policy.cpu_first_code()),
            "resize_sync" => Value::Code(policy.resize_sync_code()),
            "arm64_safe_fallback" => Value::Flag(policy.arm64_safe_fallback),
            "handover_outcome" => Value::Code(outcome.code())
        );
    }

    /// Complete Stage 0 once essential settings, drafts, and active tab are ready.
    /// Inactive restored tabs stay parked/dormant and are queued for bounded
    /// post-first-frame coordination rather than eager disk reads.
    pub(crate) fn startup_mark_active_doc_ready(&mut self) {
        let active_id = self.active_id();
        let total_tabs = self.docs.len();
        let resident_tabs = self.docs.iter().filter(|d| d.resident()).count();
        let parked_tabs = total_tabs.saturating_sub(resident_tabs);
        let has_active = self.active_doc().is_some();
        let pending_ids: VecDeque<u64> = self
            .docs
            .iter()
            .filter(|d| Some(d.id) != active_id && !d.resident())
            .map(|d| d.id)
            .collect();
        let pending_count = pending_ids.len();

        let duration_ms = {
            let st = self.startup_mut();
            st.active_doc_ready_at = Some(Instant::now());
            st.deferred_tabs_pending = pending_ids;
            st.total_restored_tabs = total_tabs;
            st.deferred_file_watch_pending = true;
            st.deferred_search_warmup_pending = true;
            st.elapsed_ms()
        };

        app_log!(
            Level::Info,
            "startup",
            "active_doc_ready",
            "duration_ms" => Value::Count(duration_ms),
            "stage" => Value::Code(self.startup_state().stage.code()),
            "tabs" => Value::Count(total_tabs as u64),
            "resident_tabs" => Value::Count(resident_tabs as u64),
            "parked_tabs" => Value::Count(parked_tabs as u64),
            "deferred_tabs" => Value::Count(pending_count as u64),
            "has_active" => Value::Flag(has_active)
        );
    }

    /// Called from `app::setup`: saves the waker so `FileWatch` starts in Stage 2
    /// after the first frame renders, and triggers a wake so Stage 1/2 runs promptly.
    pub(crate) fn startup_on_setup(&mut self, wake: rune::Waker) {
        if self.startup_state().stage == StartupStage::Stage0PreFirstFrame {
            let st = self.startup_mut();
            st.pending_wake = Some(wake.clone());
            wake();
        } else {
            #[cfg(not(test))]
            self.start_file_watch(wake);
            #[cfg(test)]
            let _ = wake;
        }
    }

    /// Called from `ui::view`: notes that the first useful interactive frame has been built.
    pub(crate) fn startup_note_first_frame(&self) {
        let st = self.startup_state();
        if !st.first_frame_seen.get() {
            st.first_frame_seen.set(true);
        }
    }

    /// Whether post-first-frame deferred background work (such as folder-tree
    /// expansion restore) is allowed to run.
    pub(crate) fn startup_allows_deferred_work(&self) -> bool {
        self.startup_state().stage != StartupStage::Stage0PreFirstFrame
    }

    /// Record the first accepted user interaction (keyboard, tab switch, command, etc.).
    /// Logs only bounded metadata (never key payloads, paths, or document text).
    pub(crate) fn startup_note_first_input(&mut self, trigger: &'static str) {
        let (should_log, duration_ms, stage_code) = {
            let st = self.startup_mut();
            if st.first_input_at.is_some() {
                (false, 0, st.stage.code())
            } else {
                st.first_input_at = Some(Instant::now());
                (true, st.elapsed_ms(), st.stage.code())
            }
        };
        if should_log {
            app_log!(
                Level::Info,
                "startup",
                "first_input",
                "duration_ms" => Value::Count(duration_ms),
                "stage" => Value::Code(stage_code),
                "trigger" => Value::Code(trigger)
            );
        }
    }

    /// Promote a tab that the user switched to before deferred startup finished.
    /// Removes it from the deferred queue; `activate_tab` immediately hydrates it.
    pub(crate) fn startup_promote_tab(&mut self, id: u64) {
        let promoted = {
            let st = self.startup_mut();
            if let Some(pos) = st.deferred_tabs_pending.iter().position(|&pending| pending == id) {
                st.deferred_tabs_pending.remove(pos);
                st.promoted_on_demand_count = st.promoted_on_demand_count.saturating_add(1);
                Some((
                    st.stage.code(),
                    st.deferred_tabs_pending.len() as u64,
                    st.promoted_on_demand_count,
                ))
            } else {
                None
            }
        };
        if let Some((stage_code, remaining, total)) = promoted {
            app_log!(
                Level::Info,
                "startup",
                "tab_promoted",
                "stage" => Value::Code(stage_code),
                "pending_remaining" => Value::Count(remaining),
                "promoted_total" => Value::Count(total)
            );
        }
    }

    /// Record a GPU handover outcome (e.g. completed GPU handover or CPU fallback
    /// after GPU initialization failure).
    #[allow(dead_code)]
    pub(crate) fn startup_record_handover(&mut self, outcome: HandoverOutcome, reason: &'static str) {
        let (duration_ms, policy_code) = {
            let st = self.startup_mut();
            st.handover_outcome = outcome;
            (st.elapsed_ms(), st.policy.policy_code())
        };
        app_log!(
            Level::Info,
            "startup",
            "handover",
            "duration_ms" => Value::Count(duration_ms),
            "policy" => Value::Code(policy_code),
            "outcome" => Value::Code(outcome.code()),
            "reason" => Value::Code(reason)
        );
    }

    /// Called from `finish_window` before session persistence: logs clean startup
    /// shutdown metadata without dropping any pending/parked tabs or dirty drafts.
    pub(crate) fn startup_on_shutdown(&mut self) {
        let tabs = self.docs.len() as u64;
        let dirty_tabs = self.docs.iter().filter(|d| d.dirty()).count() as u64;
        let (stage_code, completed, pending_tabs, duration_ms) = {
            let st = self.startup_mut();
            let completed = st.stage == StartupStage::Stage3InteractiveReady;
            let pending = st.deferred_tabs_pending.len() as u64;
            st.pending_wake = None;
            (st.stage.code(), completed, pending, st.elapsed_ms())
        };
        if !completed {
            app_log!(
                Level::Info,
                "startup",
                "shutdown_during_startup",
                "duration_ms" => Value::Count(duration_ms),
                "stage" => Value::Code(stage_code),
                "pending_tabs" => Value::Count(pending_tabs),
                "tabs" => Value::Count(tabs),
                "dirty_tabs" => Value::Count(dirty_tabs)
            );
        }
    }

    /// Bounded per-tick startup state machine called from `app::poll`.
    /// Runs at most one bounded deferred step per tick and schedules ZERO wakes
    /// once `Stage3InteractiveReady` is reached.
    pub(crate) fn poll_startup(&mut self, tx: &mut Tx) -> bool {
        let stage = self.startup_state().stage;
        if stage == StartupStage::Stage3InteractiveReady {
            return false;
        }

        if stage == StartupStage::Stage0PreFirstFrame {
            if !self.startup_state().first_frame_seen.get() {
                return false;
            }
            let total_tabs = self.docs.len() as u64;
            let resident_tabs = self.docs.iter().filter(|d| d.resident()).count() as u64;
            let parked_tabs = total_tabs.saturating_sub(resident_tabs);
            let (first_frame_ms, pending_tabs) = {
                let st = self.startup_mut();
                let now = Instant::now();
                st.first_frame_at = Some(now);
                st.stage = StartupStage::Stage1FirstFrameRendered;
                let ms = st.elapsed_ms();
                st.deferred_started_at = Some(now);
                st.stage = StartupStage::Stage2DeferredHydration;
                (ms, st.deferred_tabs_pending.len() as u64)
            };
            app_log!(
                Level::Info,
                "startup",
                "first_frame",
                "duration_ms" => Value::Count(first_frame_ms),
                "stage" => Value::Code(StartupStage::Stage1FirstFrameRendered.code()),
                "tabs" => Value::Count(total_tabs),
                "resident_tabs" => Value::Count(resident_tabs),
                "parked_tabs" => Value::Count(parked_tabs)
            );
            app_log!(
                Level::Info,
                "startup",
                "deferred_stage_start",
                "duration_ms" => Value::Count(first_frame_ms),
                "stage" => Value::Code(StartupStage::Stage2DeferredHydration.code()),
                "pending_tabs" => Value::Count(pending_tabs)
            );
            tx.wake_after(Duration::ZERO);
            return true;
        }

        // Stage 2: run at most one bounded deferred step per tick.
        self.startup_mut().deferred_ticks = self.startup_state().deferred_ticks.saturating_add(1);

        // Step A: start deferred file watcher off the pre-first-frame path.
        if self.startup_state().deferred_file_watch_pending {
            let wake = {
                let st = self.startup_mut();
                st.deferred_file_watch_pending = false;
                st.file_watch_started = true;
                st.pending_wake.take()
            };
            if let Some(wake) = wake {
                #[cfg(not(test))]
                self.start_file_watch(wake);
                #[cfg(test)]
                let _ = wake;
                if let Some(watch) = &self.file_watch
                    && let Some(dirs) = self.folders.take_watched_dirs_if_changed()
                {
                    watch.set_dirs(dirs);
                }
            }
            tx.wake_after(Duration::ZERO);
            return true;
        }

        // Step B: coordinate a bounded batch of inactive restored tabs with #179
        // residency (keeping excess background tabs parked without eager disk reads).
        if !self.startup_state().deferred_tabs_pending.is_empty() {
            let mut batch = Vec::with_capacity(DEFERRED_TABS_PER_TICK);
            {
                let st = self.startup_mut();
                for _ in 0..DEFERRED_TABS_PER_TICK {
                    if let Some(id) = st.deferred_tabs_pending.pop_front() {
                        batch.push(id);
                    } else {
                        break;
                    }
                }
            }
            // Enforce view modes on any restored tabs that still exist without
            // eagerly reading parked tab payloads from disk.
            let _ = batch;
            self.enforce_view_modes_if_needed();
            tx.wake_after(Duration::ZERO);
            return true;
        }

        // Step C: warm up Quick Open (#201) path index once workspace roots exist.
        if self.startup_state().deferred_search_warmup_pending {
            self.startup_mut().deferred_search_warmup_pending = false;
            let warmed = self.warm_search_index_if_roots();
            self.startup_mut().search_warmed = warmed;
            tx.wake_after(Duration::ZERO);
            return true;
        }

        // Step D: finish Stage 2 -> Stage 3 (zero further idle wakes).
        let total_tabs = self.docs.len() as u64;
        let resident_tabs = self.docs.iter().filter(|d| d.resident()).count() as u64;
        let parked_tabs = total_tabs.saturating_sub(resident_tabs);
        let (done_ms, ticks, promoted, policy_code, outcome_code) = {
            let st = self.startup_mut();
            st.deferred_done_at = Some(Instant::now());
            st.stage = StartupStage::Stage3InteractiveReady;
            (
                st.elapsed_ms(),
                st.deferred_ticks,
                st.promoted_on_demand_count,
                st.policy.policy_code(),
                st.handover_outcome.code(),
            )
        };
        app_log!(
            Level::Info,
            "startup",
            "deferred_stage_done",
            "duration_ms" => Value::Count(done_ms),
            "stage" => Value::Code(StartupStage::Stage3InteractiveReady.code()),
            "deferred_ticks" => Value::Count(ticks),
            "promoted_on_demand" => Value::Count(promoted),
            "tabs" => Value::Count(total_tabs),
            "resident_tabs" => Value::Count(resident_tabs),
            "parked_tabs" => Value::Count(parked_tabs)
        );
        app_log!(
            Level::Info,
            "startup",
            "handover",
            "duration_ms" => Value::Count(done_ms),
            "policy" => Value::Code(policy_code),
            "outcome" => Value::Code(outcome_code),
            "reason" => Value::Code("startup_complete")
        );
        false
    }
}
