//! Bounded, privacy-safe motion transition tracking and structured diagnostics (#190).
//!
//! Records transition kind, duration, reduced-motion state, outcome (started / completed /
//! interrupted / immediate), and bounded timing without storing or logging any document
//! content, file paths, URLs, or personal data. Uses zero background timers or idle ticks.

use crate::app_log::{Level, Value, app_log};
use crate::state_slots::{Slot, StateSlots};
use crate::workspace::State;

/// UI surfaces participating in Nomder's unified native motion policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(usize)]
pub(crate) enum TransitionKind {
    FilesSidebar = 0,
    OutlineSidebar = 1,
    TabSwitch = 2,
    ThemeSwitch = 3,
    OverlayToast = 4,
    OverlayModal = 5,
    OverlayPopover = 6,
}

impl TransitionKind {
    pub(crate) const COUNT: usize = 7;

    pub(crate) const fn as_code(self) -> &'static str {
        match self {
            Self::FilesSidebar => "files_sidebar",
            Self::OutlineSidebar => "outline_sidebar",
            Self::TabSwitch => "tab_switch",
            Self::ThemeSwitch => "theme_switch",
            Self::OverlayToast => "overlay_toast",
            Self::OverlayModal => "overlay_modal",
            Self::OverlayPopover => "overlay_popover",
        }
    }
}

/// Lifecycle outcome for a tracked UI transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TransitionOutcome {
    /// Reduced motion or zero-duration policy landed the state immediately.
    Immediate,
    /// Normal animated transition started.
    Started,
    /// An in-flight transition of the same kind was superseded (latest-wins).
    Interrupted,
    /// A prior transition finished after its nominal duration elapsed.
    Completed,
}

impl TransitionOutcome {
    pub(crate) const fn as_code(self) -> &'static str {
        match self {
            Self::Immediate => "immediate",
            Self::Started => "started",
            Self::Interrupted => "interrupted",
            Self::Completed => "completed",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ActiveTransition {
    started_at: f64,
    duration_ms: u64,
    generation: u64,
}

/// Bounded privacy-safe counters for UI motion diagnostics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct MotionCounters {
    pub(crate) started: u64,
    pub(crate) completed: u64,
    pub(crate) interrupted: u64,
    pub(crate) immediate: u64,
    pub(crate) generation: u64,
}

/// Fixed-capacity transition tracker stored in `StateSlots`.
///
/// Never schedules timers, wakeups, or idle redraws; prior transitions are settled lazily
/// when superseded or explicitly queried.
#[derive(Clone, Debug, Default)]
pub(crate) struct MotionTracker {
    active: [Option<ActiveTransition>; TransitionKind::COUNT],
    counters: MotionCounters,
}

impl MotionTracker {
    pub(crate) fn counters(&self) -> MotionCounters {
        self.counters
    }

    /// Returns whether any tracked transition is still within its nominal duration at `now`.
    pub(crate) fn has_active(&self, now: f64) -> bool {
        if !now.is_finite() {
            return false;
        }
        self.active.iter().any(|slot| {
            slot.is_some_and(|t| elapsed_ms(t.started_at, now) < t.duration_ms)
        })
    }

    /// Finalizes any transitions whose nominal duration has elapsed by `now`, returning how
    /// many completed. Purely on-demand; never called from an idle loop.
    pub(crate) fn settle_elapsed(&mut self, now: f64) -> usize {
        if !now.is_finite() {
            return 0;
        }
        let mut settled = 0usize;
        for (idx, slot) in self.active.iter_mut().enumerate() {
            if let Some(prev) = *slot {
                let elapsed = elapsed_ms(prev.started_at, now);
                if elapsed >= prev.duration_ms {
                    *slot = None;
                    self.counters.completed = self.counters.completed.saturating_add(1);
                    settled += 1;
                    if let Some(kind) = kind_from_index(idx) {
                        app_log!(
                            Level::Info,
                            "motion",
                            "transition",
                            "kind" => Value::Code(kind.as_code()),
                            "outcome" => Value::Code(TransitionOutcome::Completed.as_code()),
                            "duration_ms" => Value::Count(prev.duration_ms),
                            "elapsed_ms" => Value::Count(elapsed),
                            "reduced_motion" => Value::Flag(false),
                            "generation" => Value::Count(prev.generation)
                        );
                    }
                }
            }
        }
        settled
    }

    /// Records the start of a new transition for `kind` (latest-wins).
    ///
    /// If a previous transition of the same `kind` is still within its nominal duration,
    /// it is marked `interrupted` before recording the new one.
    pub(crate) fn begin(
        &mut self,
        kind: TransitionKind,
        duration_ms: u64,
        reduced_motion: bool,
        now: f64,
    ) -> TransitionOutcome {
        let now = if now.is_finite() { now } else { 0.0 };
        let idx = kind as usize;
        if let Some(prev) = self.active[idx].take() {
            let elapsed = elapsed_ms(prev.started_at, now);
            let prior_outcome = if elapsed < prev.duration_ms {
                self.counters.interrupted = self.counters.interrupted.saturating_add(1);
                TransitionOutcome::Interrupted
            } else {
                self.counters.completed = self.counters.completed.saturating_add(1);
                TransitionOutcome::Completed
            };
            app_log!(
                Level::Info,
                "motion",
                "transition",
                "kind" => Value::Code(kind.as_code()),
                "outcome" => Value::Code(prior_outcome.as_code()),
                "duration_ms" => Value::Count(prev.duration_ms),
                "elapsed_ms" => Value::Count(elapsed),
                "reduced_motion" => Value::Flag(false),
                "generation" => Value::Count(prev.generation)
            );
        }

        self.counters.generation = self.counters.generation.saturating_add(1);
        let generation = self.counters.generation;

        if reduced_motion || duration_ms == 0 {
            self.counters.immediate = self.counters.immediate.saturating_add(1);
            app_log!(
                Level::Info,
                "motion",
                "transition",
                "kind" => Value::Code(kind.as_code()),
                "outcome" => Value::Code(TransitionOutcome::Immediate.as_code()),
                "duration_ms" => Value::Count(0),
                "reduced_motion" => Value::Flag(reduced_motion),
                "generation" => Value::Count(generation)
            );
            TransitionOutcome::Immediate
        } else {
            self.active[idx] = Some(ActiveTransition {
                started_at: now,
                duration_ms,
                generation,
            });
            self.counters.started = self.counters.started.saturating_add(1);
            app_log!(
                Level::Info,
                "motion",
                "transition",
                "kind" => Value::Code(kind.as_code()),
                "outcome" => Value::Code(TransitionOutcome::Started.as_code()),
                "duration_ms" => Value::Count(duration_ms),
                "reduced_motion" => Value::Flag(false),
                "generation" => Value::Count(generation)
            );
            TransitionOutcome::Started
        }
    }
}

fn elapsed_ms(started_at: f64, now: f64) -> u64 {
    if !started_at.is_finite() || !now.is_finite() || now <= started_at {
        return 0;
    }
    ((now - started_at) * 1000.0).round() as u64
}

const fn kind_from_index(idx: usize) -> Option<TransitionKind> {
    match idx {
        0 => Some(TransitionKind::FilesSidebar),
        1 => Some(TransitionKind::OutlineSidebar),
        2 => Some(TransitionKind::TabSwitch),
        3 => Some(TransitionKind::ThemeSwitch),
        4 => Some(TransitionKind::OverlayToast),
        5 => Some(TransitionKind::OverlayModal),
        6 => Some(TransitionKind::OverlayPopover),
        _ => None,
    }
}

/// Untracked mutable slot so recording diagnostics never dirties view revision or causes
/// extra `view()` commits.
static MOTION: Slot<MotionTracker> = Slot::new_untracked_mut();

pub(crate) fn register_slots(slots: &mut StateSlots) {
    slots.register(&MOTION, MotionTracker::default());
}

impl State {
    pub(crate) fn motion_tracker(&self) -> &MotionTracker {
        self.slots.get(&MOTION)
    }

    pub(crate) fn motion_tracker_mut(&mut self) -> &mut MotionTracker {
        self.slots.poll_mut(&MOTION)
    }
}
