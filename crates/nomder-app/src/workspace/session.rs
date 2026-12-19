use super::{Mode, State};
use nomder_core::session::{Snapshot, Tab, Target, View};
use rune::Tx;
use std::time::Duration;

impl State {
    pub(crate) fn restore_session(&mut self) {
        self.reserve_untitled_numbers();
        let snapshot = self.session.snapshot().clone();
        if snapshot.tabs().is_empty() {
            return;
        }
        let recovered = (self.docs[self.active].id != 0).then_some(self.docs[self.active].id);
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
        if ordered != 0 {
            self.docs.retain(|doc| doc.id != 0);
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
            tab_target(&self.docs[self.active]).as_ref(),
        );
        if let Err(err) = self.session.save(snapshot) {
            eprintln!("nomder: could not save open tabs: {err}");
        }
    }

    /// A restored tab gets a one-time reveal after its wrapped source has been laid out.
    pub(crate) fn reveal_session_caret(&mut self, tx: &mut Tx) {
        let d = &mut self.docs[self.active];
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
