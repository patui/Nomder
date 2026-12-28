//! App observer for local history. Only completed source transactions reach capture().
//! History failures never clear dirty/conflict state, remove drafts, or reverse a successful save.
mod service;
mod cadence;
mod capture;
pub(crate) mod workbench;
use crate::ui::history_view::model::Stamp;
use self::service::{Reply,Service,Text};
use super::{Document,State};
use nomder_core::history::{Kind,Version};
use rune::{TextEdit,Tx};
use std::{collections::HashMap,path::{Path,PathBuf},time::{Duration,Instant}};
#[derive(Clone)]struct Live{tab:u64,path:PathBuf,open:std::sync::Arc<()>}
enum Intent{Background,Baseline(Live),Automatic(Live,cadence::Offer,bool),Manual(Live,String),Move(u64,String),Page(Live),Preview(Live),RoutePage(Live,Stamp,String),RouteCompare(Live,Stamp),RestoreEdit(Live,Stamp,Option<u64>)}
#[derive(Default)]
pub(crate) struct Bridge{
 pub(crate) workbench:workbench::Workbench,
 profile:Option<PathBuf>,worker:Option<Service>,routes:HashMap<u64,Live>,pending:HashMap<u64,Intent>,seen:HashMap<u64,PathBuf>,
 captures:HashMap<u64,capture::CaptureState>,capture_epoch:Option<Instant>,
 pub(crate) naming:Option<(u64,PathBuf)>,pub(crate) name:TextEdit,pub(crate) naming_ticket:Option<u64>,
 // Only authenticated per-tab reads can populate this transient state. The future history route may consume it.
 pub(crate) rows:Option<(u64,Vec<Version>)>,pub(crate) preview:Option<(u64,String,u64)>,read_ticket:Option<u64>,pub(crate) issue:Option<String>,
}
impl Bridge{
 pub fn configure(&mut self,profile:PathBuf){self.profile=Some(profile)}
 pub fn enabled(&self)->bool{self.profile.is_some()}
 fn service(&mut self)->Result<&mut Service,String>{if self.worker.is_none(){let state=self.profile.clone().ok_or("Local history is disabled")?;
  self.worker=Some(Service::start(state,super::tab_rename::observe_for_history).map_err(|e|e.to_string())?)}Ok(self.worker.as_mut().unwrap())}
 fn track(&mut self,req:Result<u64,String>,goal:Intent)->Result<u64,String>{match req{Ok(id)=>{self.pending.insert(id,goal);Ok(id)},Err(e)=>{self.issue=Some(e.clone());Err(e)}}}
 fn route(&mut self,tab:u64,path:&Path)->Live{
  if let Some(r)=self.routes.get(&tab){if r.path==path{return r.clone()}}
  self.forget(tab);let live=Live{tab,path:path.into(),open:std::sync::Arc::new(())};self.routes.insert(tab,live.clone());live
 }
 pub fn retarget(&mut self,id:u64,path:&Path){if self.enabled(){self.route(id,path);}}
 fn live(&self,r:&Live)->bool{self.routes.get(&r.tab).is_some_and(|old|std::sync::Arc::ptr_eq(&old.open,&r.open)&&old.path==r.path)}
 pub fn commit(&mut self,id:u64,path:&Path,before:Option<(&str,bool)>,text:&str,bom:bool,explicit:bool){
  self.observe_commit(id,path,before,text,bom,explicit);
 }
 /// Called only when disk refresh has positively identified a change and is about to replace the resident clean buffer.
 pub fn external(&mut self,d:&Document,incoming:&nomder_core::files::Disk){
  if !self.enabled()||incoming.source.is_some()||!d.editable(){return}let Some(p)=&d.path else{return};
  self.flush_document(d);self.reset_after_external(d.id);
  let r=self.service().and_then(|w|w.capture(p,Some(Text{text:d.disk_source(),bom:d.bom}),Text{text:&incoming.text,bom:incoming.bom},Kind::External,"External update").map_err(|e|e.to_string()));let _=self.track(r,Intent::Background);
 }
 pub fn stage(&mut self,id:u64,old:&Path,new:&Path,physical:(u64,u64),baseline:&str,bom:bool,name:&str)->Result<u64,String>{
  let request=self.service().and_then(|w|w.stage_move(old,new,physical,Text{text:baseline,bom}).map_err(|e|e.to_string()));self.track(request,Intent::Move(id,name.into()))
 }
 fn finish_move(&mut self){let req=self.service().and_then(|w|w.resolve_move().map_err(|e|e.to_string()));let _=self.track(req,Intent::Background);}
 pub fn forget(&mut self,id:u64){self.routes.remove(&id);self.seen.remove(&id);self.captures.remove(&id);if self.naming.as_ref().is_some_and(|v|v.0==id){self.naming=None;self.naming_ticket=None}
  if self.rows.as_ref().is_some_and(|v|v.0==id){self.rows=None}
  if self.preview.as_ref().is_some_and(|v|v.0==id){self.preview=None}}
 pub fn shutdown(&mut self){if let Some(w)=&mut self.worker{w.finish();while let Some(done)=w.try_done(){if let Err(e)=done.result{crate::diag_eprintln!("Nomder: local history checkpoint did not complete: {e}")}}}}
}
impl State{
 pub(crate) fn begin_named_snapshot(&mut self,id:u64,tx:&mut Tx){
  let Some(i)=self.docs.iter().position(|d|d.id==id)else{return};if let Err(e)=self.hydrate_tab(i){self.status=e;return}
  let d=&self.docs[i];let Some(p)=d.path.as_ref().filter(|_|d.editable()&&!d.has_disk_conflict()&&self.history.enabled()).cloned()else{self.status="A named editable document without conflicts is required.".into();return};
  self.history.route(id,&p); // Bind before presenting the form; queue backpressure must not discard typed input.
  self.history.naming=Some((id,p));self.history.naming_ticket=None;self.history.name=TextEdit::new("");tx.focus("history-snapshot-name",true);
 }
 pub(crate) fn submit_named_snapshot(&mut self,tx:&mut Tx){let Some((id,path))=self.history.naming.clone()else{return};if self.history.naming_ticket.is_some(){return}
  let Some(d)=self.docs.iter().find(|d|d.id==id&&d.editable()&&d.path.as_ref()==Some(&path)&&!d.has_disk_conflict())else{self.history.naming=None;self.status="The document changed. Reopen Create snapshot.".into();return};
  let label=self.history.name.text.trim().to_owned();if label.is_empty()||label.len()>256{self.status="Enter a snapshot name (up to 256 UTF-8 bytes).".into();return}
  let route=self.history.route(id,&path);let req=self.history.service().and_then(|w|w.capture(&path,None,Text{text:&d.editor().text,bom:d.bom},Kind::Named,&label).map_err(|e|e.to_string()));
  match self.history.track(req,Intent::Manual(route,label)){Ok(ticket)=>{self.history.naming_ticket=Some(ticket);self.status="Creating local snapshot…".into();tx.wake_after(Duration::from_millis(12));},Err(e)=>self.status=e}
 }
 pub(crate) fn request_local_versions(&mut self,id:u64,before:Option<u64>)->Result<(),String>{let path=self.docs.iter().find(|d|d.id==id&&d.editable()).and_then(|d|d.path.clone()).ok_or("No named editable document")?;
  let route=self.history.route(id,&path);let req=self.history.service().and_then(|w|w.page(&path,before).map_err(|e|e.to_string()));let n=self.history.track(req,Intent::Page(route))?;self.history.read_ticket=Some(n);Ok(())
 }
 pub(crate) fn read_local_version(&mut self,id:u64,rev:u64)->Result<(),String>{let path=self.docs.iter().find(|d|d.id==id&&d.editable()).and_then(|d|d.path.clone()).ok_or("No named editable document")?;
  let route=self.history.route(id,&path);let req=self.history.service().and_then(|w|w.preview(&path,rev).map_err(|e|e.to_string()));let n=self.history.track(req,Intent::Preview(route))?;self.history.read_ticket=Some(n);Ok(())
 }
 pub(crate) fn poll_local_history(&mut self,tx:&mut Tx)->bool{
  let mut changed=false;while let Some(done)=self.history.worker.as_ref().and_then(Service::try_done){
   let Some(intent)=self.history.pending.remove(&done.ticket)else{continue};let valid=|s:&State,r:&Live|s.history.live(r)&&s.docs.iter().any(|d|d.id==r.tab&&d.path.as_ref()==Some(&r.path));
   match (intent,done.result){
    (Intent::RoutePage(r,stamp,query),answer) if valid(self,&r)=>{
      let page=answer.and_then(|reply|match reply{Reply::WorkbenchPage(v)=>Ok(v),_=>Err(std::io::Error::other("Unexpected history page"))}).map_err(|e|e.to_string());
      changed|=self.history_page_done(stamp,query,page,tx);
    }
    (Intent::RouteCompare(r,stamp),answer) if valid(self,&r)=>{
      let source=answer.and_then(|reply|match reply{Reply::CompareSource(v,guard)=>Ok((v,guard)),_=>Err(std::io::Error::other("Unexpected snapshot response"))}).map_err(|e|e.to_string());
      changed|=self.history_compare_done(stamp,source);
    }
    (Intent::RestoreEdit(r,stamp,part),answer) if valid(self,&r)=>{
      let prepared=answer.and_then(|reply|match reply{Reply::Prepared(p)=>Ok(p),_=>Err(std::io::Error::other("Unexpected restore receipt"))}).map_err(|e|e.to_string());
      changed|=self.complete_history_restore(&r,stamp,part,done.ticket,prepared,tx);
    }
    (Intent::RoutePage(..)|Intent::RouteCompare(..)|Intent::RestoreEdit(..),_)=>{},
    (Intent::Move(id,name),Ok(Reply::MoveReady))=>{self.resume_history_rename(id,&name,done.ticket);self.history.finish_move();changed=true;}
    (Intent::Move(..),Err(e))=>{self.history_rename_failed(done.ticket);self.status=format!("Rename not applied: {e}");changed=true;}
    (Intent::Baseline(r),answer)if valid(self,&r)=>{
     let success=matches!(answer,Ok(Reply::Saved(_)));self.history.finish_baseline(&r,done.ticket,success);
     if let Err(e)=answer{self.history.issue=Some(e.to_string());changed=true;}
    }
    (Intent::Automatic(r,offer,baseline),answer)if valid(self,&r)=>{
     let success=matches!(answer,Ok(Reply::Saved(_)));self.history.finish_checkpoint(&r,offer,baseline,success);
     if let Err(e)=answer{self.history.issue=Some(e.to_string());changed=true;}
    }
    (Intent::Manual(r,label),Ok(Reply::Saved(_)))if valid(self,&r)=>{
     if self.history.naming_ticket==Some(done.ticket){
      self.history.naming_ticket=None;
      if self.history.naming.as_ref().is_some_and(|(id,p)|*id==r.tab&&p==&r.path)&&self.history.name.text.trim()==label{self.history.naming=None;}
     }
     self.status="Local snapshot created.".into();changed=true;
    }
    (Intent::Page(r),Ok(Reply::Page(rows)))if self.history.read_ticket==Some(done.ticket)&&valid(self,&r)=>{self.history.rows=Some((r.tab,rows));changed=true;}
    (Intent::Preview(r),Ok(Reply::Preview(head,len)))if self.history.read_ticket==Some(done.ticket)&&valid(self,&r)=>{self.history.preview=Some((r.tab,head,len));changed=true;}
    (Intent::Manual(r,_),Err(e)) if valid(self,&r)=>{
     // Keep the current form and its exact input; never reopen an abandoned or replaced form.
     if self.history.naming_ticket==Some(done.ticket){self.history.naming_ticket=None;}
     self.history.issue=Some(e.to_string());changed=true;
    }
    (_,Err(e))=>{self.history.issue=Some(e.to_string());changed=true;},_=>{}
   }
  }
  self.history.poll_captures(&self.docs,tx);
  if let Some(e)=self.history.issue.take(){self.status=format!("Local history unavailable: {e}");changed=true;}
  changed|=self.poll_history_workbench(tx);
  if !self.history.pending.is_empty(){tx.wake_after(Duration::from_millis(20));}changed
 }
}

#[cfg(all(test,any(target_os="linux",windows)))]
mod app_replay {
 use crate::menu_tests::{Fixture,edit,key,more,runtime,settle};
 use super::*;
 use rune::{Key,Runtime};
 use std::{fs,time::{Instant,Duration}};
 fn context(rt:&mut Runtime<State>,id:u64,item:&str){let(x,y)=rt.find(&format!("select-{id}")).unwrap();rt.secondary_down(x,y);rt.secondary_up(x,y);settle(rt);rt.click(item);settle(rt);}
 fn wait(rt:&mut Runtime<State>,f:impl Fn(&State)->bool){let end=Instant::now()+Duration::from_secs(6);while !f(&rt.state){assert!(Instant::now()<end,"{}; pending {}",rt.state.status,rt.state.history.pending.len());rt.frame(1./60.);std::thread::sleep(Duration::from_millis(4));}}
 fn snapshots(rt:&mut Runtime<State>,id:u64)->Vec<Version>{rt.state.history.rows=None;rt.state.request_local_versions(id,None).unwrap();wait(rt,|s|s.history.rows.is_some());rt.state.history.rows.take().unwrap().1}
 fn name(rt:&mut Runtime<State>,id:u64,label:&str){context(rt,id,"tab-create-snapshot");assert!(rt.find("history-snapshot-name").is_some());key(rt,Key::Text(label.into()));rt.click("history-create-apply");wait(rt,|s|s.status=="Local snapshot created.");}
 #[test]fn named_snapshot_save_rename_restart_and_unrelated_old_path(){
  let f=Fixture::new();let a=f.file("A.md","original");let b=f.0.join("B.md");let settings=f.0.join("profile");let mut rt=runtime(std::slice::from_ref(&a));rt.state.history.configure(settings.clone());
  let id=rt.state.active_id().unwrap();name(&mut rt,id,"review one");assert_eq!(fs::read(&a).unwrap(),b"original");edit(&mut rt," two");let content=rt.state.active_doc().unwrap().editor().text.clone();name(&mut rt,id,"review two");assert_eq!(fs::read(&a).unwrap(),b"original");assert!(rt.state.active_doc().unwrap().dirty());
  more(&mut rt,"save");assert_eq!(fs::read(&a).unwrap(),content.as_bytes());let initial=snapshots(&mut rt,id);assert!(initial.iter().any(|r|r.label=="review one"));assert!(initial.iter().any(|r|r.label=="review two"));
  context(&mut rt,id,"tab-rename");key(&mut rt,Key::Escape);settle(&mut rt);assert!(a.exists());assert_eq!(snapshots(&mut rt,id).len(),initial.len());
  let took=f.file("Taken.md","protect");context(&mut rt,id,"tab-rename");rt.update(|s,_|s.rename_name=TextEdit::new("Taken.md"));rt.click("rename-apply");
  wait(&mut rt,|s|s.history.pending.is_empty());assert_eq!(fs::read(&took).unwrap(),b"protect");assert!(a.exists());key(&mut rt,Key::Escape);settle(&mut rt);
  context(&mut rt,id,"tab-rename");rt.update(|s,_|s.rename_name=TextEdit::new("B.md"));rt.click("rename-apply");wait(&mut rt,|s|s.tab_rename.is_none()&&s.history.pending.is_empty());assert!(!a.exists());assert_eq!(fs::read(&b).unwrap(),content.as_bytes());
  rt.state.history.shutdown();drop(rt);let mut rt=runtime(std::slice::from_ref(&b));rt.state.history.configure(settings.clone());let id=rt.state.active_id().unwrap();
  let list=snapshots(&mut rt,id);for original in initial{assert!(list.iter().any(|v|v.id==original.id&&v.label==original.label));}
  let rev=list.iter().find(|v|v.label=="review one").unwrap().id;rt.state.read_local_version(id,rev).unwrap();wait(&mut rt,|s|s.history.preview.is_some());
  assert_eq!(rt.state.history.preview.as_ref().unwrap().1,"original");fs::write(&a,b"new unrelated").unwrap();rt.update(|s,_|s.open(std::slice::from_ref(&a)));let id=rt.state.active_id().unwrap();assert!(snapshots(&mut rt,id).is_empty());assert_eq!(fs::read(&b).unwrap(),content.as_bytes());
 }
 #[test]
 fn busy_store_keeps_snapshot_name_and_failed_auto_is_not_a_durable_receipt() {
    use nomder_core::history::{History, Limits};
    let f = Fixture::new();
    let a = f.file("A.md","original");
    let profile = f.0.join("profile");
    fs::create_dir(&profile).unwrap();
    let locked = History::open(&profile, Limits::default()).unwrap();
    let mut rt = runtime(std::slice::from_ref(&a));
    rt.state.history.configure(profile);
    let id = rt.state.active_id().unwrap();

    context(&mut rt, id, "tab-create-snapshot");
    key(&mut rt, Key::Text("retry this name".into()));
    rt.click("history-create-apply");
    wait(&mut rt, |s| s.status.contains("Local history unavailable"));
    assert!(rt.find("history-snapshot-name").is_some());
    assert_eq!(rt.state.history.name.text, "retry this name");
    assert!(rt.state.history.naming_ticket.is_none());
    assert_eq!(fs::read(&a).unwrap(), b"original");
    rt.click("history-create-cancel");
    settle(&mut rt);

    edit(&mut rt, " changed");
    let first_saved = rt.state.active_doc().unwrap().editor().text.clone();
    more(&mut rt, "save");
    wait(&mut rt, |s| s.history.pending.is_empty());
    assert_eq!(fs::read(&a).unwrap(), first_saved.as_bytes());
    assert!(rt.state.history.seen.get(&id).is_none());
    assert!(locked.lookup(&a).unwrap().is_none());
    drop(locked);

    edit(&mut rt, " again");
    more(&mut rt, "save");
    wait(&mut rt, |s| s.history.seen.contains_key(&id));
    let rows = snapshots(&mut rt,id);
    let original = rows.iter().find(|v| v.label=="Original on disk").unwrap();
    rt.state.read_local_version(id,original.id).unwrap();
    wait(&mut rt,|s| s.history.preview.is_some());
    // Failed queue/storage must not replace the actual first original with
    // an already-edited version when the next save eventually succeeds.
    assert_eq!(rt.state.history.preview.as_ref().unwrap().1, "original");
 }

 #[test]
 fn cadence_observes_only_changed_saves_and_flushes_final_committed_bytes(){
    let f=Fixture::new();let a=f.file("A.md","original");let profile=f.0.join("profile");
    let mut rt=runtime(std::slice::from_ref(&a));rt.state.history.configure(profile.clone());
    let id=rt.state.active_id().unwrap();assert!(snapshots(&mut rt,id).is_empty());
    for _ in 0..5 {
        rt.update(|s,_|{
            let e=s.active_doc_mut().unwrap().editor_mut();e.set_caret(e.text.len());e.insert(" x");
            let i=s.active_index().unwrap();s.auto_save_at(i,a.clone()).unwrap();
        });
    }
    wait(&mut rt,|s|s.history.seen.contains_key(&id)&&s.history.pending.is_empty());
    let rows=snapshots(&mut rt,id);assert_eq!(rows.len(),1);assert_eq!(rows[0].label,"Original on disk");
    let saved=fs::read_to_string(&a).unwrap();
    rt.state.history.capture_epoch=Some(Instant::now()-Duration::from_secs(31));
    wait(&mut rt,|s|s.history.captures.get(&id).is_some_and(|state|state.cadence.flush_offer().is_none())&&s.history.pending.is_empty());
    let rows=snapshots(&mut rt,id);assert_eq!(rows.len(),2);
    rt.state.history.capture_epoch=Some(Instant::now()-Duration::from_secs(3600));rt.frame(1./60.);
    assert_eq!(snapshots(&mut rt,id).len(),2);assert_eq!(fs::read_to_string(&a).unwrap(),saved);
    rt.update(|s,_|{
        let e=s.active_doc_mut().unwrap().editor_mut();e.set_caret(e.text.len());e.insert(" final");let i=s.active_index().unwrap();s.auto_save_at(i,a.clone()).unwrap();
        assert!(s.close_inner(i));
    });
    rt.state.history.shutdown();drop(rt);
    let mut rt=runtime(std::slice::from_ref(&a));rt.state.history.configure(profile);
    let id=rt.state.active_id().unwrap();let rows=snapshots(&mut rt,id);assert_eq!(rows.len(),3);
    assert_eq!(fs::read_to_string(&a).unwrap(),format!("{saved} final"));
 }

}
