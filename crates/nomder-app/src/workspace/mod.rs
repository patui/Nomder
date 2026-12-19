mod autosave;
pub(crate) mod commands;
mod document;
mod file_watch;
mod pinned;
mod preview_search;
pub(crate) use preview_search::Hits;
mod session;
mod split_scroll;
mod untitled;

pub(crate) use document::{Document, WINDOWED_PREVIEW_BYTES};
use nomder_core::files::{MAX_BYTES, MAX_READING_BYTES, markdown_path, read_disk, read_document};
use rune::{PointerPress, TextEdit};
pub(crate) use split_scroll::BlockId;
use std::{collections::HashSet, fs, path::PathBuf, time::Instant};

const LARGE_TOTAL_BYTES: u64 = 2 * MAX_READING_BYTES;
const LARGE_BUDGET: &str = "Large-file reading limit reached (128 MiB across open large files). Close a large tab and retry.";
const INTRO: &str = include_str!("../../../../Welcome.md");

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    Editor,
    Split,
    #[default]
    Preview,
}
impl Mode {
    pub fn editor(self) -> bool {
        self != Self::Preview
    }
    pub fn preview(self) -> bool {
        self != Self::Editor
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Close {
    Tab(u64),
    Window,
}

pub(crate) struct State {
    pub(crate) docs: Vec<Document>,
    pub(crate) active: usize,
    pub(crate) next_id: u64,
    pub(crate) next_untitled: u64,
    pub(crate) query: TextEdit,
    pub(crate) dark: bool,
    pub(crate) outline: bool,
    pub(crate) menu: bool,
    #[cfg(any(target_os = "windows", test))]
    pub(crate) association_panel: Option<crate::ui::file_associations::Panel>,
    pub(crate) recent_menu: bool,
    pub(crate) recent: nomder_core::recent::Recent,
    pub(crate) session: nomder_core::session::Session,
    pub(crate) window_geometry: nomder_core::window_geometry::Store,
    pub(crate) autosave: bool,
    pub(crate) drafts: Option<nomder_core::drafts::Drafts>,
    pub(crate) hovered_tab: Option<u64>,
    pub(crate) tab_drag: crate::ui::tab_drag::TabDrag,
    pub(crate) tab_context: Option<(u64, PointerPress)>,
    pub(crate) find_open: bool,
    pub(crate) pending_close: Option<Close>,
    pub(crate) status: String,
    pub(crate) search_index: Option<usize>,
    pub(crate) preview_search: preview_search::PreviewSearch,
    pub(crate) last_query: String,
    pub(crate) last_check: Instant,
    pub(crate) file_watch: Option<file_watch::FileWatch>,
    pub(crate) math: rune_kit::math::Client,
    pub(crate) images: Option<std::rc::Rc<rune::ImageCache>>,
    pub(crate) image_handles:
        std::rc::Rc<std::cell::RefCell<std::collections::HashMap<PathBuf, rune::Image>>>,
    pub(crate) images_ready: usize,
    pub(crate) remote_images: std::rc::Rc<std::cell::RefCell<crate::remote_images::RemoteImages>>,
    pub(crate) remote_images_enabled: bool,
}
impl Default for State {
    fn default() -> Self {
        Self {
            docs: vec![Document::new(0, None, INTRO.into(), None, 0)],
            active: 0,
            next_id: 1,
            next_untitled: 1,
            query: TextEdit::new(""),
            dark: false,
            outline: false,
            menu: false,
            #[cfg(any(target_os = "windows", test))]
            association_panel: None,
            recent_menu: false,
            recent: Default::default(),
            session: Default::default(),
            window_geometry: Default::default(),
            autosave: false,
            drafts: None,
            hovered_tab: None,
            tab_drag: Default::default(),
            tab_context: None,
            find_open: false,
            pending_close: None,
            status: String::new(),
            search_index: None,
            preview_search: Default::default(),
            last_query: String::new(),
            last_check: Instant::now(),
            file_watch: None,
            math: rune_kit::math::Client::default(),
            images: None,
            image_handles: Default::default(),
            images_ready: 0,
            remote_images: Default::default(),
            remote_images_enabled: true,
        }
    }
}
impl State {
    pub(crate) fn active_doc(&self) -> Option<&Document> {
        self.docs.get(self.active)
    }

    pub(crate) fn active_doc_mut(&mut self) -> Option<&mut Document> {
        self.docs.get_mut(self.active)
    }

    pub(crate) fn reveal_active_tab(&self, tx: &mut rune::Tx) {
        if let Some(doc) = self.active_doc() {
            tx.scroll_into_view(format!("tab-{}", doc.id));
        }
    }

    pub(crate) fn open(&mut self, paths: &[PathBuf]) {
        self.open_batch(paths, true);
    }

    fn open_batch(&mut self, paths: &[PathBuf], remember: bool) {
        self.status.clear();
        let mut errors = 0;
        let mut recent_changed = false;
        for p in paths {
            let path = match fs::canonicalize(p) {
                Ok(p) => p,
                Err(e) => {
                    errors += 1;
                    self.status = format!("{}: {e}", p.display());
                    continue;
                }
            };
            if !markdown_path(&path) {
                errors += 1;
                self.status = format!("{}: Choose a Markdown or text file", p.display());
                continue;
            }
            if let Some(i) = self
                .docs
                .iter()
                .position(|d| d.path.as_ref() == Some(&path))
            {
                self.active = i;
                recent_changed |= remember && self.recent.remember(&path);
                continue;
            }
            let large_used: u64 = self.docs.iter().map(|d| large_size(d.len)).sum();
            match read_document(&path) {
                Ok(disk) if large_used + large_size(disk.len) <= LARGE_TOTAL_BYTES => {
                    recent_changed |= remember && self.recent.remember(&path);
                    self.tab_drag.cancel();
                    self.docs
                        .push(Document::from_disk(self.next_id, path, disk));
                    self.next_id += 1;
                    self.active = self.docs.len() - 1;
                }
                Ok(_) => {
                    errors += 1;
                    self.status = LARGE_BUDGET.into();
                }
                Err(e) => {
                    errors += 1;
                    self.status = format!("{}: {e}", path.display());
                }
            }
        }
        if errors > 1 {
            self.status = format!(
                "{errors} files could not be opened. Last error: {}",
                self.status
            );
        }
        self.search_index = None;
        if recent_changed {
            self.persist_recent();
        }
        self.sync_file_watch();
    }
    pub(crate) fn move_tab(&mut self, id: u64, to: usize) -> bool {
        let Some(from) = self.docs.iter().position(|doc| doc.id == id) else {
            return false;
        };
        if from == to || to >= self.docs.len() || self.docs[from].pinned != self.docs[to].pinned {
            return false;
        }
        let active = self.docs[self.active].id;
        let doc = self.docs.remove(from);
        self.docs.insert(to, doc);
        self.active = self.docs.iter().position(|doc| doc.id == active).unwrap();
        true
    }

    pub(crate) fn close(&mut self, i: usize) {
        if i >= self.docs.len() {
            return;
        }
        if self.hovered_tab == Some(self.docs[i].id) {
            self.hovered_tab = None;
        }
        self.tab_drag.forget(self.docs[i].id);
        let closed = self.docs.remove(i);
        if self.tab_context.is_some_and(|(id, _)| id == closed.id) {
            self.tab_context = None;
        }
        self.image_handles.borrow_mut().clear();
        if i < self.active {
            self.active -= 1;
        }
        self.active = self.active.min(self.docs.len().saturating_sub(1));
        self.search_index = None;
        if self.docs.is_empty() {
            self.find_open = false;
            self.query = rune::TextEdit::new("");
        }
        self.sync_file_watch();
        if self.docs.is_empty() || closed.id == 0 {
            self.persist_session();
        }
    }
    // A pin guards against bulk actions, not an explicit close or window exit.
    // Filter before attempting autosave: preserving the tab must not write it.
    fn group_close_candidate(&self, selected: usize, right_only: bool, i: usize) -> bool {
        i != selected && (!right_only || i > selected) && !self.docs[i].pinned
    }
    pub(crate) fn can_close_group(&self, selected: usize, right_only: bool) -> bool {
        (0..self.docs.len()).any(|i| self.group_close_candidate(selected, right_only, i))
    }
    pub(crate) fn close_group(&mut self, selected: usize, right_only: bool) {
        let mut skipped = 0;
        for i in (0..self.docs.len()).rev() {
            if !self.group_close_candidate(selected, right_only, i) {
                continue;
            }
            if self.docs[i].dirty() && !(self.autosave && self.auto_commit(i)) {
                skipped += 1;
            } else {
                self.close(i);
            }
        }
        self.status = if skipped > 0 {
            format!("Kept {skipped} tab(s) with unsaved changes.")
        } else {
            String::new()
        };
    }
    #[cfg(not(test))]
    pub(crate) fn start_file_watch(&mut self, wake: rune::Waker) {
        if !std::env::var("NOMDER_FILE_WATCH").is_ok_and(|v| v == "0") {
            self.file_watch = file_watch::FileWatch::start(wake);
            self.sync_file_watch();
        }
    }

    pub(crate) fn sync_file_watch(&self) {
        if let Some(watch) = &self.file_watch {
            watch.set_paths(self.docs.iter().filter_map(|d| d.path.as_deref()));
        }
    }

    pub(crate) fn refresh_watched(&mut self, paths: &HashSet<PathBuf>) -> bool {
        !paths.is_empty() && self.refresh_inner(Refresh::Notice(paths))
    }

    pub(crate) fn refresh_polling_except(&mut self, paths: &HashSet<PathBuf>) -> bool {
        if paths.is_empty() {
            self.refresh(false)
        } else {
            self.refresh_inner(Refresh::Poll(paths))
        }
    }

    pub(crate) fn refresh(&mut self, force: bool) -> bool {
        self.refresh_inner(if force {
            Refresh::Manual
        } else {
            Refresh::Periodic
        })
    }

    fn refresh_inner(&mut self, reason: Refresh<'_>) -> bool {
        let manual = matches!(reason, Refresh::Manual);
        let verify_contents = manual || matches!(reason, Refresh::Notice(_));
        let mut changed = false;
        let mut large_used: u64 = self.docs.iter().map(|d| large_size(d.len)).sum();
        for d in &mut self.docs {
            let Some(p) = &d.path else { continue };
            match reason {
                Refresh::Notice(paths) if !paths.contains(p) => continue,
                Refresh::Poll(deferred) if deferred.contains(p) => continue,
                _ => {}
            }
            let editing = d.dirty() || (!manual && d.edit.preedit().is_some());
            let meta = fs::metadata(p).ok();
            if !verify_contents
                && !d.disk_changed
                && meta
                    .as_ref()
                    .is_some_and(|m| m.modified().ok() == d.modified && m.len() == d.len)
            {
                continue;
            }
            // Do not re-read a big file every poll while the reading budget is full.
            let other_large = large_used - large_size(d.len);
            if !editing
                && meta.as_ref().is_some_and(|m| {
                    m.len() <= MAX_READING_BYTES
                        && other_large + large_size(m.len()) > LARGE_TOTAL_BYTES
                })
            {
                if manual || !d.disk_changed {
                    self.status = LARGE_BUDGET.into();
                    changed = true;
                }
                d.disk_changed = true;
                continue;
            }
            let result = if editing {
                read_disk(p)
            } else {
                read_document(p)
            };
            match result {
                Ok(disk) => {
                    let differs = disk.text != d.disk_source() || disk.bom != d.bom;
                    if editing {
                        changed |= differs != d.disk_changed;
                        d.disk_changed = differs;
                        continue;
                    }
                    let replacing_used = other_large + large_size(disk.len);
                    if replacing_used > LARGE_TOTAL_BYTES {
                        if manual || !d.disk_changed {
                            self.status = LARGE_BUDGET.into();
                            changed = true;
                        }
                        d.disk_changed = true;
                        continue;
                    }
                    large_used = replacing_used;
                    changed |= d.disk_changed;
                    if differs || (disk.len > MAX_BYTES) != d.large.is_some() {
                        if manual {
                            d.replace_disk(disk);
                        } else {
                            d.replace_disk_preserving_position(disk);
                        }
                        changed = true;
                    } else {
                        d.modified = disk.modified;
                        d.len = disk.len;
                        d.bom = disk.bom;
                        d.disk_changed = false;
                    }
                }
                Err(_) if editing => {
                    changed |= !d.disk_changed;
                    d.disk_changed = true;
                }
                Err(err) => {
                    if manual {
                        self.status = format!("Unable to reload {}: {err}", p.display());
                    }
                    // Keep the last good copy across a delete, partial write or
                    // invalid encoding. A later successful refresh clears this.
                    changed |= !d.disk_changed || manual;
                    d.disk_changed = true;
                }
            }
        }
        if changed || manual {
            self.search_index = None;
            self.image_handles.borrow_mut().clear();
        }
        if manual {
            self.remote_images.borrow_mut().clear();
        }
        changed
    }
}

#[derive(Clone, Copy)]
enum Refresh<'a> {
    Manual,
    Periodic,
    Poll(&'a HashSet<PathBuf>),
    Notice(&'a HashSet<PathBuf>),
}

fn large_size(bytes: u64) -> u64 {
    if bytes > MAX_BYTES { bytes } else { 0 }
}
