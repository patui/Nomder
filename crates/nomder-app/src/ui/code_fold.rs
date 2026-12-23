//! Presentation-only state. Code block folds and wraps belong to one published Markdown revision.
use crate::workspace::Hits;
use std::{collections::{BTreeMap, BTreeSet}, ops::Range, rc::Rc};

type Frame = (usize, bool);
type Folded = BTreeMap<Frame, Option<Range<usize>>>;

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub(super) enum Display {
    #[default]
    Expanded,
    Folded,
    RevealedByFind,
}

#[derive(Default)]
pub(crate) struct BlockState {
    revision: u64,
    closed: Option<Rc<Folded>>,
    wrapped: Option<Rc<BTreeSet<usize>>>,
}

impl BlockState {
    pub(crate) fn clear(&mut self) {
        self.closed = None;
        self.wrapped = None;
    }

    pub(crate) fn retag_same_source(&mut self, from: u64, to: u64) {
        if self.revision == from {
            self.revision = to;
        } else {
            self.clear();
        }
    }

    pub(super) fn toggle(
        &mut self, revision: u64, frame: Frame, source: Option<Range<usize>>,
    ) -> bool {
        if self.revision != revision {
            self.clear();
            self.revision = revision;
        }
        let closed = Rc::make_mut(self.closed.get_or_insert_with(Default::default));
        if closed.remove(&frame).is_none() {
            // Only explicitly toggled frames use memory. Keep even a pathological
            // session bounded; never evict another fold as a side effect.
            if closed.len() >= 4096 {
                return false;
            }
            closed.insert(frame, source);
        }
        if closed.is_empty() {
            self.closed = None;
        }
        true
    }

    /// Only an explicit override consumes storage. An ordinal is never reused for a revised source.
    pub(super) fn toggle_wrap(&mut self, revision: u64, index: usize) -> bool {
        if self.revision != revision {
            self.clear();
            self.revision = revision;
        }
        let wrapped = Rc::make_mut(self.wrapped.get_or_insert_with(Default::default));
        if !wrapped.remove(&index) {
            if wrapped.len() >= 4096 { return false; }
            wrapped.insert(index);
        }
        if wrapped.is_empty() { self.wrapped = None; }
        true
    }

    pub(super) fn wrap_overrides(&self, revision: u64) -> Option<Rc<BTreeSet<usize>>> {
        self.wrapped.as_ref().filter(|_| self.revision == revision).cloned()
    }

    pub(super) fn visible(&self, revision: u64, hits: Option<&Hits>) -> Presentation {
        let closed = self.closed.as_ref().filter(|_| self.revision == revision).cloned();
        let revealed = closed.as_ref().zip(hits.filter(|h| !h.is_empty()))
            .map(|(closed, hits)| Rc::new(closed.iter()
                .filter_map(|(&frame, source)| {
                    // Rune returns ordered, non-overlapping hits. If sequence
                    // alignment cannot be proved, leave this code visible while
                    // finding rather than sending navigation to an absent mark.
                    let matches = source.as_ref().is_none_or(|r| {
                        let at = hits.partition_point(|hit| hit.last().is_some_and(|h| h.end <= r.start));
                        hits.get(at).and_then(|hit| hit.first()).is_some_and(|h| h.start < r.end)
                    });
                    matches.then_some(frame)
                })
                .collect::<Vec<_>>()))
            .filter(|v| !v.is_empty());
        Presentation { closed, revealed }
    }
}

#[derive(Clone, Default, Eq, Hash, PartialEq)]
pub(super) struct Presentation {
    closed: Option<Rc<Folded>>,
    revealed: Option<Rc<Vec<Frame>>>,
}

impl Presentation {
    pub(super) fn at(&self, index: usize, diff: bool) -> Display {
        let frame = (index, diff);
        if self.revealed.as_ref().is_some_and(|v| v.binary_search(&frame).is_ok()) {
            Display::RevealedByFind
        } else if self.closed.as_ref().is_some_and(|set| set.contains_key(&frame)) {
            Display::Folded
        } else {
            Display::Expanded
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapping_is_independent_of_fold_and_revision() {
        let mut state = BlockState::default();
        assert!(state.toggle_wrap(1, 0));
        assert!(state.toggle_wrap(1, 2));
        assert!(state.toggle(1, (0, false), None));
        assert!(state.toggle(1, (0, false), None));
        assert_eq!(*state.wrap_overrides(1).unwrap(), BTreeSet::from([0, 2]));
        assert!(state.toggle_wrap(1, 0));
        assert_eq!(*state.wrap_overrides(1).unwrap(), BTreeSet::from([2]));
        state.retag_same_source(1, 2);
        assert!(state.wrap_overrides(1).is_none());
        assert_eq!(*state.wrap_overrides(2).unwrap(), BTreeSet::from([2]));
        assert!(state.toggle_wrap(3, 0));
        assert_eq!(*state.wrap_overrides(3).unwrap(), BTreeSet::from([0]));
        assert_eq!(state.visible(3, None).at(0, false), Display::Expanded);
        state.clear();
        assert!(state.wrap_overrides(3).is_none());
    }

    #[test]
    fn wrapping_cap_is_fail_closed_without_evicting_other_blocks() {
        let mut state = BlockState::default();
        for index in 0..4096 { assert!(state.toggle_wrap(1, index)); }
        assert!(!state.toggle_wrap(1, 4096));
        let set = state.wrap_overrides(1).unwrap();
        assert_eq!(set.len(), 4096);
        assert!(set.contains(&0) && !set.contains(&4096));
    }

    #[test]
    fn folds_are_revision_local_and_only_find_hit_blocks_reopen() {
        let mut folds = BlockState::default();
        assert!(folds.toggle(1, (0, false), Some(10..20)));
        assert!(folds.toggle(1, (0, true), Some(30..40)));
        assert!(folds.toggle(1, (2, false), None));
        let hits = vec![vec![3..5], vec![11..14], vec![50..56]];
        let visible = folds.visible(1, Some(&hits));
        assert_eq!(visible.at(0, false), Display::RevealedByFind);
        assert_eq!(visible.at(0, true), Display::Folded);
        assert_eq!(visible.at(2, false), Display::RevealedByFind);
        assert_eq!(folds.visible(1, None).at(0, false), Display::Folded);
        assert_eq!(folds.visible(2, Some(&hits)).at(0, false), Display::Expanded);
        assert!(folds.toggle(2, (0, false), Some(9..18)));
        assert_eq!(folds.visible(2, None).at(0, true), Display::Expanded);
    }
}
