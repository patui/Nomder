//! One result set for navigation and painting; never retain another parsed document.
use super::Document;
use rune_kit::{Markdown, markdown::{self, Case}};
use std::{cell::RefCell, ops::Range, rc::Rc};

pub(crate) type Hits = Vec<Vec<Range<usize>>>;

#[derive(Default)]
pub(crate) struct PreviewSearch(RefCell<Option<Entry>>);

struct Entry {
    doc: u64,
    revision: u64,
    query: String,
    hits: Rc<Hits>,
}

impl PreviewSearch {
    pub(crate) fn clear(&self) {
        self.0.borrow_mut().take();
    }

    pub(crate) fn hits(&self, d: &Document, query: &str) -> Rc<Hits> {
        self.get(d.id, d.preview_revision, query, || {
            let source = d.preview_source();
            let dialect = crate::ui::preview::dialect();
            if let Some(key) = d.preview_key() {
                Markdown::find_with_preview_key_and_dialect(
                    source, query, Case::Insensitive, key, dialect,
                )
            } else {
                markdown::find_with(source, query, Case::Insensitive, dialect)
            }
        })
    }

    fn get(&self, doc: u64, revision: u64, query: &str, find: impl FnOnce() -> Hits) -> Rc<Hits> {
        if let Some(e) = self.0.borrow().as_ref()
            && e.doc == doc
            && e.revision == revision
            && e.query == query
        {
            return Rc::clone(&e.hits);
        }
        let hits = Rc::new(find());
        self.0.replace(Some(Entry {
            doc,
            revision,
            query: query.to_owned(),
            hits: Rc::clone(&hits),
        }));
        hits
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reuses_only_the_same_document_revision_and_query() {
        let cache = PreviewSearch::default();
        let find = || vec![std::iter::once(10..12).collect()];
        let a = cache.get(1, 0, "foo", find);
        let b = cache.get(1, 0, "foo", || panic!("same F3 request searched twice"));
        assert!(Rc::ptr_eq(&a, &b));
        let c = cache.get(1, 1, "foo", find);
        let d = cache.get(2, 1, "foo", find);
        let e = cache.get(2, 1, "bar", Vec::new);
        assert!(!Rc::ptr_eq(&b, &c));
        assert!(!Rc::ptr_eq(&c, &d));
        assert!(e.is_empty());
        cache.clear();
        assert_eq!(*cache.get(2, 1, "bar", find), *a);
    }
}
