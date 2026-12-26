//! Restore only into the existing Rune editor after a durable safety receipt. This module
//! has no source-file write operation. Autosave, explicit Save, drafts and Undo remain Nomder’s.
use super::*;

impl State {
    pub(super) fn cancel_history_restore(&mut self) {
        let w=&mut self.history.workbench;
        if let Some(mut pending)=w.preparing.take() { pending.cancel(); }
        app_log!(Level::Info, "history_contract", "cancel",
            "outcome" => Value::Code("cancelled"));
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
            ||doc.editor().is_composing()||doc.preview_revision!=screen.revision
            ||working_stamp(doc)!=screen.working||proof.working.verify(source_stamp(doc)).is_err() {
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
        let generation=proof.working.revision.0;
        let n=self.history.service()?.prepare_restore(&r.path,proof.doc,r.open.clone(),generation,
                proof.source,proof.target,Text{text:&d.editor().text,bom:d.bom},
                Text{text:&d.saved,bom:d.bom},Ready::MAX_BYTES).map_err(|e|e.to_string())?;
        self.history.pending.insert(n,Intent::RestoreEdit(r.clone(),stamp.clone(),part));
        let w=&mut self.history.workbench;
        w.preparing=Some(PendingReceipt::new(RequestId(n), EffectOwner {
            source: proof.working,
            route: RestoreOwner { route: stamp.clone(), confirmation: w.model.confirmation },
            field: None,
        }));
        w.model.restore=RestoreStage::Protecting;
        app_log!(Level::Info, "history_contract", "request_issued",
            "request" => Value::Count(n),
            "doc_id" => Value::Count(proof.working.document.0),
            "model" => Value::Count(proof.working.generation.0),
            "revision" => Value::Count(proof.working.revision.0));
        tx.wake_after(Duration::from_millis(12));Ok(())
    }
    pub(in super::super) fn complete_history_restore(&mut self,r:&Live,stamp:Stamp,part:Option<u64>,ticket:u64,
             prepared:Result<PreparedRestore,String>,tx:&mut Tx)->bool{
        let w=&self.history.workbench;
        let route_current=w.model.part==part&&w.model.restore==RestoreStage::Protecting
            &&stamp.same(&w.model.compare_stamp());
        let active=if route_current {
            self.active_doc().and_then(source_stamp).map(|source| EffectOwner {
                source,
                route: RestoreOwner { route: w.model.compare_stamp(), confirmation: w.model.confirmation },
                field: None,
            })
        } else { None };
        let w=&mut self.history.workbench;
        let outcome=match w.preparing.as_mut() {
            Some(pending)=>pending.consume(RequestId(ticket),active.as_ref()),
            None=>Err(ReceiptError::AlreadyConsumed),
        };
        app_log!(Level::Info, "history_contract", "receipt",
            "request" => Value::Count(ticket),
            "outcome" => Value::Code(receipt_code(outcome)));
        match outcome {
            Err(ReceiptError::WrongRequest | ReceiptError::AlreadyConsumed)=>return false,
            Err(ReceiptError::OwnerChanged)=>{
                w.preparing=None;
                if route_current {
                    self.history_restore_error("The restore request no longer owns this working copy.".into());
                    return true
                }
                return false
            }
            Ok(())=>w.preparing=None,
        }
        let w=&self.history.workbench;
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
            Ok((backup,next,proof.working))
        })();
        match result{
            Err(e)=>{log_restore_apply(ticket,"safety_refused");self.history_restore_error(e)},
            Ok((backup,next,working))=>{
                self.leave_history(tx);
                if !self.active_doc().is_some_and(|d|d.mode.editor()) {self.request_mode(Mode::Editor,tx);}
                let Some(d)=self.active_doc_mut() else {
                    self.status="Restore not applied: The document closed.".into();
                    log_restore_apply(ticket,"no_document");
                    return true
                };
                let Ok(editor)=restore_editor(d,working) else {
                    self.status="Restore not applied: The working copy changed.".into();
                    log_restore_apply(ticket,"authority_changed");
                    return true
                };
                editor.replace_text_recorded(next); // one native Undo/Redo transaction
                if editor.content_revision()==working.revision.0 {
                    self.status="Restore not applied: The editor did not change.".into();
                    log_restore_apply(ticket,"no_change");
                    return true
                }
                log_restore_apply(ticket,"applied");
                if let Some(delay)=d.edit_preview(std::time::Instant::now()){tx.wake_after(delay);}else{self.search_index=None;}
                self.note_edit(r.tab,tx);tx.focus("input",false);
                let what=if part.is_some(){"Selected change"}else{"Version"};
                self.status=format!("{what} restored to editor. Safety snapshot: revision {backup}. Undo is available.");
            }
        }
        true
    }
}

fn log_restore_apply(ticket: u64, outcome: &'static str) {
    app_log!(Level::Info, "history_contract", "apply",
        "request" => Value::Count(ticket),
        "outcome" => Value::Code(outcome));
}
