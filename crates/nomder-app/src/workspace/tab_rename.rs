//! Tab-menu rename is a path transaction, not a save of the active buffer.
mod fs;
#[cfg(test)]
mod tests;
use super::State;
use nomder_core::files::markdown_path;
use rune::{FileDialogOptions, TextEdit, Tx};
use std::path::{Path, PathBuf};

pub(crate) struct Pending {
    id: u64,
    source: fs::Source,
}
impl Pending {
    pub(super) fn id(&self) -> u64 {
        self.id
    }
}
impl State {
    pub(crate) fn begin_tab_rename(&mut self, id: u64, tx: &mut Tx) {
        self.tab_rename = None;
        let Some(d) = self.docs.iter().find(|d| d.id == id) else {
            return;
        };
        if d.large.is_some() {
            self.status = "Rename is unavailable for a large read-only document.".into();
            return;
        }
        if d.path.is_none() {
            // Reuse Save As's save_at operation. Capture the clicked ID, not
            // the active tab index (the list may change while the picker is open).
            tx.save_file(
                FileDialogOptions {
                    title: "Save Markdown".into(),
                    file_name: Some(d.title()),
                    ..Default::default()
                },
                move |s: &mut State, result, _| match result {
                    Ok(Some(path)) => {
                        if let Err(e) = s.save_rename_pick(id, path) {
                            s.status = e
                        }
                    }
                    Err(e) => s.status = e.to_string(),
                    Ok(None) => {}
                },
            );
            return;
        }
        match self.start_named_rename(id) {
            Ok(()) => {
                tx.focus("rename-filename", true);
            }
            Err(err) => self.status = err,
        }
    }

    fn start_named_rename(&mut self, id: u64) -> Result<(), String> {
        let d = self
            .docs
            .iter()
            .find(|d| d.id == id)
            .ok_or("Tab was closed.")?;
        if d.large.is_some() || d.disk_changed {
            return Err("Rename requires a regular document without an external change.".into());
        }
        let path = d.path.as_deref().ok_or("No filename.")?;
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("Rename requires a filename that can be displayed as UTF-8.")?;
        let source = fs::Source::begin(path).map_err(|e| e.to_string())?;
        self.rename_name = TextEdit::new(name.to_owned());
        self.tab_rename = Some(Pending { id, source });
        self.status.clear();
        Ok(())
    }

    fn save_rename_pick(&mut self, id: u64, mut path: PathBuf) -> Result<(), String> {
        let Some(i) = self
            .docs
            .iter()
            .position(|d| d.id == id && d.path.is_none())
        else {
            return Ok(());
        };
        if path.extension().is_none() {
            path.set_extension("md");
        }
        self.save_at(i, path)?;
        self.persist_session();
        Ok(())
    }

    pub(crate) fn submit_tab_rename(&mut self) {
        if let Err(err) = self.commit_tab_rename() {
            self.status = err;
        }
    }

    fn commit_tab_rename(&mut self) -> Result<(), String> {
        let pending = self.tab_rename.as_mut().ok_or("Rename was dismissed.")?;
        let id = pending.id;
        let index = self
            .docs
            .iter()
            .position(|d| d.id == id)
            .ok_or("That tab has been closed. Cancel this rename.")?;
        let d = &self.docs[index];
        let old = &pending.source.path;
        if d.large.is_some() || d.disk_changed || d.path.as_deref() != Some(old.as_path()) {
            return Err("That tab or file changed. Cancel and open Rename again.".into());
        }
        let name = &self.rename_name.text;
        let dest = pending
            .source
            .destination(name)
            .map_err(|e| e.to_string())?;
        if !markdown_path(Path::new(&dest)) {
            return Err(
                "Use .md, .markdown, .mdown or .txt so Nomder can reopen this document.".into(),
            );
        }
        if self
            .docs
            .iter()
            .any(|d| d.id != id && d.path.as_ref() == Some(&dest))
        {
            return Err("That file is already open in another tab.".into());
        }
        let old = old.clone();
        let new = pending
            .source
            .commit(name, &d.saved, d.bom)
            .map_err(|e| e.to_string())?;
        self.tab_rename = None;
        self.status.clear();
        if new == old {
            return Ok(());
        }

        // Do not replace/reinsert the Document: selection, dirty bytes,
        // pinned state, stable ID, undo and reading position must survive.
        self.docs[index].path = Some(new.clone());
        if let Some(key) = self.docs[index].draft_key {
            let d = &self.docs[index];
            if let Some(store) = &self.drafts {
                if let Err(err) = store.save(
                    key,
                    nomder_core::drafts::Snapshot {
                        path: Some(&new),
                        hint: "",
                        saved: &d.saved,
                        text: &d.edit.text,
                        bom: d.bom,
                        caret: d.edit.focus as u32,
                    },
                ) {
                    self.status =
                        format!("File renamed; the recovery journal could not be updated: {err}");
                }
            }
        }
        self.sync_file_watch();
        self.recent.remove(&old);
        self.recent.remember(&new);
        self.persist_recent();
        self.persist_session();
        Ok(())
    }
}
