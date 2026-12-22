//! Read-only continuous preview: the paging worker owns the single source scan.
use nomder_core::{
    disk_pages::{Page, Source},
    semantic_windows::{Fallback, Outline, Plan, Scan, Unit},
};
use std::{
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
};

static NEXT_EPOCH: AtomicU64 = AtomicU64::new(1);

pub(crate) enum PlanStatus {
    Planning,
    Indexed(Rc<[Unit]>),
    Compatibility(Fallback),
    Paused,
}

/// UI-side metadata only. Leaving the active tab cancels optional work, not
/// the physical page scanner; a complete plan can remain available on return.
pub(crate) struct Reading {
    pub(crate) epoch: u64,
    pub(crate) status: PlanStatus,
    pub(crate) engine: super::continuous_viewport::Engine,
    pub(crate) outline: Option<Outline>,
    stop: Arc<AtomicBool>,
    inbox: Option<mpsc::Receiver<CollectedPlan>>,
}

/// The existing physical page worker feeds this sidecar instead of opening a
/// second full-document scanner. No semantic prefix can reach the UI.
pub(crate) type CollectedPlan = (Plan, Option<Outline>);

pub(super) struct Collector {
    inner: Option<Scan>,
    rejected: Option<Fallback>,
    stop: Arc<AtomicBool>,
    out: mpsc::Sender<CollectedPlan>,
}

impl Reading {
    pub(super) fn for_source(source: &Source) -> (Self, Collector) {
        let (out, inbox) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        (
            Self {
                epoch: NEXT_EPOCH.fetch_add(1, Ordering::Relaxed),
                status: PlanStatus::Planning,
                engine: Default::default(),
                outline: None,
                stop: Arc::clone(&stop),
                inbox: Some(inbox),
            },
            Collector {
                inner: Some(Scan::for_range_with_outline(
                    u64::from(source.bom()) * 3..source.len(),
                )),
                rejected: None,
                stop,
                out,
            },
        )
    }

    pub(crate) fn awaiting_plan(&self) -> bool {
        self.inbox.is_some()
    }

    pub(super) fn take_plan(&mut self) -> Option<CollectedPlan> {
        let inbox = self.inbox.as_ref()?;
        let plan = match inbox.try_recv() {
            Ok(plan) => plan,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => (Plan::Compatibility(Fallback::Coverage), None),
        };
        self.inbox = None;
        Some(plan)
    }

    pub(super) fn install_plan(&mut self, (plan, outline): CollectedPlan) {
        debug_assert!(matches!(self.status, PlanStatus::Planning));
        self.outline = None;
        self.status = match plan {
            Plan::Ready(units) if !units.is_empty() => {
                self.outline = outline;
                PlanStatus::Indexed(Rc::from(units))
            }
            Plan::Ready(_) => PlanStatus::Compatibility(Fallback::Coverage),
            Plan::Compatibility(why) => PlanStatus::Compatibility(why),
        };
    }

    pub(super) fn leave_active(&mut self) {
        self.engine.clear();
        // The background result may already be queued for publication. Losing
        // foreground ownership also revokes that result, not only an in-flight scan.
        if matches!(self.status, PlanStatus::Planning) {
            self.inbox = None;
            self.stop.store(true, Ordering::Relaxed);
            self.status = PlanStatus::Paused;
        }
    }
}

impl Drop for Reading {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Collector {
    pub(super) fn feed(&mut self, page: Page, text: &str) {
        if self.stop.load(Ordering::Relaxed) {
            self.inner = None;
            return;
        }
        if let Some(scan) = &mut self.inner
            && let Err(why) = scan.push(page.start, text)
        {
            self.rejected = Some(why);
            self.inner = None;
        }
    }

    pub(super) fn finish(self, source_complete: bool) {
        if self.stop.load(Ordering::Relaxed) {
            return;
        }
        let result = if !source_complete {
            (Plan::Compatibility(Fallback::Coverage), None)
        } else if let Some(why) = self.rejected {
            (Plan::Compatibility(why), None)
        } else if let Some(scan) = self.inner {
            scan.finish_with_outline()
        } else {
            (Plan::Compatibility(Fallback::Coverage), None)
        };
        let _ = self.out.send(result);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optional_plan_cannot_finish_until_eof_and_leaving_revokes_an_already_fetched_plan() {
        let fixture = crate::menu_tests::Fixture::new();
        let path = fixture.file("two-headings.md", "# First\n\n# Last\n");
        let source = Source::open(&path).unwrap();
        let (mut reader, mut collector) = Reading::for_source(&source);
        assert!(reader.take_plan().is_none());
        let (page, text) = source.first().unwrap();
        collector.feed(page, &text);
        assert!(reader.take_plan().is_none());
        collector.finish(true);
        let pending = reader
            .take_plan()
            .expect("plan now received, but not published");
        let (plan, outline) = pending;
        assert!(matches!(plan, Plan::Ready(units) if units.len() == 2));
        assert!(matches!(outline, Some(Outline::Complete(headings))
            if headings.len() == 2 && headings[0].byte == 0 && headings[1].title.as_ref() == "Last"));
        assert!(reader.outline.is_none());
        reader.leave_active();
        assert!(matches!(reader.status, PlanStatus::Paused));
        assert!(!reader.awaiting_plan());
    }
}
