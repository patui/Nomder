//! One result set for navigation and painting; never retain another parsed document.
use super::Document;
use nomder_core::find_options::{self, FindOptions};
use rune_kit::{Markdown, markdown::{self, Case}};
use std::{cell::RefCell, ops::Range, rc::Rc};

pub(crate) type Hits = Vec<Vec<Range<usize>>>;

#[derive(Default)]
pub(crate) struct PreviewSearch {
    cache: RefCell<Option<Entry>>,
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
    pub(crate) fn clear(&self) {
        self.cache.borrow_mut().take();
    }

    pub(crate) fn hits(&self, d: &Document, query: &str, options: FindOptions) -> Rc<Hits> {
        let content_revision = if d.resident() { d.editor().content_revision() } else { 0 };
        self.get(d.id, d.preview_revision, content_revision, query, options, || {
            let full = d.preview_source();
            let fm = nomder_core::frontmatter::split(full);
            let source = fm.body;
            let rest = fm.rest_offset;
            let dialect = crate::ui::preview::dialect();
            let case = if options.match_case { Case::Sensitive } else { Case::Insensitive };
            let mut hits = if let Some(key) = d.preview_key() {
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
