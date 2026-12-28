//! Single worker; the UI never opens the history database or waits for disk I/O.
use nomder_core::history::{History,Kind,Limits,Version,WorkbenchPage,MAX_BODY};
use std::{
    fs,io,path::{Path,PathBuf},sync::{Arc,atomic::{AtomicUsize,Ordering},mpsc::{self,Receiver,Sender}},
    thread::{self,JoinHandle},time::{SystemTime,UNIX_EPOCH},
};
use super::super::tab_rename::HistorySource;
use nomder_core::history::{DocId,adapter::{Binding,Input,PreparedRestore,RestoreRequest}};
const BYTES:usize=2*MAX_BODY;
const ITEMS:usize=64;
pub(super) type Identify=fn(&Path,(u64,u64),&[u8])->io::Result<bool>;
fn error(s:&str)->io::Error{io::Error::other(s)}
fn now()->u64{SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()}
#[derive(Default)]struct Usage{bytes:AtomicUsize,jobs:AtomicUsize}
struct Permit{usage:Arc<Usage>,bytes:usize}
impl Permit{fn release_working_bytes(&mut self){self.usage.bytes.fetch_sub(self.bytes,Ordering::AcqRel);self.bytes=0;}}
impl Drop for Permit{fn drop(&mut self){self.usage.bytes.fetch_sub(self.bytes,Ordering::AcqRel);self.usage.jobs.fetch_sub(1,Ordering::AcqRel);}}
impl Usage{
 fn take(self:&Arc<Self>,n:usize)->io::Result<Permit>{
   self.jobs.try_update(Ordering::AcqRel,Ordering::Acquire,|v|(v<ITEMS).then_some(v+1)).map_err(|_|error("Local history queue is full"))?;
   if self.bytes.try_update(Ordering::AcqRel,Ordering::Acquire,|v|v.checked_add(n).filter(|v|*v<=BYTES)).is_err(){self.jobs.fetch_sub(1,Ordering::AcqRel);return Err(error("Local history capture budget is busy"))}
   Ok(Permit{usage:self.clone(),bytes:n})
 }
}
pub(super) struct Text<'a>{pub text:&'a str,pub bom:bool}
impl Text<'_>{fn len(&self)->io::Result<usize>{self.text.len().checked_add(if self.bom{3}else{0}).filter(|v|*v<=MAX_BODY).ok_or_else(||error("Large documents are not captured"))}
 pub(super) fn bytes(self)->Vec<u8>{let mut v=Vec::with_capacity(self.text.len()+if self.bom{3}else{0});if self.bom{v.extend_from_slice(&[0xef,0xbb,0xbf])}v.extend_from_slice(self.text.as_bytes());v}}
pub(super) enum Reply{Saved(u64),Page(Vec<Version>),WorkbenchPage(WorkbenchPage),Preview(String,u64),CompareSource(String,Option<Arc<HistorySource>>),Prepared(PreparedRestore),MoveReady,Resolved}
pub(super) struct Done{pub ticket:u64,pub result:io::Result<Reply>,_permit:Option<Permit>}
enum Task{
 Restore{path:PathBuf, doc:DocId, guard:Arc<HistorySource>, input:Input, baseline:Arc<[u8]>, revision:u64, limit:usize},
 Capture{path:PathBuf,before:Option<Vec<u8>>,after:Vec<u8>,kind:Kind,label:String},
 Move{from:PathBuf,to:PathBuf,id:(u64,u64),baseline:Vec<u8>},Resolve,
 Page{path:PathBuf,before:Option<u64>},WorkbenchPage{path:PathBuf,before:Option<u64>,working:Option<Vec<u8>>},Preview{path:PathBuf,id:u64}, CompareSource{path:PathBuf,id:u64,limit:usize},
}
struct Message{ticket:u64,task:Task,permit:Option<Permit>}
pub(super) struct Service{tx:Option<Sender<Message>>,rx:Receiver<Done>,worker:Option<JoinHandle<()>>,usage:Arc<Usage>,serial:u64}
impl Service{
 pub fn start(state:PathBuf,identify:Identify)->io::Result<Self>{
  let(tx,receiver)=mpsc::channel::<Message>();let(sender,rx)=mpsc::channel();let usage=Arc::new(Usage::default());
  let worker=thread::Builder::new().name("nomder-local-history".into()).spawn(move||{
    let mut store:Option<History>=None;let mut held=std::collections::VecDeque::<Message>::new();let mut staged=false;
    loop {
      let first=if staged {None} else {held.pop_front()};
      let msg=match first.or_else(||receiver.recv().ok()){Some(m)=>m,None=>{
       if staged{if let Some(h)=&store{if let Err(e)=h.resolve_move(identify){crate::diag_eprintln!("Nomder: pending local history rename is protected: {e}");}}
        staged=false;if !held.is_empty(){continue;}}
       break;}};
      if staged && !matches!(&msg.task,Task::Resolve){held.push_back(msg);continue;}
      let resolving=matches!(&msg.task,Task::Resolve);
      let workbench=matches!(&msg.task,Task::WorkbenchPage{..});
      let result=(||{
      if store.is_none(){let mut dirs=fs::DirBuilder::new();dirs.recursive(true);
       #[cfg(unix)]{use std::os::unix::fs::DirBuilderExt;dirs.mode(0o700);}
       dirs.create(&state)?;let h=History::open(&state,Limits::default())?;h.resolve_move(identify)?;store=Some(h)}
      let h=store.as_ref().unwrap();
      if !matches!(&msg.task,Task::Resolve)&&h.pending_move()?.is_some(){return Err(error("A pending document rename must finish before accessing local history"))}
      match msg.task{
       Task::Capture{path,before,after,kind,label}=>{let doc=h.bind(Some(&path))?;let at=now();
        // Preserve the actual baseline of this transaction even if an unsaved named checkpoint already exists.
        // capture() deduplicates adjacent automatic content, including repeated pending save observations.
        if let Some(b)=before{if kind==Kind::External{if b!=after{h.capture(doc,at,Kind::External,"Before external change",&b)?;}}else{h.capture_original(doc,at,&b)?;}}
        let id=if kind==Kind::Automatic&&label=="Original on disk"{h.capture_original(doc,at,&after)?}else{h.capture(doc,at,kind,&label,&after)?};
        Ok(Reply::Saved(id))}
       Task::Page{path,before}=>Ok(Reply::Page(match h.lookup(&path)?{Some(d)=>h.versions(d,before,100)?,None=>vec![]})),
       Task::WorkbenchPage{path,before,working}=>Ok(Reply::WorkbenchPage(match h.lookup(&path)?{Some(d)=>h.versions_for_workbench(d,before,100,working.as_deref())?,None=>WorkbenchPage{versions:vec![],hidden_id:None,different_ids:None}})),
       Task::Preview{path,id}=>{let d=h.lookup(&path)?.ok_or_else(||error("No history for this file"))?;let v=h.read(d,id)?;let len=v.len()as u64;
        let s=std::str::from_utf8(&v).map_err(|_|error("Snapshot is not UTF-8"))?;let mut end=s.len().min(8192);while !s.is_char_boundary(end){end-=1}Ok(Reply::Preview(s[..end].into(),len))}
       Task::CompareSource{path,id,limit}=>{
        let doc=h.lookup(&path)?.ok_or_else(||error("No history for this file"))?;
        let bytes=h.read_bounded(doc,id,limit)?;
        let text=String::from_utf8(bytes).map_err(|_|error("Snapshot is not UTF-8"))?;
        Ok(Reply::CompareSource(text,HistorySource::open(&path).ok().map(Arc::new)))
       }
       Task::Restore{path,doc,guard,input,baseline,revision,limit}=>{
        if h.lookup(&path)?!=Some(doc){return Err(error("The document history changed."))}
        guard.verify(&baseline)?;
        let prepared=RestoreRequest::begin(input,revision,now(),true,false)?.prepare_bounded(h,limit)?;
        guard.verify(&baseline)?;
        Ok(Reply::Prepared(prepared))
       }
       Task::Move{from,to,id,baseline}=>{h.stage_move(&from,&to,id,&baseline,now())?;Ok(Reply::MoveReady)}
       Task::Resolve=>{h.resolve_move(identify)?;Ok(Reply::Resolved)}
      }
    })();
    // Retain the bound until the UI consumes each result. Results cannot grow without bound if idle.
    if matches!(&result,Ok(Reply::MoveReady)){staged=true;}if resolving{staged=false;}
    let mut permit=msg.permit;
    // The bounded working copy and at most one comparison body have both been released.
    // Keep the job count until the small page reply is consumed, but allow the next page.
    if workbench{if let Some(p)=permit.as_mut(){p.release_working_bytes()}}
    if sender.send(Done{ticket:msg.ticket,result,_permit:permit}).is_err(){break}
    }
  })?;
  Ok(Self{tx:Some(tx),rx,worker:Some(worker),usage,serial:0})
 }
 fn send(&mut self,permit:Option<Permit>,task:Task)->io::Result<u64>{
  self.serial=self.serial.checked_add(1).ok_or_else(||error("Local history request ID exhausted"))?;
  self.tx.as_ref().ok_or_else(||error("Local history is stopped"))?.send(Message{ticket:self.serial,task,permit}).map_err(|_|error("Local history worker stopped"))?;Ok(self.serial)
 }
 pub fn capture(&mut self,path:&Path,before:Option<Text<'_>>,after:Text<'_>,kind:Kind,label:&str)->io::Result<u64>{
  if label.len()>256{return Err(error("Snapshot name is too long"))}let n=before.as_ref().map(Text::len).transpose()?.unwrap_or(0)+after.len()?;
  let permit=self.usage.take(n)?;self.send(Some(permit),Task::Capture{path:path.into(),before:before.map(Text::bytes),after:after.bytes(),kind,label:label.into()})
 }
 pub fn stage_move(&mut self,from:&Path,to:&Path,id:(u64,u64),baseline:Text<'_>)->io::Result<u64>{let permit=self.usage.take(baseline.len()?)?;
  self.send(Some(permit),Task::Move{from:from.into(),to:to.into(),id,baseline:baseline.bytes()})}
 pub fn resolve_move(&mut self)->io::Result<u64>{
  // One priority receipt per prepared move. Never reject cleanup because a concurrent capture filled the byte budget.
  self.send(None,Task::Resolve)
 }
 pub fn page(&mut self,path:&Path,before:Option<u64>)->io::Result<u64>{let p=self.usage.take(32768)?;self.send(Some(p),Task::Page{path:path.into(),before})}
 pub fn workbench_page(&mut self,path:&Path,before:Option<u64>,working:Option<Text<'_>>)->io::Result<u64>{
  let n=working.as_ref().map(Text::len).transpose()?.unwrap_or(0);
  let permit=self.usage.take(n.saturating_mul(2).max(32768))?;
  self.send(Some(permit),Task::WorkbenchPage{path:path.into(),before,working:working.map(Text::bytes)})
 }
 pub fn preview(&mut self,path:&Path,id:u64)->io::Result<u64>{let p=self.usage.take(8192)?;self.send(Some(p),Task::Preview{path:path.into(),id})}
 pub fn compare_source(&mut self,path:&Path,id:u64,limit:usize)->io::Result<u64>{
  let p=self.usage.take(limit)?;self.send(Some(p),Task::CompareSource{path:path.into(),id,limit})
 }
 pub fn prepare_restore(&mut self,path:&Path,doc:DocId,open:Arc<()>,generation:u64,guard:Arc<HistorySource>,revision:u64,current:Text<'_>,baseline:Text<'_>,limit:usize)->io::Result<u64>{
  let n=current.len()?;let b=baseline.len()?;
  if n>limit||b>limit{return Err(error("Interactive restore exceeds the verified size limit."))}
  // Reserve both source copies, returned target and two verification buffers before allocating.
  let permit=self.usage.take(n+b+3*limit)?;
  let input=Input::freeze(&Binding::for_open(doc,open),generation,current.bytes().into())?;
  self.send(Some(permit),Task::Restore{path:path.into(),doc,guard,input,baseline:baseline.bytes().into(),revision,limit})
 }
 pub fn try_done(&self)->Option<Done>{self.rx.try_recv().ok()}
 pub fn finish(&mut self){drop(self.tx.take());if let Some(t)=self.worker.take(){let _=t.join();}}
}
impl Drop for Service{fn drop(&mut self){self.finish()}}
#[cfg(test)]#[path="service/tests.rs"]mod tests;
