//! Internal preview link navigation: `#heading` anchors, relative document
//! links opened in tabs, and the "Back to previous position" history.
use super::{Document, Mode, State};
use nomder_core::{
    links::{self, LinkTarget},
    outline::headings,
    semantic_windows::Outline,
};
use rune::Tx;
use std::path::PathBuf;

const HISTORY_LIMIT: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    /// Normal, windowed or paged preview: page and vertical offset.
    Preview { page: Option<usize>, offset: f32 },
    /// Continuous view: source byte at the top of the viewport.
    Continuous { byte: u64 },
    /// The document was showing its source editor only.
    Editor,
}

#[derive(Clone, Debug)]
struct Visit {
    doc: u64,
    place: Place,
    continuous_view: bool,
}

#[derive(Default)]
pub(crate) struct LinkHistory {
    stack: Vec<Visit>,
}

/// A heading jump whose scroll is (re)issued when the target preview mounts.
#[derive(Clone, Debug)]
pub(crate) struct PendingAnchor {
    pub(crate) doc: u64,
    pub(crate) fragment: String,
}

fn continuous_screen(d: &Document) -> bool {
    d.large
        .as_ref()
        .and_then(|r| r.continuous.as_ref())
        .is_some_and(|r| r.engine.screen.is_some())
}

impl State {
    fn record_visit(&mut self) {
        let continuous_view = self.continuous_preview;
        let Some(visit) = self.active_doc().map(|d| {
            let place = if !d.mode.preview() {
                Place::Editor
            } else if continuous_screen(d) {
                let byte = d
                    .large
                    .as_ref()
                    .and_then(|r| r.continuous.as_ref())
                    .and_then(|r| r.engine.screen.as_ref())
                    .map_or(0, |s| s.anchor.byte);
                Place::Continuous { byte }
            } else {
                Place::Preview {
                    page: d.large.as_ref().map(|r| r.current),
                    offset: d
                        .reading_position
                        .snapshot
                        .as_ref()
                        .map_or(0., |s| s.position.offset[1]),
                }
            };
            Visit {
                doc: d.id,
                place,
                continuous_view,
            }
        }) else {
            return;
        };
        if self.link_history.stack.len() >= HISTORY_LIMIT {
            self.link_history.stack.remove(0);
        }
        self.link_history.stack.push(visit);
    }

    pub(crate) fn can_go_back_link(&self) -> bool {
        self.link_history
            .stack
            .iter()
            .any(|v| self.docs.iter().any(|d| d.id == v.doc))
    }

    /// Whether a destination is drawn as a clickable link in the preview.
    pub(crate) fn preview_link_target(url: &str) -> bool {
        !matches!(links::classify(url), LinkTarget::Unsupported)
    }

    /// Handle a preview link click. HTTP(S) keeps the existing browser path.
    pub(crate) fn follow_preview_link(&mut self, url: &str, tx: &mut Tx) {
        match links::classify(url) {
            LinkTarget::External(url) => {
                let _ = tx.open_url(&url);
            }
            LinkTarget::Anchor(fragment) => {
                let Some(id) = self.active_id() else { return };
                if self.resolve_heading(id, &fragment).is_some() {
                    self.record_visit();
                    self.jump_to_fragment(id, &fragment, tx);
                } else {
                    self.status = format!("No heading matches #{fragment}");
                }
            }
            LinkTarget::Document { path, fragment } => {
                self.open_linked_document(&path, fragment.as_deref(), tx);
            }
            LinkTarget::Unsupported => {
                self.status = "Only HTTP(S) links can be opened".into();
            }
        }
    }

    fn open_linked_document(&mut self, relative: &str, fragment: Option<&str>, tx: &mut Tx) {
        let Some(base) = self
            .active_doc()
            .and_then(|d| d.path.as_ref())
            .and_then(|p| p.parent())
            .map(PathBuf::from)
        else {
            self.status = format!("Save this document before opening relative links ({relative})");
            return;
        };
        let target = match links::resolve_document(&base, relative) {
            Ok(path) => path,
            Err(error) => {
                self.status = error;
                return;
            }
        };
        let current = self.active_doc().and_then(|d| d.path.clone());
        if current.as_ref() == Some(&target) {
            // The link names this same file: behave like an anchor.
            let Some(id) = self.active_id() else { return };
            match fragment {
                Some(fragment) if self.resolve_heading(id, fragment).is_none() => {
                    self.status = format!("No heading matches #{fragment}");
                }
                Some(fragment) => {
                    self.record_visit();
                    self.jump_to_fragment(id, fragment, tx);
                }
                None => {
                    self.record_visit();
                    self.show_preview(tx);
                    self.scroll_preview_top(id, tx);
                }
            }
            return;
        }
        self.record_visit();
        crate::ui::settings::open_files(self, std::slice::from_ref(&target), tx);
        let Some(id) = self
            .active_doc()
            .filter(|d| d.path.as_ref() == Some(&target))
            .map(|d| d.id)
        else {
            self.link_history.stack.pop();
            if self.status.is_empty() {
                self.status = format!("Could not open {relative}");
            }
            return;
        };
        self.show_preview(tx);
        match fragment {
            Some(fragment) => {
                if self.resolve_heading(id, fragment).is_some() {
                    self.jump_to_fragment(id, fragment, tx);
                } else {
                    let name = target
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    self.status = format!("No heading matches #{fragment} in {name}");
                }
            }
            None => self.scroll_preview_top(id, tx),
        }
    }

    fn show_preview(&mut self, tx: &mut Tx) {
        if self.active_doc().is_some_and(|d| !d.mode.preview()) {
            self.request_mode(Mode::Preview, tx);
        }
    }

    fn scroll_preview_top(&mut self, id: u64, tx: &mut Tx) {
        if self.active_id() != Some(id) {
            return;
        }
        self.pending_top = Some(id);
        if let Some(d) = self.docs.iter_mut().find(|d| d.id == id) {
            super::view_anchor::release_canonical_anchor(d);
        }
        self.apply_pending_top(id, tx);
        // A newly activated tab mounts its preview later and restores its own
        // saved position; re-apply the top after that.
        tx.after_presented(move |s: &mut State, _, tx| {
            if s.pending_top == Some(id) {
                s.apply_pending_top(id, tx);
                s.pending_top = None;
            }
        });
    }

    /// Re-apply a scroll-to-top once a newly activated preview has mounted.
    pub(crate) fn apply_pending_top(&mut self, id: u64, tx: &mut Tx) {
        if self.pending_top == Some(id) && self.active_id() == Some(id) {
            if self.active_doc().is_some_and(continuous_screen) {
                self.seek_continuous(0, None, tx);
            } else {
                tx.scroll_to_instant(format!("scroll-{id}"), 0., 0.);
            }
        }
    }

    /// Headings anchors can reach, in document order, with absolute source bytes.
    fn anchor_headings(&self, id: u64) -> Option<Vec<(u64, String)>> {
        let d = self.docs.iter().find(|d| d.id == id)?;
        if let Some(r) = d.large.as_ref() {
            if let Some(Outline::Complete(list)) =
                r.continuous.as_ref().and_then(|c| c.outline.as_ref())
            {
                return Some(list.iter().map(|h| (h.byte, h.title.to_string())).collect());
            }
            // Whole-file outline not indexed yet: read pages one at a time.
            let mut out = Vec::new();
            for page in r.pages.iter().copied().filter(|p| !p.literal) {
                let text = r.source.read_page(page).ok()?;
                out.extend(
                    headings(&text)
                        .into_iter()
                        .map(|h| (page.start + h.offset as u64, h.title)),
                );
            }
            return Some(out);
        }
        Some(
            d.outline
                .iter()
                .map(|h| (h.offset as u64, h.title.clone()))
                .collect(),
        )
    }

    fn resolve_heading(&self, id: u64, fragment: &str) -> Option<u64> {
        let list = self.anchor_headings(id)?;
        let index = links::find_heading(list.iter().map(|(_, t)| t.as_str()), fragment)?;
        Some(list[index].0)
    }

    /// Scroll the active document `id` to the heading named by `fragment`.
    fn jump_to_fragment(&mut self, id: u64, fragment: &str, tx: &mut Tx) -> bool {
        let Some(byte) = self.resolve_heading(id, fragment) else {
            return false;
        };
        if self.active_id() != Some(id) {
            return true;
        }
        self.show_preview(tx);
        if let Some(d) = self.docs.iter_mut().find(|d| d.id == id) {
            super::view_anchor::release_canonical_anchor(d);
        }
        if self.active_doc().is_some_and(continuous_screen) {
            if let Some(r) = self.active_doc_mut().and_then(|d| d.large.as_mut()) {
                r.find = None;
                r.invalidate_disk_find();
            }
            self.seek_continuous(byte, None, tx);
            return true;
        }
        if let Some(r) = self.active_doc().and_then(|d| d.large.as_ref()) {
            let page = r
                .pages
                .partition_point(|p| p.start <= byte)
                .saturating_sub(1);
            if page != r.current {
                let loaded = self
                    .docs
                    .iter_mut()
                    .find(|d| d.id == id)
                    .map(|d| d.load_reader_page(page));
                if let Some(Err(error)) = loaded {
                    self.status = error;
                    return true;
                }
                self.search_index = None;
            }
        }
        self.pending_anchor = Some(PendingAnchor {
            doc: id,
            fragment: fragment.to_owned(),
        });
        self.scroll_to_pending_heading(id, tx);
        // A freshly opened tab mounts its preview later; re-issue then.
        tx.after_presented(move |s: &mut State, _, tx| {
            if s.pending_anchor.as_ref().is_some_and(|p| p.doc == id) {
                s.scroll_to_pending_heading(id, tx);
                s.pending_anchor = None;
            }
        });
        true
    }

    fn scroll_to_pending_heading(&mut self, id: u64, tx: &mut Tx) {
        let Some(pending) = self.pending_anchor.clone().filter(|p| p.doc == id) else {
            return;
        };
        let Some(d) = self.docs.iter().find(|d| d.id == id) else {
            self.pending_anchor = None;
            return;
        };
        if !d.mode.preview() || continuous_screen(d) || self.active_id() != Some(id) {
            return;
        }
        let page_start = d
            .large
            .as_ref()
            .and_then(|r| r.pages.get(r.current))
            .map_or(0, |p| p.start);
        let Some(byte) = self.resolve_heading(id, &pending.fragment) else {
            self.pending_anchor = None;
            return;
        };
        let local = byte.saturating_sub(page_start) as usize;
        let d = self.docs.iter().find(|d| d.id == id).unwrap();
        if let Some(index) = d.outline.iter().position(|h| h.offset == local) {
            crate::ui::preview::scroll_heading_to_top(tx, id, index);
        } else if d.large.is_some() {
            self.status = "This heading is not shown in the paged preview.".into();
            self.pending_anchor = None;
        }
    }

    /// Called when a preview viewport mounts.
    pub(crate) fn apply_pending_anchor(&mut self, id: u64, tx: &mut Tx) {
        if self.pending_anchor.as_ref().is_some_and(|p| p.doc == id) {
            self.scroll_to_pending_heading(id, tx);
        }
    }

    /// Return to the position recorded before the latest internal link jump.
    pub(crate) fn back_link(&mut self, tx: &mut Tx) -> bool {
        self.pending_anchor = None;
        while let Some(visit) = self.link_history.stack.pop() {
            let Some(index) = self.docs.iter().position(|d| d.id == visit.doc) else {
                continue;
            };
            self.select_existing(Some(visit.doc));
            if let Err(error) = self.hydrate_tab(index) {
                self.status = error;
                return true;
            }
            self.continuous_preview = visit.continuous_view;
            let id = visit.doc;
            match visit.place {
                Place::Editor => {
                    if self
                        .active_doc()
                        .is_some_and(|d| d.mode != Mode::Editor && d.large.is_none())
                    {
                        self.request_mode(Mode::Editor, tx);
                    }
                }
                Place::Continuous { byte } => {
                    if self.active_doc().is_some_and(continuous_screen) {
                        self.seek_continuous(byte, None, tx);
                    }
                }
                Place::Preview { page, offset } => {
                    self.show_preview(tx);
                    if let Some(page) = page
                        && let Some(d) = self.docs.iter_mut().find(|d| d.id == id)
                        && d.large.as_ref().is_some_and(|r| r.current != page)
                        && let Err(error) = d.load_reader_page(page)
                    {
                        self.status = error;
                    }
                    let key = format!("scroll-{id}");
                    tx.scroll_to_instant(key.clone(), 0., offset);
                    tx.after_presented(move |s: &mut State, _, tx| {
                        if s.active_id() == Some(id) {
                            tx.scroll_to_instant(key.clone(), 0., offset);
                        }
                    });
                }
            }
            self.status.clear();
            self.reveal_active_tab(tx);
            return true;
        }
        false
    }
}
