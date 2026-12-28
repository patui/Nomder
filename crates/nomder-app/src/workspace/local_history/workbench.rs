//! Read-only Local History route, independent from document saves, drafts and Undo.
//! The storage thread reads complete bounded bytes, and a separate single-flight
//! worker prepares the native diff; neither job mutates an editor or base file.
use super::{Intent, Live, State};
use crate::ui::history_view::{Host, Request, model::{Model, Ready, Stamp, rows_from_workbench}};
use nomder_core::history::{DocId,WorkbenchPage,adapter::{Binding,Input,PreparedRestore}};
use nomder_core::editor_contract::{
    AccessError, DocumentId, EffectOwner, Generation, PendingReceipt, ReceiptError,
    RequestId, ResidentWrite, Revision, SourceStamp,
};
use crate::app_log::{Level, Value, app_log};
use super::{service::Text,super::{Mode,tab_rename::HistorySource}};
use crate::ui::history_view::model::RestoreStage;
use std::sync::Arc;
mod whole_restore;
#[derive(Clone)]struct VerifiedSelection{stamp:Stamp,doc:DocId,target:u64,source:Arc<HistorySource>,working:SourceStamp}

/// Retain the route's instance identity and confirmation, not a parallel
/// identifier that could collide with a reopened History workbench.
struct RestoreOwner {
    route: Stamp,
    confirmation: u64,
}
impl PartialEq for RestoreOwner {
    fn eq(&self, other: &Self) -> bool {
        self.route.same(&other.route) && self.confirmation == other.confirmation
    }
}
impl Eq for RestoreOwner {}
use rune::{Key, KeyEvent, Tx};
use std::{thread::{self, JoinHandle}, time::Duration};

struct Screen {
    binding: Live,
    revision: u64,
    working: Option<(SourceStamp,bool)>,
    origin_offset: Option<[f32; 2]>,
    source_focus: bool,
}

struct Job { stamp: Stamp, file: String, old: String, current: String, bom:bool }
type Compared = (Stamp, Result<Ready, String>);

pub(crate) struct Workbench {
    model: Model,
    screen: Option<Screen>,
    running: Option<(Stamp, JoinHandle<Compared>)>,
    queued: Option<Job>,
    proof: Option<VerifiedSelection>,
    preparing: Option<PendingReceipt<RestoreOwner>>,
    // A rejected/stale restore must not be silently replaced by an automatic
    // comparison of the new working copy. Require deliberate re-selection.
    reselect_after_restore_change: bool,
    editor_return: Option<(u64,[f32;2])>,
}
impl Default for Workbench {
    fn default() -> Self {
        Self { model:Model::new(String::new()),screen:None,running:None,queued:None,proof:None,preparing:None,reselect_after_restore_change:false,editor_return:None }
    }
}
impl Workbench {
    pub(crate) fn open(&self)->bool { self.screen.is_some() }
    pub(crate) fn editor_mounted(&mut self,id:u64,max:f32)->Option<[f32;2]> {
        let (target,position) = self.editor_return?;
        if target != id { self.editor_return=None;return None }
        if position[1] > 0.5 && max <= 0.5 { return None }
        self.editor_return.take().map(|(_,position)|position)
    }
    fn submit(&mut self, job:Job) {
        if self.running.is_some() {self.queued=Some(job);return}
        let stamp=job.stamp.clone();
        match thread::Builder::new().name("nomder-history-diff".into()).spawn(move||{
            let result=Ready::prepare(&job.file,&job.old,&job.current,job.bom).map_err(str::to_owned);
            (job.stamp,result)
        }) {
            Ok(worker)=>self.running=Some((stamp,worker)),
            Err(e)=>{self.model.deliver_compare(&stamp,Err(e.to_string()));}
        }
    }
    fn dismiss(&mut self) {
        self.screen=None;self.queued=None;self.proof=None;self.preparing=None;self.reselect_after_restore_change=false;
        // Replace the entire model: queued events and results from the old screen cannot match.
        self.model=Model::new(String::new());
    }
}

// Snapshot times remain stored as UTC seconds. Rune uses the OS time zone (including historical DST).
fn format_local(t:rune::LocalTime)->(String,String){
    const MONTHS:[&str;12]=["Jan","Feb","Mar","Apr","May","Jun","Jul","Aug","Sep","Oct","Nov","Dec"];
    if !(1..=9999).contains(&t.year){return ("Unknown date".into(),"Unknown time".into())}
    let Some(month)=t.month.checked_sub(1).and_then(|m|MONTHS.get(m as usize))else{return ("Unknown date".into(),"Unknown time".into())};
    (format!("{:02} {month} {:04}",t.day,t.year),format!("{:02}:{:02}:{:02}",t.hour,t.minute,t.second))
}
fn when(seconds:u64)->(String,String){
    if seconds>253402300799 {return ("Unknown date".into(),"Unknown time".into())}
    format_local(rune::LocalTime::at((seconds*1000) as i64))
}
// Rune preserves model_id through view clones, while existing Document replacement
// and hydration construct a fresh TextEdit. This is that native model identity,
// not a separately minted path or session generation.
fn native_identity(edit: &rune::TextEdit) -> (Generation, Revision) {
    (Generation(edit.model_id()), Revision(edit.content_revision()))
}

fn source_stamp(d: &crate::workspace::Document) -> Option<SourceStamp> {
    if !d.editable() || !d.resident() { return None; }
    let (generation, revision) = native_identity(d.editor());
    Some(SourceStamp { document: DocumentId(d.id), generation, revision })
}
fn working_stamp(d: &crate::workspace::Document) -> Option<(SourceStamp, bool)> {
    source_stamp(d).map(|stamp| (stamp, d.bom))
}

/// The final borrow checks the actual native model after returning to the
/// document view. The existing history adapter still verifies exact bytes,
/// safety snapshots, path identity and disk conflicts before this boundary.
fn restore_editor(
    d: &mut crate::workspace::Document, expected: SourceStamp,
) -> Result<&mut rune::TextEdit, AccessError> {
    let writable = d.editable() && !d.disk_changed && !d.live_guarded()
        && !d.editor().is_secure() && !d.editor().is_composing();
    let document = DocumentId(d.id);
    ResidentWrite::acquire(expected, document, d.loaded_editor_mut(), writable, native_identity)
        .map(ResidentWrite::into_buffer)
}

fn receipt_code(result: Result<(), ReceiptError>) -> &'static str {
    match result {
        Ok(()) => "accepted",
        Err(ReceiptError::WrongRequest) => "wrong_request",
        Err(ReceiptError::AlreadyConsumed) => "consumed",
        Err(ReceiptError::OwnerChanged) => "owner_changed",
    }
}

impl State {
    pub(crate) fn open_local_history(&mut self, id:u64, tx:&mut Tx) {
        if self.pending_close.is_some() || !self.history.enabled() || !self.activate_tab(id) {return}
        let Some(d)=self.active_doc() else{return};
        let Some(path)=d.path.clone() else{return};
        let name=d.title();
        let revision=d.preview_revision;let working=working_stamp(d);
        let is_saved=!d.dirty();
        let source_focus=d.mode.editor();
        let offset=source_focus.then_some(d.scroll_sync.positions[0].offset);
        let is_large=!d.editable();
        self.dismiss_source_insert();
        self.dismiss_slash();
        self.dismiss_table_grid(crate::workspace::formatting::table_grid::DismissReason::ModeChange);
        #[cfg(feature = "table-structure-edit")]
        self.dismiss_table_edit();
        self.remember_continuous_route(tx);
        let binding=self.history.route(id,&path);
        let view=&mut self.history.workbench;
        view.dismiss();
        view.screen=Some(Screen{binding,revision,working,origin_offset:offset,source_focus});
        view.model=Model::new(name);
        view.model.saved=is_saved;
        view.model.storage_summary="Private local snapshots".into();
        view.model.status=if is_large{"Read-only document; timeline only."}else{"Select a version to compare · local time"}.into();
        let stamp=view.model.query_reset();
        self.history_route_request(Request::List(stamp,None,String::new()),tx);
        tx.focus("history-search",false);
    }
    pub(crate) fn back_from_history(&mut self,tx:&mut Tx){self.leave_history(tx);}
    fn leave_history(&mut self,tx:&mut Tx) {
        let prior=self.history.workbench.screen.take();
        self.history.workbench.dismiss();
        if let Some(screen)=prior {
            let id=screen.binding.tab;
            if self.active_id()==Some(id)&&self.history.live(&screen.binding){
                self.history.workbench.editor_return=screen.origin_offset.map(|offset|(id,offset));
                if let Some(d)=self.active_doc_mut(){d.reading_position.needs_restore=d.reading_position.snapshot.is_some();}
                tx.focus(if screen.source_focus{"input"}else{"more"},false);
            }
        }
    }
    pub(crate) fn history_key(&mut self,ev:&KeyEvent,tx:&mut Tx)->Option<bool>{
        if !self.history.workbench.open()||self.pending_close.is_some()||self.settings.is_open(){return None}
        if ev.key==Key::Escape && self.history.workbench.model.restore!=RestoreStage::Idle{self.cancel_history_restore();return Some(true)}
        if ev.key==Key::Escape||crate::keymap::matches(crate::keymap::Bind::CloseTab,ev,None){self.leave_history(tx);return Some(true)}
        if crate::keymap::matches(crate::keymap::Bind::Exit,ev,None){self.request_exit(tx);return Some(true)}
        // Let Rune dispatch ordinary widget keys (including copy). Never send document
        // save/undo/redo/open shortcuts to an invisible editor behind the history page.
        Some(['s','z','y','n','o','r','e',','].iter().any(|c|ev.is_command(*c))||
             (ev.key==Key::Tab&&ev.mods.ctrl))
    }
    fn history_route_request(&mut self,r:Request,tx:&mut Tx) {
        let Some(screen)=&self.history.workbench.screen else{return};
        let live=screen.binding.clone();
        if !self.history.live(&live)||self.active_id()!=Some(live.tab){self.leave_history(tx);return}
        match r {
            Request::Back=>self.leave_history(tx),
            Request::Manage=>{}
            Request::CancelRestore=>self.cancel_history_restore(),
            Request::Restore(stamp,part)=>{if self.history_restore_selection(&stamp,part).is_ok()&&self.history.workbench.model.restore==RestoreStage::Idle{self.history.workbench.model.begin_restore(part);tx.focus("history-restore-cancel",false);}},
            Request::ConfirmRestore(stamp,part,nonce)=>{let m=&self.history.workbench.model;
                if m.restore!=RestoreStage::Confirm||!stamp.same(&m.compare_stamp())||m.part!=part||m.confirmation!=nonce{
                    app_log!(Level::Info, "history_contract", "admission", "outcome" => Value::Code("stale_confirmation"));
                    return
                }
                if let Err(e)=self.submit_history_restore(&live,&stamp,part,tx){
                    app_log!(Level::Info, "history_contract", "admission", "outcome" => Value::Code("refused"));
                    self.history_restore_error(e)
                }},
            Request::List(stamp,before,q)=>{
                if !stamp.same(&self.history.workbench.model.page_stamp()){return}
                let working=self.docs.iter().find(|d|d.id==live.tab).filter(|d|working_stamp(d).is_some())
                    .filter(|d|d.editor().text.len().saturating_add(usize::from(d.bom)*3)<=nomder_core::history::MAX_BODY)
                    .map(|d|Text{text:&d.editor().text,bom:d.bom});
                let req=self.history.service().and_then(|w|w.workbench_page(&live.path,before,working).map_err(|e|e.to_string()));
                match req {
                    Ok(id)=>{self.history.pending.insert(id,Intent::RoutePage(live,stamp,q));}
                    Err(e)=>{self.history.workbench.model.deliver_page(&stamp,Err(e));}
                }
                tx.wake_after(Duration::from_millis(12));
            }
            Request::Compare(stamp,rev)=>{
                let view=&self.history.workbench.model;
                if !stamp.same(&view.compare_stamp())||view.selected!=Some(rev){return}
                self.history.workbench.reselect_after_restore_change=false;
                self.history.workbench.proof=None;self.history.workbench.preparing=None;
                let eligible=self.active_doc().is_some_and(|d|d.editable()&&d.editor().text.len()<=Ready::MAX_BYTES);
                if !eligible {
                    self.history.workbench.model.deliver_compare(&stamp,Err("Timeline available. Interactive comparison requires complete versions of 1 MiB or less.".into()));
                    return
                }
                let req=self.history.service().and_then(|w|w.compare_source(&live.path,rev,Ready::MAX_BYTES).map_err(|e|e.to_string()));
                match req {
                    Ok(id)=>{self.history.pending.insert(id,Intent::RouteCompare(live,stamp));}
                    Err(e)=>{self.history.workbench.model.deliver_compare(&stamp,Err(e));}
                }
                tx.wake_after(Duration::from_millis(12));
            }
        }
    }
    pub(super) fn history_page_done(&mut self,stamp:Stamp,query:String,page:Result<WorkbenchPage,String>,tx:&mut Tx)->bool {
        // A row hidden against a stale working-copy snapshot must never reach the current page.
        if !self.history.workbench.screen.as_ref().is_some_and(|s|self.active_doc().is_some_and(|d|d.id==s.binding.tab&&d.preview_revision==s.revision&&working_stamp(d)==s.working)){return false}
        let explicit=self.history.workbench.reselect_after_restore_change;
        let model=&mut self.history.workbench.model;
        if !stamp.same(&model.page_stamp()) {return false}
        if !model.deliver_page(&stamp,page.map(|v|rows_from_workbench(v,&query,when))) {return false}
        if model.selected.is_none() && !explicit {
            // Search keeps explicit matching milestones available even when equal. Without a
            // query auto-compare only a version that metadata proves differs; no fixed row index.
            let candidate=if query.trim().is_empty(){model.rows.iter().find(|r|r.auto_pick)}else{model.rows.first()};
            if let Some(rev)=candidate.map(|r|r.version.id){
                if let Some(token)=model.choose(rev){model.narrow_compare=false;self.history_route_request(Request::Compare(token,rev),tx);}
            }else if let Some((next,before))=model.more(){self.history_route_request(Request::List(next,Some(before),query),tx);}
        }
        true
    }
    pub(super) fn history_compare_done(&mut self,stamp:Stamp,source:Result<(String,Option<Arc<HistorySource>>),String>)->bool {
        if !stamp.same(&self.history.workbench.model.compare_stamp()) {return false}
        let task=(||{
            let (old,source_guard)=source?;
            let screen=self.history.workbench.screen.as_ref().ok_or("History closed")?;
            let d=self.active_doc().filter(|d|d.id==screen.binding.tab&&d.editable()
                    &&d.preview_revision==screen.revision&&working_stamp(d)==screen.working)
                .ok_or("The working copy changed. Select the version again.")?;
            let working=source_stamp(d).ok_or("The working copy is not resident.")?;
            let current=&d.editor().text;
            if current.len()>Ready::MAX_BYTES {return Err("The working copy exceeds the interactive comparison limit.".into())}
            let old_bom=old.starts_with('\u{feff}');
            let old=old.strip_prefix('\u{feff}').unwrap_or(&old);
            let equal=old==current&&old_bom==d.bom;
            let m=&self.history.workbench.model;
            let limit=Ready::MAX_BYTES;
            let eligible=!equal&&!d.disk_changed&&old_bom==d.bom&&
                current.len()+usize::from(d.bom)*3<=limit&&d.saved.len()+usize::from(d.bom)*3<=limit;
            let proof=if eligible{source_guard.and_then(|guard|m.rows.iter().find(|r|Some(r.version.id)==m.selected)
                 .map(|r|VerifiedSelection{stamp:stamp.clone(),doc:r.version.doc,target:r.version.id,source:guard,working}))}else{None};
            Ok::<_,String>((Job{stamp:stamp.clone(),file:d.title(),old:old.into(),current:current.clone(),bom:d.bom},equal,proof,old_bom!=d.bom))
        })();
        let view=&mut self.history.workbench;
        match task{
            Ok((job,equal,proof,bom_diff))=>{
                view.model.writable=proof.is_some();view.proof=proof;
                view.model.status=if bom_diff{"Restore unavailable: UTF-8 BOM differs; Undo cannot preserve this encoding change."}
                    else if equal{"This version matches the working copy."}else if !view.model.writable{"Read-only comparison. Restore requires a verifiable writable file without conflicts."}
                    else{"A safety snapshot is created before restoring."}.into();
                if equal && view.model.saved {view.model.current_id=view.model.selected;}
                view.submit(job);
            }
            Err(e)=>{view.model.deliver_compare(&stamp,Err(e));}
        }
        true
    }
    pub(super) fn poll_history_workbench(&mut self,tx:&mut Tx)->bool{
        let mut changed=false;
        if let Some(screen)=&self.history.workbench.screen {
            let alive=self.active_id()==Some(screen.binding.tab)&&self.history.live(&screen.binding)&&
                self.active_doc().is_some_and(|d|d.path.as_ref()==Some(&screen.binding.path));
            if !alive||self.settings.is_open(){self.leave_history(tx);changed=true}
            else if let Some(d)=self.active_doc(){
                if d.preview_revision!=screen.revision||working_stamp(d)!=screen.working {
                    let next_revision=d.preview_revision;let next_working=working_stamp(d);
                    let reason=match (screen.working,next_working) {
                        (Some((old,_)),Some((new,_))) if old.generation!=new.generation=>"model_generation",
                        (Some((old,_)),Some((new,_))) if old.revision!=new.revision=>"source_revision",
                        (Some((_,old)),Some((_,new))) if old!=new=>"encoding",
                        (old,new) if old!=new=>"resident_or_document",
                        _=>"view_revision",
                    };
                    app_log!(Level::Info, "history_contract", "invalidated",
                        "reason" => Value::Code(reason),
                        "doc_id" => Value::Count(d.id));
                    let saved=!d.dirty();
                    let view=&mut self.history.workbench;
                    view.reselect_after_restore_change|=view.model.restore!=RestoreStage::Idle||view.preparing.is_some();
                    if let Some(s)=view.screen.as_mut(){s.revision=next_revision;s.working=next_working;}
                    view.model.invalidate_compare();view.model.current_id=None;view.model.saved=saved;
                    view.model.status="The working copy changed. Select a version to compare again.".into();
                    view.queued=None;view.proof=None;view.preparing=None;changed=true;
                    let query=view.model.query.text.clone();let stamp=view.model.query_reset();
                    self.history_route_request(Request::List(stamp,None,query),tx);
                }
            }
        }
        let invalid=self.history.workbench.proof.as_ref().is_some_and(|p|!self.active_doc().is_some_and(|d|
            !d.disk_changed&&p.working.verify(source_stamp(d)).is_ok()));
        if invalid{
            app_log!(Level::Info, "history_contract", "invalidated",
                "reason" => Value::Code("write_authority"));
            let w=&mut self.history.workbench;w.reselect_after_restore_change|=w.model.restore!=RestoreStage::Idle||w.preparing.is_some();w.proof=None;w.preparing=None;w.model.writable=false;w.model.restore=RestoreStage::Idle;
            w.model.status="The working copy changed. Select a version to compare again.".into();changed=true;}
        let w=&mut self.history.workbench;
        if w.running.as_ref().is_some_and(|(_,j)|j.is_finished()){
            let (stamp,j)=w.running.take().expect("finished diff worker");
            let (stamp,result)=j.join().unwrap_or_else(|_|(stamp,Err("Comparison worker stopped.".into())));
            changed|=w.model.deliver_compare(&stamp,result);
            if let Some(job)=w.queued.take(){if job.stamp.same(&w.model.compare_stamp()){w.submit(job);}}
        }
        if w.running.is_some(){tx.wake_after(Duration::from_millis(16));}
        changed
    }
}
impl Host for State {
    fn panel(&self)->&Model{&self.history.workbench.model}
    fn panel_mut(&mut self)->&mut Model{&mut self.history.workbench.model}
    fn history(&mut self,req:Request,tx:&mut Tx){self.history_route_request(req,tx)}
}

#[cfg(test)]
mod date_tests{
    use super::*;
    #[test]
    fn local_wall_clock_format_and_day_boundary(){
        let utc=1735691400_i64*1000; // 2025-01-01 00:30 UTC
        assert_eq!(format_local(rune::LocalTime::at_offset(utc,-5*3600)),("31 Dec 2024".into(),"19:30:00".into()));
        assert_eq!(format_local(rune::LocalTime::at_offset(utc,8*3600)),("01 Jan 2025".into(),"08:30:00".into()));
        // Each UTC instant has its own offset (fall-back duplicated local clock).
        assert_eq!(format_local(rune::LocalTime::at_offset(1762061400_i64*1000,-4*3600)),("02 Nov 2025".into(),"01:30:00".into()));
        assert_eq!(format_local(rune::LocalTime::at_offset(1762065000_i64*1000,-5*3600)),("02 Nov 2025".into(),"01:30:00".into()));
        assert_eq!(when(u64::MAX),("Unknown date".into(),"Unknown time".into()));
    }
}

#[cfg(test)]
mod contract_tests {
    use super::*;
    use crate::workspace::Document;
    use std::path::PathBuf;

    fn document() -> Document {
        Document::new(7, None, "Before\r\n".into(), None, 8)
    }

    #[test]
    fn same_tab_and_revision_with_new_rune_model_cannot_authorize_restore() {
        let mut d=document();
        let expected=source_stamp(&d).unwrap();
        d.replace_editor(rune::TextEdit::new("Before\r\n"));
        let current=source_stamp(&d).unwrap();
        assert_eq!(expected.document,current.document);
        assert_eq!(expected.revision,current.revision);
        assert_ne!(expected.generation,current.generation);
        assert!(matches!(restore_editor(&mut d,expected),Err(AccessError::DifferentGeneration)));
        assert_eq!(d.editor().text,"Before\r\n");
    }

    #[test]
    fn dormant_document_has_no_working_stamp_or_native_write() {
        let expected=source_stamp(&document()).unwrap();
        let mut d=Document::dormant(7,PathBuf::from("fixture.md"));
        assert!(working_stamp(&d).is_none());
        assert!(matches!(restore_editor(&mut d,expected),Err(AccessError::NotResident)));
        assert!(!d.resident());
    }

    #[test]
    fn admitted_restore_preserves_native_undo_and_rejects_prior_version_after_undo() {
        let mut d=document();
        let expected=source_stamp(&d).unwrap();
        restore_editor(&mut d,expected).unwrap().replace_text_recorded("After\r\n".to_owned());
        assert_eq!(d.editor().text,"After\r\n");
        d.editor_mut().undo();
        assert_eq!(d.editor().text,"Before\r\n");
        assert!(matches!(restore_editor(&mut d,expected),Err(AccessError::StaleRevision)));
        d.editor_mut().redo();
        assert_eq!(d.editor().text,"After\r\n");
        let current=source_stamp(&d).unwrap();
        d.disk_changed=true;
        assert!(matches!(restore_editor(&mut d,current),Err(AccessError::NotWritable)));
        assert_eq!(d.editor().text,"After\r\n");
    }

    #[test]
    fn reopened_history_route_invalidates_receipt_even_for_same_model_and_confirmation() {
        let source=source_stamp(&document()).unwrap();
        let one=Model::new(String::new());
        let two=Model::new(String::new());
        let old=EffectOwner{source,route:RestoreOwner{
            route:one.compare_stamp(),confirmation:one.confirmation},field:None};
        let current=EffectOwner{source,route:RestoreOwner{
            route:two.compare_stamp(),confirmation:two.confirmation},field:None};
        let mut p=PendingReceipt::new(RequestId(1),old);
        assert_eq!(p.consume(RequestId(1),Some(&current)),Err(ReceiptError::OwnerChanged));
    }
}
