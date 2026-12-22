//! Host-facing receipts and off-UI work. No source paths, disk writes to Markdown documents,
//! editors or undo stacks are exposed here. The host applies one accepted edit using its own engine.
use super::{DocId,History,Kind,MAX_BODY,err};
use std::{collections::VecDeque,io,sync::Arc};
const QUEUE_JOBS:usize=64;
const QUEUE_BYTES:usize=2*MAX_BODY;
/// Durable history identity plus a token unique to ONE opened tab, including close/reopen ABA.
#[derive(Clone)]pub struct Binding{doc:DocId,open:Arc<()>}
impl Binding{pub fn for_open(doc:DocId,open:Arc<()>)->Self{Self{doc,open}} pub fn opened(doc:DocId)->Self{Self{doc,open:Arc::new(())}}pub fn document(&self)->DocId{self.doc}fn same(&self,other:&Self)->bool{self.doc==other.doc&&Arc::ptr_eq(&self.open,&other.open)}}
#[derive(Clone)]pub struct Input{binding:Binding,generation:u64,raw:Arc<[u8]>}
impl Input{
 pub fn freeze(binding:&Binding,generation:u64,raw:Arc<[u8]>)->io::Result<Self>{if raw.len()>MAX_BODY||std::str::from_utf8(&raw).is_err(){return Err(err("Unsupported editor snapshot"))}Ok(Self{binding:binding.clone(),generation,raw})}
 fn matches(&self,other:&Self)->bool{self.generation==other.generation&&self.binding.same(&other.binding)&&(Arc::ptr_eq(&self.raw,&other.raw)||self.raw.as_ref()==other.raw.as_ref())}
}
#[derive(Clone)]pub struct CaptureJob{token:Arc<()>,input:Input,kind:Kind,label:String,at:u64}
pub struct CaptureResult{token:Arc<()>,pub version:io::Result<u64>,pub doc:DocId}
impl CaptureJob{
 /// Call on a worker. Successful writes may be historical even if the active editor has moved on.
 pub fn run(self,history:&History)->CaptureResult{let doc=self.input.binding.doc;let version=history.capture(doc,self.at,self.kind,&self.label,&self.input.raw);CaptureResult{token:self.token,doc,version}}
}
#[derive(Default)]pub struct CaptureQueue{pending:VecDeque<CaptureJob>,inflight:Option<(Arc<()>,usize)>,bytes:usize}
impl CaptureQueue{
 /// Do not clear dirty flags (even on Ok). Adjacent waiting automatic saves for the same binding
 /// coalesce; user-named and pre-restore captures are never silently dropped.
 pub fn push(&mut self,input:Input,kind:Kind,label:&str,at:u64)->io::Result<()>{
  if label.len()>256{return Err(err("Snapshot name too long"))}
  let coalesce=kind==Kind::Automatic&&self.pending.back().is_some_and(|j|j.kind==Kind::Automatic&&j.input.binding.same(&input.binding));
  let last=if coalesce{self.pending.back().unwrap().input.raw.len()}else{0};
  let new=self.bytes.checked_sub(last).and_then(|n|n.checked_add(input.raw.len())).ok_or_else(||err("Capture queue accounting overflow"))?;
  if new>QUEUE_BYTES||(!coalesce&&self.pending.len()+usize::from(self.inflight.is_some())>=QUEUE_JOBS){return Err(err("Local history queue is full"))}
  if coalesce && self.pending.back().is_some_and(|j|j.input.generation>input.generation){return Err(err("Outdated automatic capture"))}
  let job=CaptureJob{token:Arc::new(()),input,kind,label:label.into(),at};
  if coalesce{self.pending.pop_back();}self.bytes=new;self.pending.push_back(job);Ok(())
 }
 pub fn start(&mut self)->Option<CaptureJob>{if self.inflight.is_some(){return None}let job=self.pending.pop_front()?;self.inflight=Some((job.token.clone(),job.input.raw.len()));Some(job)}
 pub fn finish(&mut self,done:CaptureResult)->io::Result<u64>{let Some((token,size))=&self.inflight else{return Err(err("No inflight capture"))};if !Arc::ptr_eq(token,&done.token){return Err(err("Wrong capture receipt"))}
  self.bytes-=*size;self.inflight=None;done.version}
 pub fn reserved(&self)->usize{self.bytes}
}
pub struct RestoreRequest{source:Input,target:u64,at:u64}
pub struct PreparedRestore{source:Input,body:Vec<u8>,protected:u64}
impl RestoreRequest{
 pub fn begin(source:Input,target:u64,at:u64,editable:bool,external_conflict:bool)->io::Result<Self>{if !editable||external_conflict{return Err(err("Document cannot be safely restored"))}Ok(Self{source,target,at})}
 /// Worker side: resolve actual disk bytes, persist pre-restore protection, verify persisted bytes.
 pub fn prepare(self,history:&History)->io::Result<PreparedRestore>{
  self.prepare_bounded(history,MAX_BODY)
 }
 pub fn prepare_bounded(self,history:&History,max_bytes:usize)->io::Result<PreparedRestore>{
  let d=self.source.binding.doc;let body=history.read_bounded(d,self.target,max_bytes)?;let v=history.capture(d,self.at,Kind::BeforeRestore,"Before restore",&self.source.raw)?;
  if history.read(d,v)?.as_slice()!=&*self.source.raw{return Err(err("Pre-restore protection did not verify"))}
  Ok(PreparedRestore{source:self.source,body,protected:v})
 }
}
impl PreparedRestore{
 pub fn protected_snapshot(&self)->u64{self.protected}
 /// UI side immediately before an existing one-step editor undo transaction. Does not write disk.
 pub fn into_replacement(self,current:&Input,editable:bool,external_conflict:bool)->io::Result<Vec<u8>>{
  if !editable||external_conflict||!self.source.matches(current){return Err(err("Document changed while preparing restore"))}Ok(self.body)
 }
}
#[cfg(test)]mod tests;
