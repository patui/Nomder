//! Restore only into the existing Rune editor after a durable safety receipt. This module
//! has no source-file write operation. Autosave, explicit Save, drafts and Undo remain Nomder’s.
use super::*;

impl State {
    pub(super) fn cancel_history_restore(&mut self) {
        let w=&mut self.history.workbench;
        w.preparing=None;
        w.model.restore=RestoreStage::Idle;w.model.part=None;
        w.model.status="Restore cancelled. The working copy was not changed.".into();
    }
    pub(super) fn history_restore_error(&mut self, e:String) {
        let w=&mut self.history.workbench;
        w.preparing=None;
        w.reselect_after_restore_change=true;
        w.model.restore=RestoreStage::Idle;w.model.part=None;
        w.model.status=format!("Restore not applied: {e}");
    }
    pub(super) fn history_restore_selection(&self,stamp:&Stamp,part:Option<u64>)->Result<VerifiedSelection,String> {
        let w=&self.history.workbench;
        if self.pending_close.is_some()||self.settings.is_open()||!w.model.allows(stamp,part) {
            return Err("The selection is no longer eligible.".into());
        }
        let screen=w.screen.as_ref().ok_or("History is closed.")?;
        let proof=w.proof.as_ref().ok_or("Select the version again.")?;
        let doc=self.active_doc().ok_or("The document is no longer open.")?;
        if !proof.stamp.same(stamp)||w.model.selected!=Some(proof.target)
            ||!self.history.live(&screen.binding)||doc.id!=screen.binding.tab
            ||doc.path.as_ref()!=Some(&screen.binding.path)||!doc.resident()||!doc.editable()
            ||doc.disk_changed||doc.live_guarded()||doc.editor().is_secure()
            ||doc.preview_revision!=screen.revision||doc.editor().content_revision()!=proof.generation {
            return Err("The document, selection, or working copy changed.".into());
        }
        Ok(proof.clone())
    }
    pub(super) fn submit_history_restore(&mut self,r:&Live,stamp:&Stamp,part:Option<u64>,tx:&mut Tx)->Result<(),String>{
        let w=&self.history.workbench;
        if w.model.restore!=RestoreStage::Confirm||w.preparing.is_some(){
            return Err("Confirm the current version first.".into());
        }
        let proof=self.history_restore_selection(stamp,part)?;
        let d=self.docs.iter().find(|d|d.id==r.tab).ok_or("The tab is closed.")?;
        let generation=d.editor().content_revision();
        let n=self.history.service()?.prepare_restore(&r.path,proof.doc,r.open.clone(),generation,
                proof.source,proof.target,Text{text:&d.editor().text,bom:d.bom},
                Text{text:&d.saved,bom:d.bom},Ready::MAX_BYTES).map_err(|e|e.to_string())?;
        self.history.pending.insert(n,Intent::RestoreEdit(r.clone(),stamp.clone(),part));
        let w=&mut self.history.workbench;w.preparing=Some(n);w.model.restore=RestoreStage::Protecting;
        tx.wake_after(Duration::from_millis(12));Ok(())
    }
    pub(in super::super) fn complete_history_restore(&mut self,r:&Live,stamp:Stamp,part:Option<u64>,ticket:u64,
             prepared:Result<PreparedRestore,String>,tx:&mut Tx)->bool{
        let w=&self.history.workbench;
        if w.preparing!=Some(ticket)||w.model.part!=part||w.model.restore!=RestoreStage::Protecting||!stamp.same(&w.model.compare_stamp()){
            return false; // A delayed result cannot re-open a closed screen or affect a later request.
        }
        let result=(||{
            let proof=self.history_restore_selection(&stamp,part)?;
            let protected=prepared?;
            let backup=protected.protected_snapshot();
            let d=self.active_doc().ok_or("The document closed.")?;
            // Last-moment check also catches changed bytes with preserved timestamp/length, and an
            // identical-byte path swap. This infrequent, user-confirmed read is bounded to 1 MiB.
            // The normal guarded save checks the disk again, even if it changes AFTER this point.
            if d.saved.len()+usize::from(d.bom)*3>Ready::MAX_BYTES||d.editor().text.len()+usize::from(d.bom)*3>Ready::MAX_BYTES{
                return Err("The working copy or disk baseline is too large.".to_owned());
            }
            proof.source.verify(&Text{text:&d.saved,bom:d.bom}.bytes()).map_err(|e|e.to_string())?;
            let current=Input::freeze(&Binding::for_open(proof.doc,r.open.clone()),d.editor().content_revision(),
                                       Text{text:&d.editor().text,bom:d.bom}.bytes().into()).map_err(|e|e.to_string())?;
            let raw=protected.into_replacement(&current,d.editable(),d.disk_changed).map_err(|e|e.to_string())?;
            let mut next=String::from_utf8(raw).map_err(|_|"The snapshot is not valid UTF-8.")?;
            let bom=next.starts_with('\u{feff}');
            if bom!=d.bom{return Err("The UTF-8 BOM changed; the working copy is unchanged.".into())}
            if bom{next.drain(..3);}
            // This runs only after the full Before restore snapshot was verified. A partial action
            // never falls back to a whole restore. The shown native diff must still own BOTH exact inputs.
            if let Some(change)=part {
                next=w.model.merged_part(&stamp,change,&d.editor().text,&next).map_err(str::to_owned)?;
            }
            if next.len()+usize::from(d.bom)*3>Ready::MAX_BYTES{return Err("The restored version would exceed the interactive size limit.".into());}
            if next==d.editor().text{return Err("The working copy already matches that version.".into())}
            Ok((backup,next))
        })();
        match result{
            Err(e)=>self.history_restore_error(e),
            Ok((backup,next))=>{
                self.leave_history(tx);
                if !self.active_doc().is_some_and(|d|d.mode.editor()) {self.request_mode(Mode::Editor,tx);}
                let d=self.active_doc_mut().expect("synchronous validated tab");
                d.editor_mut().replace_text_recorded(next); // one native Undo/Redo transaction
                if let Some(delay)=d.edit_preview(std::time::Instant::now()){tx.wake_after(delay);}else{self.search_index=None;}
                self.note_edit(r.tab,tx);tx.focus("input",false);
                let what=if part.is_some(){"Selected change"}else{"Version"};
                self.status=format!("{what} restored to editor. Safety snapshot: revision {backup}. Undo is available.");
            }
        }
        true
    }
}
