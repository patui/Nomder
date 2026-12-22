//! Write-ahead identity transfer. Never renames or writes the source file itself.
use super::{disk,format,DocId,History,Kind,err};
use std::{fs,io,path::{Path,PathBuf}};
const LIMIT:usize=2*32768+96;
const MARK:&[u8;8]=b"NMDMOVE1";
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct PendingMove{pub doc:DocId,pub from:PathBuf,pub to:PathBuf,pub physical:(u64,u64),pub baseline:u64}
fn put(v:&mut Vec<u8>,n:u64){v.extend(n.to_le_bytes())}
fn u(s:&mut &[u8])->io::Result<u64>{let (a,b)=s.split_at_checked(8).ok_or_else(||err("Truncated rename intent"))?;*s=b;Ok(u64::from_le_bytes(a.try_into().unwrap()))}
impl PendingMove{
 fn encode(&self)->io::Result<Vec<u8>>{let mut b=MARK.to_vec();for n in [self.doc.0,self.physical.0,self.physical.1,self.baseline]{put(&mut b,n)}
  for p in [&self.from,&self.to]{let raw=crate::recent::encode_path(p);if raw.len()>32768{return Err(err("History rename path too long"))}put(&mut b,raw.len()as u64);b.extend(raw)}
  let sum=format::checksum(&b);put(&mut b,sum);Ok(b)}
 fn decode(b:&[u8])->io::Result<Self>{let (src,c)=b.split_at_checked(b.len().checked_sub(8).ok_or_else(||err("Missing rename intent"))?).ok_or_else(||err("Invalid rename intent"))?;
  if format::checksum(src)!=u64::from_le_bytes(c.try_into().unwrap()){return Err(err("Damaged rename intent; history is protected"))}
  let mut s=src.strip_prefix(MARK).ok_or_else(||err("Unsupported rename intent"))?;let doc=DocId(u(&mut s)?);let physical=(u(&mut s)?,u(&mut s)?);let baseline=u(&mut s)?;
  let mut path=||->io::Result<PathBuf>{let n=usize::try_from(u(&mut s)?).map_err(|_|err("Invalid path length"))?;let (a,b)=s.split_at_checked(n).ok_or_else(||err("Truncated rename path"))?;s=b;
   crate::recent::decode_path(a).filter(|p|p.is_absolute()).ok_or_else(||err("Invalid rename path"))};let from=path()?;let to=path()?;
  if !s.is_empty()||from==to||doc.0==0{return Err(err("Invalid rename binding"))}Ok(Self{doc,from,to,physical,baseline})}
}
impl History{
 pub fn lookup(&self,path:&Path)->io::Result<Option<DocId>>{Ok(self.current()?.docs.into_iter().find_map(|(id,p)|(p.as_deref()==Some(path)).then_some(id)))}
 pub fn pending_move(&self)->io::Result<Option<PendingMove>>{let f=self.root.join("rename.pending");if disk::regular(&f)?.is_none(){return Ok(None)}Ok(Some(PendingMove::decode(&disk::limited(&f,LIMIT)?)?))}
 /// Call before the App's verified no-overwrite move. No path content is inferred from names.
 pub fn stage_move(&self,from:&Path,to:&Path,physical:(u64,u64),disk_baseline:&[u8],at:u64)->io::Result<Option<PendingMove>>{
  if !from.is_absolute()||!to.is_absolute()||from==to||self.pending_move()?.is_some(){return Err(err("Another rename requires resolution"))}
  if self.lookup(to)?.is_some(){return Err(err("The target has a distinct local history"))}
  let Some(doc)=self.lookup(from)? else{return Ok(None)};let baseline=self.capture(doc,at,Kind::Automatic,"",disk_baseline)?;
  let plan=PendingMove{doc,from:from.into(),to:to.into(),physical,baseline};let bytes=plan.encode()?;self.reserve(disk::charge(bytes.len()as u64))?;disk::publish(&self.root,&self.root.join("rename.pending"),&bytes,true)?;Ok(Some(plan))
 }
 /// Run on a worker after success, cancel, failure OR process restart, using a fresh physical observation.
 /// Observe only reads bounded regular files; it must return whether BOTH identity and baseline bytes match.
 pub fn resolve_move(&self,observe:impl Fn(&Path,(u64,u64),&[u8])->io::Result<bool>)->io::Result<()>{
  let Some(p)=self.pending_move()?else{return Ok(())};let baseline=self.read(p.doc,p.baseline)?;
  let from=observe(&p.from,p.physical,&baseline)?;let to=observe(&p.to,p.physical,&baseline)?;
  match (from,to){(true,false) if self.lookup(&p.from)?==Some(p.doc)=>{},(false,true)=>{
   if self.lookup(&p.to)?!=Some(p.doc){self.confirm_rename(p.doc,&p.from,&p.to)?;}
  },_=>return Err(err("Cannot verify a pending rename; history was left untouched"))}
  fs::remove_file(self.root.join("rename.pending"))?;disk::sync(&self.root)
 }
}
