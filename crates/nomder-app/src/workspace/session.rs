use super::{Document, Mode, PreviewLayout, State};
use nomder_core::session::{Reading, Snapshot, Tab, Target, View};
use rune::Tx;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, UNIX_EPOCH},
};

/// A named file that could not be reopened, not a document or an editable buffer.
pub(crate) struct UnavailableTab {
    /// Number of stored, live tabs before this entry.
    before: usize,
    tab: Tab,
}

impl State {
    pub(crate) fn restore_session(&mut self) {
        self.reserve_untitled_numbers();
        if let Some(message) = self.session.load_error() {
            self.session_warning = Some(message.into());
        }
        if !self.session.has_saved_snapshot() {
            return;
        }
        let snapshot = self.session.snapshot().clone();
        self.unavailable_tabs.clear();
        let recovered = self.active_doc().map(|d| d.id).filter(|&id| id != 0);
        // The built-in Welcome tab is a first-run document, not a session entry.
        self.docs.retain(|d| d.id != 0);
        let selected = recovered.or_else(|| self.docs.first().map(|d| d.id));
        self.select_existing(selected);
        if snapshot.tabs().is_empty() {
            return;
        }
        let prior_status = std::mem::take(&mut self.status);
        if self.session.expanded() {
            let active = self.restore_expanded(&snapshot);
            self.finish_restoring(active, recovered, prior_status);
            return;
        }
        // Recover drafts first, then reuse those tabs when the disk path matches.
        // Resolve aliases once and only move entries that were opened successfully.
        let mut ordered = 0;
        let mut selected = None;

        for (slot, tab) in snapshot.tabs().iter().enumerate() {
            match &tab.target {
                Target::Named(path) => {
                    if !self.restore_named_header(path) {
                        self.unavailable_tabs.push(UnavailableTab {
                            before: ordered,
                            tab: tab.clone(),
                        });
                        continue;
                    }
                }
                Target::Untitled(key) => {
                    if let Some(index) = self
                        .docs
                        .iter()
                        .position(|d| d.untitled.is_some_and(|t| t.id == key.id))
                    {
                        self.select_existing(Some(self.docs[index].id));
                    } else if self
                        .drafts
                        .as_ref()
                        .is_some_and(|store| store.was_closed(key.id))
                    {
                        continue;
                    } else {
                        self.add_untitled(Some(*key));
                    }
                }
            }
            let index = self.active_index().expect("session tab was restored");
            apply_tab(&mut self.docs[index], tab);
            if snapshot.active() == Some(slot) {
                selected = Some(self.docs[index].id);
            }
            if index >= ordered {
                self.docs[ordered..=index].rotate_right(1);
                ordered += 1;
            }
        }
        self.finish_restoring(selected, recovered, prior_status);
    }

    fn finish_restoring(&mut self, selected: Option<u64>, recovered: Option<u64>, prior_status: String) {
        self.docs.sort_by_key(|d| !d.pinned);
        let selected = selected.or(recovered).or_else(|| self.docs.first().map(|d| d.id));
        self.select_existing(selected);
        self.hydrate_active();
        if self.status.is_empty() {
            if !prior_status.is_empty() {
                self.status = prior_status;
            } else if !self.unavailable_tabs.is_empty() {
                self.status = self.unavailable_tab_message();
            }
        }
    }

    // Retain the current unavailable-tab policy for missing/non-regular files.
    // canonicalize/metadata do not open Markdown payloads or allocate editors.
    fn restore_named_header(&mut self, requested: &Path) -> bool {
        let Ok(path) = fs::canonicalize(requested) else { return false };
        if !nomder_core::files::markdown_path(&path)
            || !fs::metadata(&path).is_ok_and(|m| m.is_file())
        {
            return false;
        }
        // Reuse any already-recovered editor. Never turn a draft into a cold row.
        if let Some(id) = self.docs.iter().find(|d| d.path.as_ref() == Some(&path)).map(|d| d.id) {
            self.select_existing(Some(id));
        } else {
            let id = self.next_id;
            self.next_id += 1;
            self.docs.push(Document::dormant(id, path));
            self.select_existing(Some(id));
        }
        true
    }

    pub(crate) fn has_unavailable_tabs(&self) -> bool {
        !self.unavailable_tabs.is_empty()
    }

    fn unavailable_tab_message(&self) -> String {
        format!(
            "{} previous tab(s) unavailable. Use ⋮ → Retry Unavailable Tabs.",
            self.unavailable_tabs.len()
        )
    }

    /// A normal Open also consumes the deferred entry, so closing that document
    /// later does not restore it again. Do not replace a live document's view
    /// state merely because an alias resolves to a file that is already open.
    pub(super) fn claim_unavailable(&mut self, requested: &Path, new: bool) {
        let Some(i) = self.active_index() else { return };
        let d = &self.docs[i];
        let Some(slot) = self.unavailable_tabs.iter().position(|entry| {
            matches!(&entry.tab.target, Target::Named(path)
                if path == requested || d.path.as_ref() == Some(path))
        }) else {
            return;
        };
        let UnavailableTab { before, tab } = self.unavailable_tabs.remove(slot);
        if new {
            let mut d = self.docs.remove(i);
            apply_tab(&mut d, &tab);
            let index = self
                .docs
                .iter()
                .enumerate()
                .filter(|(_, d)| tab_target(d).is_some())
                .nth(before)
                .map_or(self.docs.len(), |(i, _)| i);
            self.docs.insert(index, d);
            self.docs.sort_by_key(|d| !d.pinned);
            let active = self.active_index().expect("reinserted the active tab");
            let rank = self.docs[..active]
                .iter()
                .filter(|d| tab_target(d).is_some())
                .count();
            for (n, entry) in self.unavailable_tabs.iter_mut().enumerate() {
                if rank < entry.before || (rank == entry.before && n >= slot) {
                    entry.before += 1;
                }
            }
        }
    }

    pub(super) fn before_tab_closed(&mut self, index: usize) {
        if self.unavailable_tabs.is_empty() {
            return;
        }
        let Some(target) = tab_target(&self.docs[index]) else {
            return;
        };
        self.unavailable_tabs
            .retain(|entry| entry.tab.target != target);
        let rank = self.docs[..index]
            .iter()
            .filter(|d| tab_target(d).is_some())
            .count();
        for entry in &mut self.unavailable_tabs {
            if rank < entry.before {
                entry.before -= 1;
            }
        }
    }

    pub(crate) fn retry_unavailable_tabs(&mut self, tx: &mut Tx) {
        let active = self.active_id();
        let paths = self
            .unavailable_tabs
            .iter()
            .filter_map(|entry| match &entry.tab.target {
                Target::Named(path) => Some(path.clone()),
                Target::Untitled(_) => None,
            })
            .collect::<Vec<PathBuf>>();
        let mut first_reopened = None;
        for path in &paths {
            let prior = self.next_id;
            self.open_batch(std::slice::from_ref(path), false);
            if self.status.is_empty() {
                self.claim_unavailable(path, self.next_id != prior);
                first_reopened = first_reopened.or_else(|| self.active_doc().map(|d| d.id));
            }
        }
        let selected = active.or(first_reopened).or_else(|| self.docs.first().map(|d| d.id));
        self.select_existing(selected);
        let reopened = paths.len() - self.unavailable_tabs.len();
        self.status = if self.has_unavailable_tabs() {
            self.unavailable_tab_message()
        } else {
            format!("Reopened {reopened} previous tab(s).")
        };
        self.persist_session();
        self.reveal_active_tab(tx);
    }

    pub(crate) fn forget_unavailable_tabs(&mut self) {
        let count = self.unavailable_tabs.len();
        self.unavailable_tabs.clear();
        self.status = format!("Forgot {count} unavailable tab(s). No files were removed.");
        self.persist_session();
    }

    /// Whether a visible save warning changed; callers may use this to redraw.
    pub(crate) fn persist_session(&mut self) -> bool {
        if !self.session.has_saved_snapshot()
            && self.docs.len() == 1
            && self.docs[0].id == 0
            && tab_target(&self.docs[0]).is_none()
        {
            // Do not mark an unclosed first-run Welcome tab as dismissed.
            return false;
        }
        let mut tabs: Vec<_> = self
            .docs
            .iter()
            .filter_map(|d| {
                Some(Tab {
                    target: tab_target(d)?,
                    view: match d.mode {
                        Mode::Preview => View::Preview,
                        // Existing session versions restore Live Edit safely to Source.
                        Mode::Editor | Mode::Live => View::Editor,
                        Mode::Split => View::Split,
                    },
                    caret: d.saved_caret(),
                    pinned: d.pinned,
                    reading: saved_reading(d),
                    continuous: d.reading_position.continuous.filter(|_| d.path.is_some() && d.mode == Mode::Preview),
                })
            })
            .collect();
        if !self.unavailable_tabs.is_empty() {
            let live: std::collections::HashSet<_> =
                tabs.iter().map(|tab| tab.target.clone()).collect();
            let mut inserted = 0;
            for entry in &self.unavailable_tabs {
                if !live.contains(&entry.tab.target) {
                    let slot = (entry.before + inserted).min(tabs.len());
                    tabs.insert(slot, entry.tab.clone());
                    inserted += 1;
                }
            }
        }
        let snapshot = Snapshot::new(
            tabs.into_iter(),
            self.active_index().and_then(|i| tab_target(&self.docs[i])).as_ref(),
        );
        let warning = self
            .session
            .save(snapshot)
            .err()
            .map(|err| {
                if self.session.load_error().is_some() {
                    err
                } else {
                    format!("Open tabs may not be restored: {err}")
                }
            });
        if self.session_warning != warning {
            if let Some(err) = &warning {
                crate::diag_eprintln!("nomder: {err}");
            }
            self.session_warning = warning;
            return true;
        }
        false
    }

    /// Restore only the visible document. Keep the provisional first screen
    /// while the existing bounded disk index finds the saved page.
    pub(crate) fn restore_session_reading(&mut self, tx: &mut Tx) -> bool {
        let continuous = self.continuous_preview;
        let Some(d) = self.active_doc_mut().filter(|d| d.mode.preview()) else {
            return false;
        };
        if continuous && d.reading_position.resume_continuous {
            // Let the exact source bookmark win; keep the legacy page record
            // until successful entry, in case this reader cannot resume it.
            return false;
        }
        let Some(reading) = d.reading_position.session else {
            return false;
        };
        if let Some(start) = reading.page_start {
            let Some(reader) = d.large.as_ref().filter(|_| same_source(d, reading)) else {
                d.reading_position.session = None;
                return false;
            };
            if reader.pages[reader.current].start != start {
                if reader.worker.is_some() {
                    return false;
                }
                let index = reader.pages.binary_search_by_key(&start, |page| page.start);
                if let Ok(index) = index
                    && d.load_reader_page(index).is_ok()
                {
                    tx.wake_after(Duration::from_millis(32));
                    return true;
                }
                d.reading_position.session = None;
                return false;
            }
        } else {
            if d.large.is_some() {
                d.reading_position.session = None;
            }
            // Ordinary previews resume from their actual mount/layout report,
            // including those first activated long after the window starts.
            return false;
        }

        // A different disk page can have exactly the same extent and offset,
        // so Rune need not emit another observer report after its commit.
        let id = d.id;
        let revision = d.preview_revision;
        tx.read_scroll_offset(format!("scroll-{id}"), move |s: &mut State, pos, tx| {
            tx.live_only();
            let Some(d) = s.active_doc_mut().filter(|d| {
                d.id == id
                    && d.preview_revision == revision
                    && d.reading_position.session == Some(reading)
            }) else {
                return;
            };
            let layout = d.reading_position.snapshot.as_ref().map(|s| s.layout);
            if let Some(pos) = pos {
                d.apply_session_reading(pos, layout, tx);
            }
        });
        false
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
        if d.editor().focus != caret {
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

impl Document {
    pub(crate) fn apply_session_reading(
        &mut self,
        pos: rune::ScrollPos,
        layout: Option<PreviewLayout>,
        tx: &mut Tx,
    ) {
        let Some(reading) = self.reading_position.session else {
            return;
        };
        if pos.viewport[1] <= 0. || !self.mode.preview() {
            return;
        }
        if let Some(start) = reading.page_start {
            let Some(reader) = self.large.as_ref().filter(|_| same_source(self, reading)) else {
                self.reading_position.session = None;
                return;
            };
            if reader.pages[reader.current].start != start {
                return;
            }
        } else if self.large.is_some() {
            self.reading_position.session = None;
            return;
        }
        self.reading_position.session = None;
        if pos.offset[1] > 0.5 || pos.max[1] <= 0.5 || reading.offset_q == 0 {
            return;
        }
        let unchanged = same_source(self, reading);
        if unchanged
            && let Some(anchor) = reading
                .anchor
                .and_then(|anchor| crate::ui::reading_position::restore_anchor(self, anchor))
        {
            tx.scroll_to_anchor(anchor);
            return;
        }
        let same_layout = layout.is_none_or(|layout| reading.layout == layout_code(layout));
        let target = if unchanged
            && same_layout
            && points_q(pos.viewport[0]).abs_diff(reading.width_q) < 2
        {
            reading.offset_q as f32 / 4.
        } else {
            reading.fraction as f32 / 1_000_000. * pos.max[1]
        };
        tx.scroll_to_instant(
            format!("scroll-{}", self.id),
            0.,
            target.clamp(0., pos.max[1]),
        );
    }
}

pub(super) fn apply_tab(d: &mut Document, tab: &Tab) {
    d.pinned = tab.pinned;
    d.reading_position.session = tab.reading;
    d.reading_position.continuous = tab.continuous;
    d.reading_position.resume_continuous = tab.continuous.is_some();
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
            d.set_saved_caret(tab.caret);
        }
    }
}

fn tab_target(d: &super::Document) -> Option<Target> {
    d.path
        .clone()
        .map(Target::Named)
        .or_else(|| d.untitled.map(Target::Untitled))
}

fn points_q(n: f32) -> u32 {
    (n.max(0.) * 4.).round() as u32
}

fn layout_code(layout: PreviewLayout) -> u8 {
    match layout {
        PreviewLayout::Markdown { github, split } => u8::from(github) | (u8::from(split) << 1),
        PreviewLayout::Literal => 4,
        PreviewLayout::DiskMatch => 5,
    }
}

fn source_identity(d: &Document) -> (u64, u64) {
    let time = d
        .modified
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .and_then(|t| u64::try_from(t.as_nanos()).ok())
        .unwrap_or_default();
    if d.large.is_some() {
        return (d.len, time);
    }
    // Mix three bounded samples to distinguish drafts and same-length editor
    // changes without scanning/storing source text on each persistence tick.
    let source = d.preview_source().as_bytes();
    let mut stamp = 0xcbf29ce484222325u64 ^ time;
    for i in [
        0,
        source.len().saturating_sub(96) / 2,
        source.len().saturating_sub(96),
    ] {
        for &b in &source[i..(i + 96).min(source.len())] {
            stamp = (stamp ^ u64::from(b)).wrapping_mul(0x100000001b3);
        }
    }
    (source.len() as u64, stamp)
}

fn same_source(d: &Document, r: Reading) -> bool {
    r.source_stamp != 0 && source_identity(d) == (r.file_len, r.source_stamp)
}

pub(super) fn saved_reading(d: &Document) -> Option<Reading> {
    if let Some(pending) = d.reading_position.session {
        return Some(pending);
    }
    let page = d
        .large
        .as_ref()
        .and_then(|r| r.pages.get(r.current))
        .map(|page| page.start);
    let value = d
        .reading_position
        .snapshot
        .as_ref()
        .filter(|s| s.page == d.large.as_ref().map(|r| r.current));
    let offset_q = value.map_or(0, |s| points_q(s.position.offset[1]));
    if offset_q <= 2 && d.large.as_ref().is_none_or(|r| r.current == 0) {
        return None;
    }
    let (file_len, mut source_stamp) = source_identity(d);
    let matching_revision = value.is_some_and(|s| s.revision == d.preview_revision);
    if !matching_revision && d.large.is_none() {
        source_stamp = 0
    }
    Some(Reading {
        offset_q,
        width_q: value.map_or(0, |s| points_q(s.position.viewport[0])),
        fraction: value.map_or(0, |s| {
            ((s.position.offset[1] / s.position.max[1].max(1.)).clamp(0., 1.) * 1_000_000.).round()
                as u32
        }),
        layout: value.map_or(0, |s| layout_code(s.layout)),
        file_len,
        source_stamp,
        page_start: page,
        anchor: if matching_revision {
            value
                .and_then(|s| s.anchor.as_ref())
                .and_then(|a| crate::ui::reading_position::portable_anchor(d, a))
        } else {
            None
        },
    })
}
