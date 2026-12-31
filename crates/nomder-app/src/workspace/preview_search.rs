//! One result set for navigation and painting; large resident documents use a
//! bounded background projection/search session instead of searching in a UI view.
mod worker;
mod session;
pub(crate) use session::{FindResult, PendingSteps};
use session::{FindSession, ASYNC_MIN_BYTES};
use super::Document;
use nomder_core::find_options::{self, FindOptions};
use rune_kit::{Markdown, markdown::{self, Case}};
use std::{cell::RefCell, ops::Range, rc::Rc};

pub(crate) type Hits = Vec<Vec<Range<usize>>>;

#[derive(Default)]
pub(crate) struct PreviewSearch {
    cache: RefCell<Option<Entry>>,
    asynchronous: RefCell<FindSession>,
    surface_revision: std::cell::Cell<u64>,
    /// Active Find match `(document, index)` to keep visible after a Preview/Split
    /// mode switch changed the preview geometry (#12). Cleared once checked.
    pub(crate) reveal_after_mode: std::cell::Cell<Option<(u64, usize)>>,
    /// A highlight measurement for `reveal_after_mode` is in flight.
    pub(crate) reveal_measuring: std::cell::Cell<bool>,
    /// Bumped whenever a pending Find reveal is cancelled or replaced.
    pub(crate) reveal_epoch: std::cell::Cell<u64>,
}

struct Entry {
    doc: u64,
    revision: u64,
    /// Editor content revision: Source mode edits (typing, Replace, Undo/Redo)
    /// change the searched text without advancing `preview_revision` (#20).
    content_revision: u64,
    query: String,
    options: FindOptions,
    hits: Rc<Hits>,
}

impl PreviewSearch {
    /// External visual dependencies (asynchronous media, explicit cache reset)
    /// can change without advancing the document source revision.
    pub(crate) fn invalidate_surface(&self) {
        self.surface_revision.set(self.surface_revision.get().wrapping_add(1));
    }
    pub(crate) fn surface_stamp(&self) -> (u64, u64) {
        (self.asynchronous.borrow().paint_revision(), self.surface_revision.get())
    }

    pub(crate) fn clear(&self) {
        self.clear_small_cache();
        self.asynchronous.borrow_mut().clear();
    }

    pub(crate) fn clear_small_cache(&self) { self.cache.borrow_mut().take(); }

    pub(crate) fn set_waker(&self, wake: rune::Waker) { self.asynchronous.borrow().set_waker(wake); }

    /// The Rune stream key certifies an *actual rendered Preview/Split snapshot*.
    /// Source edits do not advance preview_revision; a same-length replacement
    /// would otherwise alias the old verified parse even with a new content revision.
    fn verified_preview_key(d: &Document) -> Option<rune_kit::markdown::StreamSourceKey> {
        if d.mode.preview() { d.preview_key() } else { None }
    }

    pub(crate) fn asynchronous(d: &Document) -> bool {
        d.large.is_none() && d.resident() && d.preview_source().len() >= ASYNC_MIN_BYTES
    }

    pub(crate) fn lookup(&self, d: &Document, query: &str, options: FindOptions) -> FindResult {
        if Self::asynchronous(d) {
            self.clear_small_cache();
            self.asynchronous.borrow_mut().lookup(d, query, options)
        } else {
            self.asynchronous.borrow_mut().clear();
            FindResult::Ready(self.hits(d, query, options))
        }
    }

    pub(crate) fn poll(&self, d: &Document, query: &str, options: FindOptions) -> (bool, Option<PendingSteps>) {
        if Self::asynchronous(d) {
            self.asynchronous.borrow_mut().poll(d, query, options)
        } else {
            self.asynchronous.borrow_mut().clear();
            (false, None)
        }
    }

    pub(crate) fn poll_delay(&self) -> Option<std::time::Duration> { self.asynchronous.borrow().poll_delay() }

    pub(crate) fn queue_step(&self, mode: super::Mode, from: Option<usize>, forward: bool) {
        self.asynchronous.borrow_mut().queue_step(mode, from, forward);
    }

    pub(crate) fn clear_steps(&self) { self.asynchronous.borrow_mut().clear_steps(); }

    pub(crate) fn hits(&self, d: &Document, query: &str, options: FindOptions) -> Rc<Hits> {
        let content_revision = if d.resident() { d.editor().content_revision() } else { 0 };
        self.get(d.id, d.preview_revision, content_revision, query, options, || {
            if query.is_empty() { return Vec::new(); }
            let full = d.preview_source();
            let fm = nomder_core::frontmatter::split(full);
            let source = fm.body;
            let rest = fm.rest_offset;
            let dialect = crate::ui::preview::dialect();
            let case = if options.match_case { Case::Sensitive } else { Case::Insensitive };
            let mut hits = if let Some(key) = Self::verified_preview_key(d) {
                Markdown::find_with_preview_key_and_dialect(source, query, case, key, dialect)
            } else {
                markdown::find_with(source, query, case, dialect)
            };
            if rest > 0 {
                for fragments in &mut hits {
                    for range in fragments.iter_mut() {
                        range.start += rest;
                        range.end += rest;
                    }
                }
            }
            if options.whole_word {
                hits.retain(|fragments| whole_word_hit(full, fragments, query));
            }
            hits
        })
    }

    fn get(
        &self,
        doc: u64,
        revision: u64,
        content_revision: u64,
        query: &str,
        options: FindOptions,
        find: impl FnOnce() -> Hits,
    ) -> Rc<Hits> {
        if let Some(e) = self.cache.borrow().as_ref()
            && e.doc == doc
            && e.revision == revision
            && e.content_revision == content_revision
            && e.query == query
            && e.options == options
        {
            return Rc::clone(&e.hits);
        }
        let hits = Rc::new(find());
        self.cache.replace(Some(Entry {
            doc,
            revision,
            content_revision,
            query: query.to_owned(),
            options,
            hits: Rc::clone(&hits),
        }));
        hits
    }
}

/// Whole Word is checked on the rendered match mapped back to source: the
/// characters just outside the first and last source fragment decide.
fn whole_word_hit(source: &str, fragments: &[Range<usize>], query: &str) -> bool {
    let (Some(first), Some(last)) = (
        fragments.iter().min_by_key(|r| r.start),
        fragments.iter().max_by_key(|r| r.end),
    ) else {
        return false;
    };
    if first.start > source.len() || last.end > source.len()
        || !source.is_char_boundary(first.start) || !source.is_char_boundary(last.end)
    {
        return false;
    }
    find_options::accepts_range(
        source,
        first.start,
        last.end,
        query,
        FindOptions { match_case: false, whole_word: true },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reuses_only_the_same_document_revision_and_query() {
        let cache = PreviewSearch::default();
        let find = || vec![std::iter::once(10..12).collect()];
        let o = FindOptions::default();
        let a = cache.get(1, 0, 0, "foo", o, find);
        let b = cache.get(1, 0, 0, "foo", o, || panic!("same F3 request searched twice"));
        assert!(Rc::ptr_eq(&a, &b));
        let c = cache.get(1, 1, 0, "foo", o, find);
        let d = cache.get(2, 1, 0, "foo", o, find);
        let e = cache.get(2, 1, 0, "bar", o, Vec::new);
        assert!(!Rc::ptr_eq(&b, &c));
        assert!(!Rc::ptr_eq(&c, &d));
        assert!(e.is_empty());
        let f = cache.get(2, 1, 0, "bar", FindOptions { match_case: true, whole_word: false }, find);
        let g = cache.get(2, 1, 1, "bar", FindOptions { match_case: true, whole_word: false }, find);
        assert!(!Rc::ptr_eq(&f, &g), "a Source edit that keeps the preview revision must search again");
        assert!(!Rc::ptr_eq(&e, &f), "changed Find options must search again");
        cache.clear();
        assert_eq!(*cache.get(2, 1, 0, "bar", o, find), *a);
    }
}
