pub(crate) mod commands;
mod document;
mod split_scroll;

pub(crate) use document::Document;
use nomder_core::files::{markdown_path, read_disk};
use rune::{PointerPress, TextEdit};
pub(crate) use split_scroll::BlockId;
use std::{fs, path::PathBuf, time::Instant};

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
    pub(crate) query: TextEdit,
    pub(crate) dark: bool,
    pub(crate) outline: bool,
    pub(crate) menu: bool,
    pub(crate) hovered_tab: Option<u64>,
    pub(crate) tab_context: Option<(u64, PointerPress)>,
    pub(crate) find_open: bool,
    pub(crate) pending_close: Option<Close>,
    pub(crate) status: String,
    pub(crate) search_index: Option<usize>,
    pub(crate) last_query: String,
    pub(crate) last_check: Instant,
    pub(crate) math: rune_kit::math::Client,
    pub(crate) images: Option<std::rc::Rc<rune::ImageCache>>,
    pub(crate) image_handles:
        std::rc::Rc<std::cell::RefCell<std::collections::HashMap<PathBuf, rune::Image>>>,
    pub(crate) images_ready: usize,
}
impl Default for State {
    fn default() -> Self {
        Self {
            docs: vec![Document::new(0, None, INTRO.into(), None, 0)],
            active: 0,
            next_id: 1,
            query: TextEdit::new(""),
            dark: false,
            outline: false,
            menu: false,
            hovered_tab: None,
            tab_context: None,
            find_open: false,
            pending_close: None,
            status: String::new(),
            search_index: None,
            last_query: String::new(),
            last_check: Instant::now(),
            math: rune_kit::math::Client::default(),
            images: None,
            image_handles: Default::default(),
            images_ready: 0,
        }
    }
}
impl State {
    pub(crate) fn open(&mut self, paths: &[PathBuf]) {
        self.status.clear();
        let mut errors = 0;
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
                continue;
            }
            match read_disk(&path) {
                Ok(disk) => {
                    let mut doc =
                        Document::new(self.next_id, Some(path), disk.text, disk.modified, disk.len);
                    doc.bom = disk.bom;
                    self.docs.push(doc);
                    self.next_id += 1;
                    self.active = self.docs.len() - 1;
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
    }
    pub(crate) fn close(&mut self, i: usize) {
        if i >= self.docs.len() {
            return;
        }
        if self.hovered_tab == Some(self.docs[i].id) {
            self.hovered_tab = None;
        }
        self.docs.remove(i);
        self.image_handles.borrow_mut().clear();
        if self.docs.is_empty() {
            self.docs
                .push(Document::new(self.next_id, None, INTRO.into(), None, 0));
            self.next_id += 1;
        }
        if i < self.active {
            self.active -= 1;
        }
        self.active = self.active.min(self.docs.len() - 1);
        self.search_index = None;
    }
    pub(crate) fn close_group(&mut self, selected: usize, right_only: bool) {
        let mut skipped = 0;
        for i in (0..self.docs.len()).rev() {
            if i == selected || (right_only && i < selected) {
                continue;
            }
            if self.docs[i].dirty() {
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
    pub(crate) fn refresh(&mut self, force: bool) -> bool {
        let mut changed = false;
        for d in &mut self.docs {
            let Some(p) = &d.path else { continue };
            if !force
                && fs::metadata(p)
                    .is_ok_and(|m| m.modified().ok() == d.modified && m.len() == d.len)
            {
                continue;
            }
            match read_disk(p) {
                Ok(disk) => {
                    let differs = disk.text != d.saved || disk.bom != d.bom;
                    if d.dirty() {
                        changed |= differs != d.disk_changed;
                        d.disk_changed = differs;
                        continue;
                    }
                    d.modified = disk.modified;
                    d.len = disk.len;
                    d.bom = disk.bom;
                    d.disk_changed = false;
                    if differs {
                        d.edit = TextEdit::new(&disk.text);
                        d.refresh_markdown();
                        d.edit.set_caret(0);
                        d.saved = disk.text;
                        changed = true;
                    }
                }
                Err(_) if d.dirty() => {
                    changed |= !d.disk_changed;
                    d.disk_changed = true;
                }
                Err(_) if force => {
                    self.status = format!("Unable to reload {}", p.display());
                    changed = true;
                }
                Err(_) => {}
            }
        }
        if changed || force {
            self.image_handles.borrow_mut().clear();
        }
        changed
    }
}
