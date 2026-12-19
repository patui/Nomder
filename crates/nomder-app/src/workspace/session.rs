use super::{Mode, State};
use nomder_core::session::{Snapshot, Tab, Target, View};
use rune::Tx;
use std::time::Duration;

impl State {
    pub(crate) fn restore_session(&mut self) {
        self.reserve_untitled_numbers();
        if !self.session.has_saved_snapshot() {
            return;
        }
        let snapshot = self.session.snapshot().clone();
        let recovered = self.active_doc().map(|d| d.id).filter(|&id| id != 0);
        // The built-in Welcome tab is a first-run document, not a session entry.
        self.docs.retain(|d| d.id != 0);
        self.active = recovered
            .and_then(|id| self.docs.iter().position(|d| d.id == id))
            .unwrap_or(0);
        if snapshot.tabs().is_empty() {
            return;
        }
        let prior_status = std::mem::take(&mut self.status);
        // Recover drafts first, then reuse those tabs when the disk path matches.
        // Resolve aliases once and only move entries that were opened successfully.
        let mut ordered = 0;
        let mut selected = None;
        let mut missed = 0;
        for (slot, tab) in snapshot.tabs().iter().enumerate() {
            match &tab.target {
                Target::Named(path) => {
                    self.open_batch(std::slice::from_ref(path), false);
                    if !self.status.is_empty() {
                        missed += 1;
                        continue;
                    }
                }
                Target::Untitled(key) => {
                    if let Some(index) = self
                        .docs
                        .iter()
                        .position(|d| d.untitled.is_some_and(|t| t.id == key.id))
                    {
                        self.active = index;
                    } else {
                        self.add_untitled(Some(*key));
                    }
                }
            }
            let d = &mut self.docs[self.active];
            d.pinned = tab.pinned;
            if d.large.is_none() {
                d.mode = match tab.view {
                    View::Preview if d.draft_key.is_some() => Mode::Editor,
                    View::Preview => Mode::Preview,
                    View::Editor => Mode::Editor,
                    View::Split => Mode::Split,
                };
                if d.draft_key.is_none() {
                    // Prefer the position written alongside the recovered draft text.
                    // Rune clamps both out-of-bounds and mid-character offsets.
                    d.edit.set_caret(tab.caret as usize);
                    d.session_caret = (d.edit.focus > 0).then_some(d.edit.focus);
                }
            }
            if snapshot.active() == Some(slot) {
                selected = Some(self.docs[self.active].id);
            }
            if self.active >= ordered {
                self.docs[ordered..=self.active].rotate_right(1);
                ordered += 1;
            }
        }
        self.docs.sort_by_key(|d| !d.pinned);
        self.active = selected
            .or(recovered)
            .and_then(|id| self.docs.iter().position(|doc| doc.id == id))
            .unwrap_or(0);
        self.status = if !prior_status.is_empty() {
            prior_status
        } else if missed != 0 {
            format!("{missed} previous tab(s) could not be reopened.")
        } else {
            String::new()
        };
    }

    pub(crate) fn persist_session(&mut self) {
        if !self.session.has_saved_snapshot()
            && self.docs.len() == 1
            && self.docs[0].id == 0
            && tab_target(&self.docs[0]).is_none()
        {
            // Do not mark an unclosed first-run Welcome tab as dismissed.
            return;
        }
        let snapshot = Snapshot::new(
            self.docs.iter().filter_map(|d| {
                Some(Tab {
                    target: tab_target(d)?,
                    view: match d.mode {
                        Mode::Preview => View::Preview,
                        Mode::Editor => View::Editor,
                        Mode::Split => View::Split,
                    },
                    caret: d.edit.focus as u32,
                    pinned: d.pinned,
                })
            }),
            self.active_doc().and_then(tab_target).as_ref(),
        );
        if let Err(err) = self.session.save(snapshot) {
            eprintln!("nomder: could not save open tabs: {err}");
        }
    }

    /// A restored tab gets a one-time reveal after its wrapped source has been laid out.
    pub(crate) fn reveal_session_caret(&mut self, tx: &mut Tx) {
        let Some(d) = self.active_doc_mut() else {
            return;
        };
        if !d.mode.editor() {
            return;
        }
        let Some(caret) = d.session_caret else {
            return;
        };
        if d.edit.focus != caret {
            d.session_caret = None;
            return;
        }
        if let Some(layout) = d.scroll_sync.source.snapshot()
            && d.scroll_sync.source.is_wrap_settled()
        {
            let y = (layout.y_for_byte(caret) + layout.pad_y() - 55.).max(0.);
            tx.scroll_to_instant(format!("editor-scroll-{}", d.id), 0., y);
            d.session_caret = None;
        } else {
            tx.wake_after(Duration::from_millis(50));
        }
    }
}

fn tab_target(d: &super::Document) -> Option<Target> {
    d.path
        .clone()
        .map(Target::Named)
        .or_else(|| d.untitled.map(Target::Untitled))
}
