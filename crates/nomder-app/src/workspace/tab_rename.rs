//! Tab-menu rename is a path transaction, not a save of the active buffer.
mod fs;
#[cfg(test)]
mod tests;
use super::{State, commands::markdown_dialog_options};
use nomder_core::files::markdown_path;
use rune::{TextEdit, Tx};
use std::path::{Path, PathBuf};

pub(crate) struct Pending {
    id: u64,
    source: fs::Source,
    history_ticket: Option<u64>,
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
            let request = self.open_picker_pending.issue_save(super::picker_receipt::PickerKind::RenameSave, id);
            tx.save_file(
                markdown_dialog_options("Save Markdown", Some(d.title())),
                move |s: &mut State, result, _| {
                use super::picker_receipt::{PickerKind, PickerReceipt};
                if s.consume_save_picker(PickerKind::RenameSave, request, id) != PickerReceipt::Accepted {
                    return;
                }
                match result {
                    Ok(Some(path)) => {
                        if let Err(e) = s.save_rename_pick(id, path) {
                            s.status = e
                        }
                    }
                    Err(e) => s.status = e.to_string(),
                    Ok(None) => {}
                }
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
        let index = self.docs.iter().position(|d| d.id == id).ok_or("Tab was closed.")?;
        self.hydrate_tab(index)?;
        let d = &self.docs[index];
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
        self.tab_rename = Some(Pending { id, source, history_ticket:None });
        self.status.clear();
        Ok(())
    }

    fn save_rename_pick(&mut self, id: u64, path: PathBuf) -> Result<(), String> {
        let Some(i) = self
            .docs
            .iter()
            .position(|d| d.id == id && d.path.is_none())
        else {
            return Ok(());
        };
        self.save_dialog_at(i, path)?;
        self.persist_session();
        Ok(())
    }

    pub(crate) fn submit_tab_rename(&mut self) {
        if let Err(err) = self.commit_tab_rename() {
            self.status = err;
        }
    }

    pub(super) fn history_rename_failed(&mut self,ticket:u64){if let Some(p)=self.tab_rename.as_mut().filter(|p|p.history_ticket==Some(ticket)){p.history_ticket=None;}}
    pub(super) fn resume_history_rename(&mut self,id:u64,name:&str,ticket:u64){
        if !self.tab_rename.as_ref().is_some_and(|p|p.id==id&&p.history_ticket==Some(ticket)){return}
        if self.rename_name.text!=name{self.history_rename_failed(ticket);return}
        if let Err(e)=self.commit_history_prepared_rename(Some(ticket)){self.history_rename_failed(ticket);self.status=e;}
    }
    fn commit_tab_rename(&mut self)->Result<(),String>{self.commit_history_prepared_rename(None)}
    fn commit_history_prepared_rename(&mut self,approved:Option<u64>) -> Result<(), String> {
        let pending = self.tab_rename.as_mut().ok_or("Rename was dismissed.")?;
        let id = pending.id;
        let index = self
            .docs
            .iter()
            .position(|d| d.id == id)
            .ok_or("That tab has been closed. Cancel this rename.")?;
        let d = &self.docs[index];
        let old = &pending.source.path;
        if !d.editable() || d.disk_changed || d.path.as_deref() != Some(old.as_path()) {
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
        if self.history.enabled() && dest!=*old && approved.is_none() {
            if pending.history_ticket.is_some(){return Ok(())}
            if !self.history.flush_document(d){return Err("Local history is busy. Retry Rename when the pending checkpoint can be saved.".into())}
            let t=self.history.stage(id,old,&dest,pending.source.physical_id(),d.disk_source(),d.bom,name)?;
            pending.history_ticket=Some(t);self.status="Preparing local history for rename…".into();return Ok(())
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
        self.history.retarget(id,&new);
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
                        text: &d.editor().text,
                        bom: d.bom,
                        caret: d.editor().focus as u32,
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

pub(super) fn observe_for_history(path:&Path,id:(u64,u64),baseline:&[u8])->std::io::Result<bool>{fs::observed(path,id,baseline)}

mod history_source;
pub(crate) use history_source::HistorySource;
