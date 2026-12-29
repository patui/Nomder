//! Version-bound `(doc_id, revision, generation)` scheduler and stale-result guard.

/// Exact document identity + content revision + scheduling generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct RevisionStamp {
    pub doc_id: u64,
    pub revision: u64,
    pub generation: u64,
}

/// Bounded diagnostic counters for one scheduler instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct SchedulerStats {
    pub scheduled: u64,
    pub accepted: u64,
    pub stale_dropped: u64,
    pub superseded: u64,
}

/// Single-in-flight revision scheduler that cancels superseded work and rejects
/// stale background/deferred callbacks.
#[derive(Clone, Debug, Default)]
pub struct IncrementalScheduler {
    live: Option<RevisionStamp>,
    in_flight: Option<RevisionStamp>,
    next_generation: u64,
    stats: SchedulerStats,
}

impl IncrementalScheduler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Schedule work for `(doc_id, revision)`, superseding any earlier in-flight task.
    pub fn schedule(&mut self, doc_id: u64, revision: u64) -> RevisionStamp {
        if self.in_flight.take().is_some() {
            self.stats.superseded = self.stats.superseded.saturating_add(1);
        }
        self.next_generation = self.next_generation.wrapping_add(1);
        let stamp = RevisionStamp {
            doc_id,
            revision,
            generation: self.next_generation,
        };
        self.live = Some(stamp);
        self.in_flight = Some(stamp);
        self.stats.scheduled = self.stats.scheduled.saturating_add(1);
        stamp
    }

    /// Accept a completed result only if its `(doc_id, revision, generation)`
    /// matches the current live stamp. Stale results are dropped and counted.
    pub fn accept(&mut self, stamp: RevisionStamp) -> bool {
        if self.live == Some(stamp) {
            if self.in_flight == Some(stamp) {
                self.in_flight = None;
            }
            self.stats.accepted = self.stats.accepted.saturating_add(1);
            true
        } else {
            self.stats.stale_dropped = self.stats.stale_dropped.saturating_add(1);
            false
        }
    }

    /// Cancel any in-flight work (e.g. on tab close, mode exit, or full reload).
    pub fn cancel_in_flight(&mut self) {
        if self.in_flight.take().is_some() {
            self.stats.superseded = self.stats.superseded.saturating_add(1);
        }
        self.next_generation = self.next_generation.wrapping_add(1);
        self.live = None;
    }

    pub fn is_live(&self, stamp: RevisionStamp) -> bool {
        self.live == Some(stamp)
    }

    pub fn live_stamp(&self) -> Option<RevisionStamp> {
        self.live
    }

    pub fn has_in_flight(&self) -> bool {
        self.in_flight.is_some()
    }

    pub fn stats(&self) -> SchedulerStats {
        self.stats
    }
}
