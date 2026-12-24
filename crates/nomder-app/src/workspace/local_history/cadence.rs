//! Monotonic, per-bound-document automatic history decision state.
//! Proven source bytes and durable worker receipts are owned by the app bridge.
const IDLE_MS: u64 = 30_000;
const PERIOD_MS: u64 = 120_000;
const RETRY_MS: u64 = 2_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Offer {
    pub(super) generation: u64,
}

#[derive(Clone, Copy, Debug)]
struct Pending {
    first: u64,
    last: u64,
    latest: Offer,
}

#[derive(Default, Debug)]
pub(super) struct Cadence {
    generation: u64,
    pending: Option<Pending>,
    inflight: Option<Offer>,
    first_after_offer: Option<u64>,
    retry_after: u64,
}

impl Cadence {
    pub(super) fn discard_pending(&mut self) {
        self.pending=None; self.inflight=None; self.first_after_offer=None; self.retry_after=0;
    }
    /// The caller has observed a successful save with actually changed bytes.
    /// Changes that fail to save and repeated equivalent saves do not call this.
    pub(super) fn changed(&mut self, now: u64) -> bool {
        let Some(next) = self.generation.checked_add(1) else { return false };
        self.generation = next;
        let latest = Offer { generation: next };
        if let Some(p) = &mut self.pending {
            let now = now.max(p.last);
            p.last = now;
            p.latest = latest;
            if self.inflight.is_some() && self.first_after_offer.is_none() {
                self.first_after_offer = Some(now);
            }
        } else {
            self.pending = Some(Pending { first: now, last: now, latest });
        }
        true
    }

    pub(super) fn due_at(&self) -> Option<u64> {
        if self.inflight.is_some() { return None; }
        let p = self.pending?;
        Some(p.first.saturating_add(PERIOD_MS).min(p.last.saturating_add(IDLE_MS)).max(self.retry_after))
    }

    pub(super) fn offer(&self, now: u64) -> Option<Offer> {
        (now >= self.due_at()?).then(|| self.pending.expect("due implies pending").latest)
    }

    /// Call only after a worker permit/queue acquisition succeeds.
    pub(super) fn queued(&mut self, offer: Offer) -> bool {
        if self.inflight.is_some() || self.pending.is_none_or(|p| p.latest != offer) { return false; }
        self.inflight = Some(offer);
        self.first_after_offer = None;
        true
    }

    /// A deliberate save or lifecycle boundary may enqueue latest bytes behind
    /// an older request. Its later durable receipt supersedes the older token.
    pub(super) fn force_queued(&mut self, offer: Offer) -> bool {
        if self.flush_offer() != Some(offer) { return false; }
        self.inflight = Some(offer);
        self.first_after_offer = None;
        true
    }

    /// A failed queue request is not a durable receipt; retry without spinning.
    pub(super) fn queue_failed(&mut self, now: u64) {
        self.retry_after = now.saturating_add(RETRY_MS);
    }

    /// Lifecycle callers must flush the newest unsent generation even while an
    /// older save is in flight. A final lifecycle capture is tracked separately
    /// by the Bridge's immutable route ticket, not by this living policy.
    pub(super) fn flush_offer(&self) -> Option<Offer> {
        let latest = self.pending?.latest;
        (self.inflight != Some(latest)).then_some(latest)
    }

    pub(super) fn receipt(&mut self, offer: Offer, success: bool, now: u64) -> bool {
        if self.inflight != Some(offer) { return false; }
        self.inflight = None;
        let first_after = self.first_after_offer.take();
        if !success {
            self.queue_failed(now);
            return true;
        }
        self.retry_after = 0;
        if let Some(p) = &mut self.pending {
            if p.latest == offer {
                self.pending = None;
            } else if let Some(first) = first_after {
                p.first = first;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn accept(p: &mut Cadence, now: u64) -> bool {
        let Some(o) = p.offer(now) else { return false };
        assert!(p.queued(o));
        assert!(p.receipt(o,true,now));
        true
    }

    #[test]
    fn continuous_hour_is_bounded_then_final_idle() {
        let mut p = Cadence::default(); let mut count=0;
        for i in 0..4236u64 {
            let now=i*850;
            assert!(p.changed(now));
            count += usize::from(accept(&mut p,now));
        }
        count += usize::from(accept(&mut p,4236*850+IDLE_MS));
        println!("continuous hour: 4236 saves -> {count} automatic versions");
        assert!((29..=31).contains(&count), "count {count}");
        assert!(p.due_at().is_none());
        assert!(!accept(&mut p,u64::MAX));
    }

    #[test]
    fn idle_resets_latest_and_no_duplicate_after_receipt() {
        let mut p=Cadence::default();
        p.changed(0); p.changed(10_000); p.changed(20_000);
        assert_eq!(p.due_at(),Some(50_000));
        assert!(!accept(&mut p,49_999));
        assert!(accept(&mut p,50_000));
        assert!(p.flush_offer().is_none());
        assert!(p.due_at().is_none());
        p.changed(70_000);assert_eq!(p.due_at(),Some(100_000));
    }

    #[test]
    fn failure_keeps_pending_and_stale_receipt_is_ignored() {
        let mut p=Cadence::default();p.changed(0);
        let o=p.offer(30_000).unwrap();
        p.queue_failed(30_000);assert_eq!(p.due_at(),Some(32_000));
        assert!(p.queued(o));p.changed(33_000);
        assert!(p.flush_offer().is_some());
        assert!(!p.receipt(Offer{generation:999},true,34_000));
        assert!(p.receipt(o,false,34_000));
        assert_eq!(p.due_at(),Some(63_000));
        assert!(accept(&mut p,63_000));
    }

    #[test]
    fn asynchronous_success_does_not_capture_newer_generation_early() {
        let mut p=Cadence::default();p.changed(0);
        let first=p.offer(30_000).unwrap();assert!(p.queued(first));
        p.changed(31_000);p.changed(35_000);
        assert!(p.due_at().is_none());
        assert_ne!(p.flush_offer(),Some(first));
        assert!(p.receipt(first,true,36_000));
        assert_eq!(p.due_at(),Some(65_000));
        assert!(accept(&mut p,65_000));
    }

    #[test]
    fn force_and_external_rebind_do_not_accept_old_receipts() {
        let mut p=Cadence::default();p.changed(0);
        let first=p.offer(30_000).unwrap();assert!(p.queued(first));
        p.changed(31_000);let latest=p.flush_offer().unwrap();assert!(p.force_queued(latest));
        assert!(!p.receipt(first,true,32_000));
        p.discard_pending();p.changed(33_000);
        let current=p.flush_offer().unwrap();assert_ne!(latest,current);
        assert!(p.force_queued(current));assert!(!p.receipt(latest,true,34_000));
        assert!(p.receipt(current,true,34_000));assert!(p.flush_offer().is_none());
    }
}
