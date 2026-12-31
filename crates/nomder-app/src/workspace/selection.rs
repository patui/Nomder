//! Foreground selection is an identity, not a position in the visual tab order.
use super::{Document, State};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Selection {
    id: Option<u64>,
    generation: u64,
}

impl Default for Selection {
    fn default() -> Self {
        Self { id: Some(0), generation: 0 }
    }
}

/// Compact presentation data. The tab strip does not need a document body.
pub(crate) struct TabHeader<'a> {
    pub(crate) id: u64,
    pub(crate) path: Option<&'a Path>,
    pub(crate) title: String,
    pub(crate) pinned: bool,
    pub(crate) dirty: bool,
    pub(crate) selected: bool,
}

impl State {
    pub(crate) fn selection(&self) -> Selection {
        self.selection
    }

    pub(crate) fn active_id(&self) -> Option<u64> {
        self.selection.id
    }

    pub(crate) fn active_index(&self) -> Option<usize> {
        let id = self.selection.id?;
        let hint = self.active_index_hint.get();
        if self.docs.get(hint).is_some_and(|d| d.id == id) {
            return Some(hint);
        }
        let index = self.docs.iter().position(|d| d.id == id)?;
        self.active_index_hint.set(index);
        Some(index)
    }

    pub(crate) fn active_doc(&self) -> Option<&Document> {
        self.active_index().and_then(|i| self.docs.get(i)).filter(|d| d.resident())
    }

    pub(crate) fn active_doc_mut(&mut self) -> Option<&mut Document> {
        self.active_index().and_then(|i| self.docs.get_mut(i)).filter(|d| d.resident())
    }

    /// Clear transient navigation state only when the tab still exists.
    pub(crate) fn activate_tab(&mut self, id: u64) -> bool {
        let Some(index) = self.docs.iter().position(|d| d.id == id) else { return false };
        self.startup_note_first_input("tab_switch");
        self.startup_promote_tab(id);
        self.select_existing(Some(id));
        self.active_index_hint.set(index);
        self.search_index = None;
        self.status.clear();
        self.hydrate_active();
        true
    }

    /// Internal restore and open paths manage their own status.
    pub(super) fn select_existing(&mut self, id: Option<u64>) {
        debug_assert!(id.is_none_or(|id| self.docs.iter().any(|d| d.id == id)));
        if self.selection.id != id {
            self.preview_search.clear();
            self.menu.close("tab_change");
            crate::op_log::operation(crate::app_log::Level::Info, "tab_switch", &[
                ("tabs", crate::app_log::Value::Count(self.docs.len() as u64))]);
            self.dismiss_source_insert();
            self.dismiss_slash();
            self.dismiss_table_grid(crate::workspace::formatting::table_grid::DismissReason::ModeChange);
            #[cfg(feature = "table-structure-edit")]
            self.dismiss_table_edit();
            let prev_id = self.selection.id;
            if let Some(old_id) = prev_id {
                self.collapse_multi_carets(old_id, "tab_switch");
            }
            if let Some(d) = self.active_doc_mut() {
                if let Some(r) = d.large.as_mut() {
                    r.find = None;
                    if let Some(reading) = r.continuous.as_mut() {
                        if reading.engine.screen.is_some() {
                            d.reading_position.resume_continuous = d.reading_position.continuous.is_some();
                        }
                        reading.leave_active();
                    }
                }
            }
            if let Some(old_id) = prev_id {
                self.cancel_foreground_work(old_id, "tab_switch");
            }
            self.conflict_actions.cancel_reload();
            self.selection = Selection {
                id,
                generation: self.selection.generation.wrapping_add(1),
            };
            if let Some(id) = id {
                self.touch_resident(id, self.selection.generation);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn tab_headers(&self) -> impl Iterator<Item = TabHeader<'_>> {
        self.docs.iter().map(|d| self.tab_header(d))
    }

    pub(crate) fn tab_header_at(&self, i: usize) -> TabHeader<'_> {
        self.tab_header(&self.docs[i])
    }

    fn tab_header<'a>(&self, d: &'a Document) -> TabHeader<'a> {
        TabHeader {
            id: d.id,
            path: d.path.as_deref(),
            title: d.title(),
            pinned: d.pinned,
            dirty: d.dirty(),
            selected: self.active_id() == Some(d.id),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::State;

    #[test]
    fn stale_selection_is_rejected_without_changing_navigation_status() {
        let mut s = State::default();
        s.add_untitled(None);
        let id = s.active_id().unwrap();
        s.status = "kept".into();
        s.search_index = Some(3);
        let current = s.selection();
        assert!(!s.activate_tab(999));
        assert_eq!(s.selection(), current);
        assert_eq!(s.status, "kept");
        assert_eq!(s.search_index, Some(3));
        assert!(s.activate_tab(id));
        assert_eq!(s.selection(), current);
        assert!(s.status.is_empty());
        assert_eq!(s.search_index, None);

        s.close(s.active_index().unwrap());
        assert_eq!(s.active_id(), Some(0));
        assert!(!s.activate_tab(id));
        s.close(0);
        assert_eq!(s.active_id(), None);
        assert!(s.active_doc().is_none());
    }

    #[test]
    fn reordering_keeps_generation_but_a_roundtrip_invalidates_old_ticket() {
        let mut s = State::default();
        s.add_untitled(None);
        let id = s.active_id().unwrap();
        let before = s.selection();
        assert!(s.move_tab(id, 0));
        assert_eq!(s.active_index(), Some(0));
        assert!(s.set_tab_pinned(id, true));
        assert_eq!(s.selection(), before);
        assert!(s.activate_tab(0));
        assert!(s.activate_tab(id));
        assert_ne!(s.selection(), before);
        assert_eq!(s.active_id(), Some(id));
        assert!(s.tab_headers().any(|t| t.selected && t.id == id && t.pinned));
    }
}
