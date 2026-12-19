use super::{Close, Document, Mode, State};
use nomder_core::files::{canonical_destination, save_disk};
use rune::{FileDialogOptions, Tx};
use std::path::PathBuf;

impl State {
    pub(crate) fn defer_exit_if_dirty(&mut self) -> bool {
        self.menu = false;
        self.tab_context = None;
        if self.docs.iter().any(Document::dirty) {
            self.pending_close = Some(Close::Window);
            true
        } else {
            false
        }
    }

    /// App-owned Exit and titlebar Close both make the same decision immediately. Do
    /// not round-trip through host quit consent for an action we already handle here.
    pub(crate) fn request_exit(&mut self, tx: &mut Tx) {
        if !self.defer_exit_if_dirty() {
            tx.quit();
        }
    }

    pub(crate) fn save_at(&mut self, i: usize, path: PathBuf) -> Result<(), String> {
        let path = canonical_destination(&path)?;
        if self
            .docs
            .iter()
            .enumerate()
            .any(|(j, d)| j != i && d.path.as_ref() == Some(&path))
        {
            return Err("That file is already open in another tab".into());
        }
        let d = &mut self.docs[i];
        let baseline = (d.path.as_ref() == Some(&path)).then_some((d.saved.as_str(), d.bom));
        let (modified, len) = save_disk(&path, &d.edit.text, d.bom, baseline)?;
        d.saved.clone_from(&d.edit.text);
        d.modified = modified;
        d.len = len;
        d.path = Some(path);
        d.disk_changed = false;
        self.image_handles.borrow_mut().clear();
        Ok(())
    }

    pub(crate) fn save(&mut self, tx: &mut Tx, copy: bool) {
        let d = &self.docs[self.active];
        let id = d.id;
        self.menu = false;
        if let Some(path) = d.path.clone().filter(|_| !copy) {
            if !d.dirty() {
                return;
            }
            self.status = self.save_at(self.active, path).err().unwrap_or_default();
            return;
        }
        let file_name = if copy {
            "Untitled.md".into()
        } else {
            d.title()
        };
        tx.save_file(
            FileDialogOptions {
                title: "Save Markdown".into(),
                file_name: Some(file_name),
                ..Default::default()
            },
            move |s: &mut State, result, _| {
                if let Some(i) = s.docs.iter().position(|d| d.id == id) {
                    match result {
                        Ok(Some(mut path)) => {
                            if path.extension().is_none() {
                                path.set_extension("md");
                            }
                            s.status = s.save_at(i, path).err().unwrap_or_default();
                        }
                        Err(e) => s.status = e.to_string(),
                        _ => {}
                    }
                }
            },
        );
    }
    pub(crate) fn set_mode(&mut self, mode: Mode, tx: &mut Tx) {
        let d = &mut self.docs[self.active];
        d.mode = mode;
        if mode.editor() {
            tx.focus("input", false);
        }
    }
    pub(crate) fn request_close(&mut self, i: usize) {
        if self.docs[i].dirty() {
            self.pending_close = Some(Close::Tab(self.docs[i].id));
        } else {
            self.close(i);
        }
    }
    pub(crate) fn new_tab(&mut self, tx: &mut Tx) {
        self.docs
            .push(Document::new(self.next_id, None, String::new(), None, 0));
        self.active = self.docs.len() - 1;
        self.next_id += 1;
        self.menu = false;
        self.set_mode(Mode::Editor, tx);
        tx.scroll_into_view(format!("tab-{}", self.docs[self.active].id));
    }
}
pub(crate) fn open_dialog(s: &mut State, tx: &mut Tx) {
    s.menu = false;
    let opts = FileDialogOptions {
        title: "Open Markdown".into(),
        filters: vec![(
            "Markdown".into(),
            vec!["md".into(), "markdown".into(), "mdown".into(), "txt".into()],
        )],
        ..Default::default()
    };
    tx.open_files(opts, |s: &mut State, result, tx| match result {
        Ok(Some(paths)) => {
            s.open(&paths);
            tx.scroll_into_view(format!("tab-{}", s.docs[s.active].id));
        }
        Ok(None) => {}
        Err(e) => s.status = format!("Could not open the file picker: {e}. Drag a Markdown file into Nomder to open it instead."),
    });
}

impl State {
    pub(crate) fn cycle_tab(&mut self, back: bool, tx: &mut Tx) {
        let count = self.docs.len();
        self.active = (self.active + if back { count - 1 } else { 1 }) % count;
        self.search_index = None;
        self.status.clear();
        tx.scroll_into_view(format!("tab-{}", self.docs[self.active].id));
    }
}
