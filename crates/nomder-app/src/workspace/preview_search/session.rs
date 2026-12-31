//! One active large resident document Find session. Navigation is a bounded
//! aggregate of steps against the exact pending request, never old hit ranges.
use super::{Hits, worker::{DocumentKey, Landing, QueryKey, Worker}};
use crate::workspace::{Document, Mode};
use nomder_core::find_options::FindOptions;
use std::rc::Rc;

pub(crate) const ASYNC_MIN_BYTES: usize = 128 * 1024;

#[derive(Clone)]
pub(crate) enum FindResult {
    Pending,
    Ready(Rc<Hits>),
    Failed,
}

impl FindResult {
    pub(crate) fn hits(&self) -> Option<&Hits> {
        match self { Self::Ready(hits) => Some(hits), _ => None }
    }
}

/// First queued direction chooses the initial imaginary match before/after the
/// range; later steps accumulate in constant memory even under auto-repeat.
#[derive(Clone, Copy)]
pub(crate) struct PendingSteps {
    mode: Mode,
    from: Option<usize>,
    first_forward: bool,
    delta: i64,
}

impl PendingSteps {
    fn new(mode: Mode, from: Option<usize>, forward: bool) -> Self {
        Self { mode, from, first_forward: forward, delta: if forward { 1 } else { -1 } }
    }

    fn add(&mut self, forward: bool) {
        self.delta = self.delta.saturating_add(if forward { 1 } else { -1 });
    }

    pub(crate) fn index(self, mode: Mode, count: usize) -> Option<usize> {
        if self.mode != mode || count == 0 { return None; }
        let base = self.from.map(|i| (i % count) as i128)
            .unwrap_or(if self.first_forward { -1 } else { 0 });
        Some((base + i128::from(self.delta)).rem_euclid(count as i128) as usize)
    }
}

#[derive(Default)]
pub(super) struct FindSession {
    worker: Worker,
    key: Option<QueryKey>,
    result: Option<FindResult>,
    steps: Option<PendingSteps>,
    paint_revision: u64,
}

impl FindSession {
    pub(super) fn set_waker(&self, wake: rune::Waker) { self.worker.set_waker(wake); }

    /// A presentation generation, not a query generation: repeated Pending
    /// updates all paint the same empty set. Never hash every hit on each key.
    pub(super) fn paint_revision(&self) -> u64 { self.paint_revision }

    fn replace_result(&mut self, result: Option<FindResult>) {
        let has_marks = |r: &Option<FindResult>| matches!(r, Some(FindResult::Ready(hits)) if !hits.is_empty());
        if has_marks(&self.result) || has_marks(&result) {
            self.paint_revision = self.paint_revision.wrapping_add(1);
        }
        if let Some(FindResult::Ready(old)) = self.result.take() {
            // Large result sets can be the last UI owner when the user clears
            // Find. Release their storage on the existing bounded disposal lane.
            if let Ok(retired) = Rc::try_unwrap(old) {
                if !retired.is_empty() {
                    crate::workspace::large_jobs::enqueue_dispose(move || drop(retired));
                }
            }
        }
        self.result = result;
    }

    fn key(d: &Document, query: &str, options: FindOptions) -> QueryKey {
        QueryKey {
            document: DocumentKey {
                doc: d.id,
                identity: d.preview_identity(),
                preview_revision: d.preview_revision,
                // The split snapshot is immutable until preview_revision advances.
                content_revision: if d.resident() && d.preview_text.is_none() { d.editor().content_revision() } else { 0 },
            },
            query: query.to_owned(),
            options,
        }
    }

    /// Request from the current authoritative doc; old results cannot escape.
    pub(super) fn lookup(&mut self, d: &Document, query: &str, options: FindOptions) -> FindResult {
        let key = Self::key(d, query, options);
        if self.key.as_ref() != Some(&key) {
            self.worker.request_cached(key.clone(), d.preview_source(), crate::ui::preview::dialect(), super::PreviewSearch::verified_preview_key(d));
            self.key = Some(key);
            self.replace_result(Some(if query.is_empty() { FindResult::Ready(Rc::new(Vec::new())) } else { FindResult::Pending }));
            self.steps = None;
        }
        self.result.clone().unwrap_or(FindResult::Pending)
    }

    pub(super) fn poll(&mut self, d: &Document, query: &str, options: FindOptions) -> (bool, Option<PendingSteps>) {
        let pending = matches!(self.lookup(d, query, options), FindResult::Pending);
        if !pending && !self.worker.needs_poll() && !query.is_empty() { return (false, None); }
        let landing = self.worker.poll();
        if !pending { return (false, None); }
        match landing {
            Landing::Pending => (false, None),
            Landing::Ready(hits) => {
                self.replace_result(Some(FindResult::Ready(Rc::new(hits))));
                (true, self.steps.take())
            }
            Landing::Failed => {
                self.replace_result(Some(FindResult::Failed));
                self.steps = None;
                (true, None)
            }
        }
    }

    pub(super) fn queue_step(&mut self, mode: Mode, from: Option<usize>, forward: bool) {
        if matches!(self.result, Some(FindResult::Pending)) {
            if let Some(steps) = self.steps.as_mut().filter(|steps| steps.mode == mode) {
                steps.add(forward);
            } else {
                self.steps = Some(PendingSteps::new(mode, from, forward));
            }
        }
    }

    pub(super) fn poll_delay(&self) -> Option<std::time::Duration> { self.worker.poll_delay() }

    pub(super) fn clear_steps(&mut self) { self.steps = None; }

    pub(super) fn clear(&mut self) {
        if self.key.take().is_some() { self.worker.clear(); }
        self.replace_result(None);
        self.steps = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paint_generation_does_not_follow_empty_or_pending_queries() {
        let mut session = FindSession::default();
        session.replace_result(Some(FindResult::Pending));
        session.replace_result(Some(FindResult::Pending));
        session.replace_result(Some(FindResult::Ready(Rc::new(Vec::new()))));
        assert_eq!(session.paint_revision(), 0);
        session.replace_result(Some(FindResult::Ready(Rc::new(vec![vec![1..2]]))));
        assert_eq!(session.paint_revision(), 1);
        session.replace_result(Some(FindResult::Pending));
        session.replace_result(Some(FindResult::Pending));
        assert_eq!(session.paint_revision(), 2);
    }

    #[test]
    fn pending_steps_resolve_without_unbounded_queue_or_old_mode() {
        let mut p = PendingSteps::new(Mode::Preview, None, true);
        assert_eq!(p.index(Mode::Preview, 3), Some(0));
        p.add(true);
        assert_eq!(p.index(Mode::Preview, 3), Some(1));
        p.add(false);
        assert_eq!(p.index(Mode::Preview, 3), Some(0));
        assert_eq!(p.index(Mode::Split, 3), None);
        assert_eq!(p.index(Mode::Preview, 0), None);
        let mut p = PendingSteps::new(Mode::Split, None, false);
        assert_eq!(p.index(Mode::Split, 3), Some(2));
        p.add(true);
        assert_eq!(p.index(Mode::Split, 3), Some(0));
        let p = PendingSteps::new(Mode::Preview, Some(2), true);
        assert_eq!(p.index(Mode::Preview, 3), Some(0));
    }
}
