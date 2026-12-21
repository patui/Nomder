use super::{Document, Mode, PreviewLayout, State};
use nomder_core::session::{Reading, Snapshot, Tab, Target, View};
use rune::Tx;
use std::time::{Duration, UNIX_EPOCH};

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
                    } else if self.drafts.as_ref().is_some_and(|store| store.was_closed(key.id)) {
                        continue;
                    } else {
                        self.add_untitled(Some(*key));
                    }
                }
            }
            let d = &mut self.docs[self.active];
            d.pinned = tab.pinned;
            d.reading_position.session = tab.reading;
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
                    reading: saved_reading(d),
                })
            }),
            self.active_doc().and_then(tab_target).as_ref(),
        );
        if let Err(err) = self.session.save(snapshot) {
            eprintln!("nomder: could not save open tabs: {err}");
        }
    }

    /// Restore only the visible document. Keep the provisional first screen
    /// while the existing bounded disk index finds the saved page.
    pub(crate) fn restore_session_reading(&mut self, tx: &mut Tx) -> bool {
        let Some(d) = self.active_doc_mut().filter(|d| d.mode.preview()) else {
            return false;
        };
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

fn saved_reading(d: &Document) -> Option<Reading> {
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
