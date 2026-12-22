//! Expanded-profile restoration: build the ordered tab metadata first, then
//! let selection hydrate only the foreground. No inactive named path probes.
use super::{Document, State, session::apply_tab};
use nomder_core::session::{Snapshot, Target, Untitled};
use std::collections::{HashMap, HashSet};

impl State {
    pub(super) fn restore_expanded(&mut self, snapshot: &Snapshot) -> Option<u64> {
        // The recovery journal was loaded first. Reuse its live buffers by
        // stable key and keep any extra recovered files; never turn one cold.
        let mut recovered = std::mem::take(&mut self.docs)
            .into_iter()
            .map(Some)
            .collect::<Vec<_>>();
        let mut named = HashMap::new();
        let mut drafts = HashMap::new();
        let mut used_numbers = HashSet::new();
        for (i, doc) in recovered.iter().enumerate() {
            let Some(doc) = doc else { continue };
            if let Some(path) = &doc.path {
                named.insert(path.clone(), i);
            }
            if let Some(key) = doc.untitled {
                drafts.insert(key.id, i);
                used_numbers.insert(key.number);
            }
        }
        self.docs.reserve(snapshot.tabs().len() + recovered.len());
        let mut selected = None;
        for (slot, tab) in snapshot.tabs().iter().enumerate() {
            let mut doc = match &tab.target {
                Target::Named(path) => named
                    .get(path)
                    .and_then(|&i| recovered[i].take())
                    .unwrap_or_else(|| {
                        let doc = Document::deferred_path(self.next_id, path.clone());
                        self.next_id += 1;
                        doc
                    }),
                Target::Untitled(key) => {
                    if let Some(doc) = drafts.get(&key.id).and_then(|&i| recovered[i].take()) {
                        doc
                    } else if self.drafts.as_ref().is_some_and(|s| s.was_closed(key.id)) {
                        continue;
                    } else {
                        self.restore_empty_draft(*key, &mut used_numbers)
                    }
                }
            };
            apply_tab(&mut doc, tab);
            if snapshot.active() == Some(slot) {
                selected = Some(doc.id);
            }
            self.docs.push(doc);
        }
        self.docs.extend(recovered.into_iter().flatten());
        selected
    }

    fn restore_empty_draft(&mut self, mut key: Untitled, used: &mut HashSet<u64>) -> Document {
        if used.contains(&key.number) {
            key.number = self.next_untitled_number();
        }
        used.insert(key.number);
        self.next_untitled = self.next_untitled.max(key.number + 1);
        let mut doc = Document::new(self.next_id, None, String::new(), None, 0);
        self.next_id += 1;
        doc.untitled = Some(key);
        doc
    }
}
