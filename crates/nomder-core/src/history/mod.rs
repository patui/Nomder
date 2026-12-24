//! Local-only source history. Not a document writer, draft replacement, or Undo implementation.
pub mod adapter;
pub mod rename;
mod disk;
mod format;
#[cfg(test)] mod tests;
#[cfg(test)] mod contract_tests;
use format::Index;
use std::{collections::BTreeSet,fs::{self,File},io,path::{Path,PathBuf}};
pub const MAX_BODY:usize=16*1024*1024;
fn err(s:&str)->io::Error{io::Error::other(s)}
#[derive(PartialEq,Eq,PartialOrd,Ord,Hash,Debug,Clone,Copy)]pub struct DocId(pub u64);
#[repr(u8)]#[derive(PartialEq,Eq,Debug,Clone,Copy)]pub enum Kind{Automatic=0,Named=1,BeforeRestore=2,External=3}
impl Kind{fn parse(v:u8)->io::Result<Self>{match v{0=>Ok(Self::Automatic),1=>Ok(Self::Named),2=>Ok(Self::BeforeRestore),3=>Ok(Self::External),_=>Err(err("Unknown snapshot reason"))}}}
#[derive(Debug,Clone)]pub struct Version{pub id:u64,pub doc:DocId,pub at:u64,pub kind:Kind,pub label:String,pub len:u64,sum:u64}
/// Original page order/cursor is retained; only the UI hides a verified redundant auto row.
#[derive(Debug,Clone)]pub struct WorkbenchPage{pub versions:Vec<Version>,pub hidden_id:Option<u64>,pub different_ids:Option<BTreeSet<u64>>}
#[derive(Clone,Copy)]pub struct Limits{pub bytes:u64,pub automatic_per_doc:usize,pub max_age_secs:u64}
impl Default for Limits{fn default()->Self{Self{bytes:200<<20,automatic_per_doc:128,max_age_secs:90*86400}}}
pub struct History{root:PathBuf, _guard:File, limits:Limits}
pub struct RecoveryView{root:PathBuf,index:Index}
fn selected<'a>(ix:&'a Index,doc:DocId,id:u64)->io::Result<&'a Version>{ix.versions.iter().find(|v|v.doc==doc&&v.id==id).ok_or_else(||err("Snapshot not found"))}
fn body(root:&Path,v:&Version)->io::Result<Vec<u8>>{let bytes=disk::limited(&disk::blob(root,v.id),MAX_BODY)?;if bytes.len()as u64!=v.len||format::checksum(&bytes)!=v.sum{return Err(err("Snapshot content is damaged"))}Ok(bytes)}
fn page(ix:&Index,doc:DocId,before:Option<u64>,limit:usize)->Vec<Version>{ix.versions.iter().rev().filter(|v|v.doc==doc&&before.is_none_or(|id|v.id<id)).take(limit.min(100)).cloned().collect()}
fn index_pair(root:&Path)->io::Result<([Option<Index>;2],Index)>{let ss=disk::indexes(root)?;let ix=disk::prior(&ss)?;
 if ix.generation==0 && fs::read_dir(root)?.any(|x|x.is_ok_and(|e|e.file_name()!="writer.lock")){return Err(err("Unindexed history files found; refusing initialization"))}
 Ok((ss,ix))}
fn assert_directory(state:&Path)->io::Result<()> {if !fs::symlink_metadata(state)?.is_dir(){return Err(err("State root must be an actual directory"))}Ok(())}
impl History {
 /// A single per-user writer. If another instance owns it or the store is damaged, editing must still work.
 pub fn open(state:&Path,limits:Limits)->io::Result<Self>{assert_directory(state)?;let root=state.join("history-v1");disk::private_dir(&root)?;let guard=disk::lock(&root)?;let _=index_pair(&root)?;
  Ok(Self{root,_guard:guard,limits})}
 fn current(&self)->io::Result<Index>{Ok(index_pair(&self.root)?.1)}
 fn reserve(&self,needed:u64)->io::Result<()>{if disk::usage(&self.root)?.checked_add(needed).is_none_or(|n|n>self.limits.bytes){return Err(err("Local history budget exhausted; no original file was changed"))}Ok(())}
 fn commit(&self,mut ix:Index,payload:Option<(u64,&[u8])>)->io::Result<()>{
  let(ss,current)=index_pair(&self.root)?;if current.generation!=ix.generation{return Err(err("History transaction is stale"))}
  ix.generation=ix.generation.checked_add(1).ok_or_else(||err("Generation overflow"))?;let i=(ix.generation%2)as usize;
  let encoded=ix.encode()?;let reserve=disk::charge(encoded.len()as u64).checked_add(payload.map_or(0,|(_,b)|disk::charge(b.len() as u64))).ok_or_else(||err("Budget overflow"))?;
  self.reserve(reserve)?;if let Some((id,bytes))=payload{disk::publish(&self.root,&disk::blob(&self.root,id),bytes,true)?;failure_point("after-body");}
  disk::publish(&self.root,&disk::slot(&self.root,i),&encoded,false)?;failure_point("after-index");
  // Only remove verified bodies that were owned by the overwritten generation and are unreferenced by BOTH remaining indexes. Unknown/orphan data stays untouched.
  if let Some(old)=&ss[i]{let retained=ix.versions.iter().chain(ss[1-i].iter().flat_map(|j|j.versions.iter())).map(|v|v.id).collect::<BTreeSet<_>>();
   for v in &old.versions{if !retained.contains(&v.id)&&body(&self.root,v).is_ok(){fs::remove_file(disk::blob(&self.root,v.id))?;}} disk::sync(&self.root)?;}
  Ok(())
 }
 pub fn bind(&self,canonical:Option<&Path>)->io::Result<DocId>{
  if canonical.is_some_and(|p|!p.is_absolute()){return Err(err("Expected an absolute canonical document path"))}
  let mut ix=self.current()?;if let Some(path)=canonical{if let Some((&id,_))=ix.docs.iter().find(|(_,p)|p.as_deref()==Some(path)){return Ok(id)}}
  let id=DocId(ix.allocate()?);ix.docs.insert(id,canonical.map(Path::to_owned));self.commit(ix,None)?;Ok(id)
 }
 /// Successful user-confirmed rename only. Cancel/failed rename MUST NOT call this. Save As binds a distinct ID; external replace at the same canonical path keeps its timeline.
 pub fn confirm_rename(&self,id:DocId,from:&Path,to:&Path)->io::Result<()>{
  if !to.is_absolute()||from==to{return Err(err("Invalid rename target"))}let mut ix=self.current()?;
  if ix.docs.get(&id).and_then(|p|p.as_deref())!=Some(from){return Err(err("Rename source binding changed"))}
  if ix.docs.values().any(|p|p.as_deref()==Some(to)){return Err(err("Rename target has another history"))}
  ix.docs.insert(id,Some(to.into()));self.commit(ix,None)
 }
 pub fn versions(&self,doc:DocId,before:Option<u64>,limit:usize)->io::Result<Vec<Version>>{Ok(page(&self.current()?,doc,before,limit))}
 /// Uses the existing verified index and at most one exact body read. Hash/length only reject
 /// equality, never prove it. A damaged matching body stays visible instead of hiding history.
 pub fn versions_for_workbench(&self,doc:DocId,before:Option<u64>,limit:usize,working:Option<&[u8]>)->io::Result<WorkbenchPage>{
  let ix=self.current()?;let versions=page(&ix,doc,before,limit);
  let mut result=WorkbenchPage{versions,hidden_id:None,different_ids:None};
  if let Some(bytes)=working.filter(|b|b.len()<=MAX_BODY){
   let sum=format::checksum(bytes);let len=bytes.len()as u64;
   result.different_ids=Some(result.versions.iter().filter(|v|v.len!=len||v.sum!=sum).map(|v|v.id).collect());
   if let Some(v)=ix.versions.iter().rev().find(|v|v.doc==doc&&v.kind==Kind::Automatic&&v.label.is_empty()){
    if result.versions.iter().any(|row|row.id==v.id)&&v.len==len&&v.sum==sum&&body(&self.root,v).is_ok_and(|old|old==bytes){result.hidden_id=Some(v.id);}
   }
  }
  Ok(result)
 }
 pub fn read(&self,doc:DocId,id:u64)->io::Result<Vec<u8>>{body(&self.root,selected(&self.current()?,doc,id)?)}
 /// Reject oversized revisions from verified metadata before allocating their payload. No partial comparison.
 pub fn read_bounded(&self, doc:DocId, id:u64, limit:usize)->io::Result<Vec<u8>>{
  let ix=self.current()?;let v=selected(&ix,doc,id)?;
  if v.len>limit.min(MAX_BODY) as u64 {return Err(err("Snapshot exceeds the interactive comparison limit"))}
  let bytes=disk::limited(&disk::blob(&self.root,v.id),limit.min(MAX_BODY))?;
  if bytes.len()as u64!=v.len||format::checksum(&bytes)!=v.sum{return Err(err("Snapshot content is damaged"))} Ok(bytes)
 }
 /// Idempotent capture of an actual old on-disk baseline. A delayed worker
 /// receipt or a lifecycle flush may retry the same original after another
 /// version was inserted. Do not confuse this with ordinary A→B→A edits,
 /// which remain meaningful and use capture() unchanged.
 pub fn capture_original(&self,doc:DocId,at:u64,bytes:&[u8])->io::Result<u64>{
  if bytes.len()>MAX_BODY||std::str::from_utf8(bytes).is_err(){return Err(err("Unsupported history input"))}
  let ix=self.current()?;if !ix.docs.contains_key(&doc){return Err(err("Document binding not found"))}
  let sum=format::checksum(bytes);
  for v in ix.versions.iter().rev().filter(|v|v.doc==doc&&v.kind==Kind::Automatic&&v.label=="Original on disk"&&v.len==bytes.len() as u64&&v.sum==sum){
    if body(&self.root,v)?==bytes{return Ok(v.id)}
  }
  self.capture(doc,at,Kind::Automatic,"Original on disk",bytes)
 }
 pub fn capture(&self,doc:DocId,at:u64,kind:Kind,label:&str,bytes:&[u8])->io::Result<u64>{
  if bytes.len()>MAX_BODY||std::str::from_utf8(bytes).is_err()||label.len()>256{return Err(err("Unsupported history input"))}
  let mut ix=self.current()?;if !ix.docs.contains_key(&doc){return Err(err("Document binding not found"))}
  let sum=format::checksum(bytes);if let Some(last)=ix.versions.iter().rev().find(|v|v.doc==doc){
   if last.len==bytes.len()as u64&&last.sum==sum&&body(&self.root,last)?==bytes && (kind==Kind::Automatic||last.kind==kind&&last.label==label){return Ok(last.id)}
  }
  if kind==Kind::Automatic && self.limits.automatic_per_doc==0{return Err(err("Automatic capture disabled"))}
  let mut id=ix.allocate()?;while disk::regular(&disk::blob(&self.root,id))?.is_some(){id=ix.allocate()?}
  ix.versions.push(Version{id,doc,at,len:bytes.len() as u64,sum,kind,label:label.into()});
  Self::retain(&mut ix,self.limits,at);self.commit(ix,Some((id,bytes)))?;Ok(id)
 }
 fn retain(ix:&mut Index,limits:Limits,now:u64){
  let mut counts=std::collections::BTreeMap::new();let mut keep=BTreeSet::new();
  for v in ix.versions.iter().rev(){if v.kind!=Kind::Automatic{keep.insert(v.id);continue}let count=counts.entry(v.doc).or_insert(0usize);if *count<limits.automatic_per_doc&&now.saturating_sub(v.at)<=limits.max_age_secs{*count+=1;keep.insert(v.id);}}ix.versions.retain(|v|keep.contains(&v.id));
 }
 /// Explicit age/count retention. A second metadata commit retires fall-back references safely.
 pub fn prune(&self,now:u64)->io::Result<()>{let mut ix=self.current()?;Self::retain(&mut ix,self.limits,now);self.commit(ix,None)?;self.commit(self.current()?,None)}
}
impl RecoveryView{
 /// Explicit, read-only recovery. Never silently writes a healthy snapshot over a damaged index.
 pub fn open(state:&Path)->io::Result<Self>{assert_directory(state)?;let root=state.join("history-v1");let meta=fs::symlink_metadata(&root)?;if !meta.is_dir(){return Err(err("Invalid history directory"))}
  let index=(0..2).filter_map(|i|disk::limited(&disk::slot(&root,i),format::MAX_INDEX).ok().and_then(|b|Index::decode(&b).ok()).filter(|x|x.generation%2==i as u64)).max_by_key(|x|x.generation).ok_or_else(||err("No intact history index"))?;
  Ok(Self{root,index})}
 pub fn versions(&self,doc:DocId,before:Option<u64>,limit:usize)->Vec<Version>{page(&self.index,doc,before,limit)}
 pub fn read(&self,doc:DocId,id:u64)->io::Result<Vec<u8>>{body(&self.root,selected(&self.index,doc,id)?)}
}
#[cfg(not(test))]fn failure_point(_:&str){}
#[cfg(test)]fn failure_point(point:&str){if std::env::var("NOMDER_H1_ABORT_TEST").ok().as_deref()==Some(point){std::process::abort()}}
