//! Read-only Local History route, independent from document saves, drafts and Undo.
//! The storage thread reads complete bounded bytes, and a separate single-flight
//! worker prepares the native diff; neither job mutates an editor or base file.
use super::{Intent, Live, State};
use crate::ui::history_view::{Host, Request, model::{Model, Ready, Stamp, rows_from}};
use nomder_core::history::{DocId,Version,adapter::{Binding,Input,PreparedRestore}};
use super::{service::Text,super::{Mode,tab_rename::HistorySource}};
use crate::ui::history_view::model::RestoreStage;
use std::sync::Arc;
mod whole_restore;
#[derive(Clone)]struct VerifiedSelection{stamp:Stamp,doc:DocId,target:u64,source:Arc<HistorySource>,generation:u64}
use rune::{Key, KeyEvent, Tx};
use std::{thread::{self, JoinHandle}, time::{Duration, UNIX_EPOCH}};

struct Screen {
    binding: Live,
    revision: u64,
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
    preparing: Option<u64>,
    editor_return: Option<(u64,[f32;2])>,
}
impl Default for Workbench {
    fn default() -> Self {
        Self { model:Model::new(String::new()),screen:None,running:None,queued:None,proof:None,preparing:None,editor_return:None }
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
        self.screen=None;self.queued=None;self.proof=None;self.preparing=None;
        // Replace the entire model: queued events and results from the old screen cannot match.
        self.model=Model::new(String::new());
    }
}

// Explicit UTC is used instead of pretending to know the user's local timezone. Existing HTTP
// date formatter already handles civil years, leap days and month boundaries without new deps.
fn when(seconds:u64)->(String,String){
    if seconds>253402300799 {return ("Unknown date".into(),"Unknown time".into())}
    let Some(time)=UNIX_EPOCH.checked_add(Duration::from_secs(seconds)) else{
        return ("Unknown date".into(),"Unknown time".into())
    };
    let date=httpdate::fmt_http_date(time);
    (format!("{} UTC",&date[5..16]),format!("{} UTC",&date[17..25]))
}

impl State {
    pub(crate) fn open_local_history(&mut self, id:u64, tx:&mut Tx) {
        if self.pending_close.is_some() || !self.history.enabled() || !self.activate_tab(id) {return}
        let Some(d)=self.active_doc() else{return};
        let Some(path)=d.path.clone() else{return};
        let name=d.title();
        let revision=d.preview_revision;
        let is_saved=!d.dirty();
        let source_focus=d.mode.editor();
        let offset=source_focus.then_some(d.scroll_sync.positions[0].offset);
        let is_large=!d.editable();
        self.dismiss_source_insert();
        self.dismiss_slash();
        #[cfg(feature = "table-structure-edit")]
        self.dismiss_table_edit();
        self.remember_continuous_route(tx);
        let binding=self.history.route(id,&path);
        let view=&mut self.history.workbench;
        view.dismiss();
        view.screen=Some(Screen{binding,revision,origin_offset:offset,source_focus});
        view.model=Model::new(name);
        view.model.saved=is_saved;
        view.model.storage_summary="Private local snapshots".into();
        view.model.status=if is_large{"Read-only document; timeline only."}else{"Select a version to compare · timestamps in UTC"}.into();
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
        if ev.key==Key::Escape||ev.is_command('w'){self.leave_history(tx);return Some(true)}
        if ev.is_command('q'){self.request_exit(tx);return Some(true)}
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
                if m.restore!=RestoreStage::Confirm||!stamp.same(&m.compare_stamp())||m.part!=part||m.confirmation!=nonce{return}
                if let Err(e)=self.submit_history_restore(&live,&stamp,part,tx){self.history_restore_error(e)}},
            Request::List(stamp,before,q)=>{
                if !stamp.same(&self.history.workbench.model.page_stamp()){return}
                let req=self.history.service().and_then(|w|w.page(&live.path,before).map_err(|e|e.to_string()));
                match req {
                    Ok(id)=>{self.history.pending.insert(id,Intent::RoutePage(live,stamp,q));}
                    Err(e)=>{self.history.workbench.model.deliver_page(&stamp,Err(e));}
                }
                tx.wake_after(Duration::from_millis(12));
            }
            Request::Compare(stamp,rev)=>{
                let view=&self.history.workbench.model;
                if !stamp.same(&view.compare_stamp())||view.selected!=Some(rev){return}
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
    pub(super) fn history_page_done(&mut self,stamp:Stamp,query:String,page:Result<Vec<Version>,String>,tx:&mut Tx)->bool {
        let model=&mut self.history.workbench.model;
        if !stamp.same(&model.page_stamp()) {return false}
        if !model.deliver_page(&stamp,page.map(|v|rows_from(v,&query,when))) {return false}
        if model.rows.is_empty() && !query.trim().is_empty() {
            if let Some((next,before))=model.more(){self.history_route_request(Request::List(next,Some(before),query),tx);}
        } else if model.selected.is_none() && !model.rows.is_empty() {
            let index=usize::from(query.trim().is_empty()&&model.rows.len()>1);
            let rev=model.rows[index].version.id;
            if let Some(token)=model.choose(rev){model.narrow_compare=false;self.history_route_request(Request::Compare(token,rev),tx);}
        }
        true
    }
    pub(super) fn history_compare_done(&mut self,stamp:Stamp,source:Result<(String,Option<Arc<HistorySource>>),String>)->bool {
        if !stamp.same(&self.history.workbench.model.compare_stamp()) {return false}
        let task=(||{
            let (old,source_guard)=source?;
            let screen=self.history.workbench.screen.as_ref().ok_or("History closed")?;
            let d=self.active_doc().filter(|d|d.id==screen.binding.tab&&d.editable()&&d.preview_revision==screen.revision)
                .ok_or("The working copy changed. Select the version again.")?;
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
                 .map(|r|VerifiedSelection{stamp:stamp.clone(),doc:r.version.doc,target:r.version.id,source:guard,generation:d.editor().content_revision()}))}else{None};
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
                if d.preview_revision!=screen.revision {
                    let next_revision=d.preview_revision;
                    let saved=!d.dirty();
                    let view=&mut self.history.workbench;
                    if let Some(s)=view.screen.as_mut(){s.revision=next_revision;}
                    view.model.invalidate_compare();view.model.current_id=None;view.model.saved=saved;
                    view.model.status="The working copy changed. Select a version to compare again.".into();
                    view.queued=None;view.proof=None;view.preparing=None;changed=true;
                }
            }
        }
        let invalid=self.history.workbench.proof.as_ref().is_some_and(|p|!self.active_doc().is_some_and(|d|
            d.editable()&&d.resident()&&!d.disk_changed&&d.editor().content_revision()==p.generation));
        if invalid{let w=&mut self.history.workbench;w.proof=None;w.preparing=None;w.model.writable=false;w.model.restore=RestoreStage::Idle;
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
