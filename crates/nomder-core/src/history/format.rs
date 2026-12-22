//! Bounded local metadata; no document bodies or editor coordinates in the index.
use super::{DocId,Kind,Version,err};
use std::{collections::{BTreeMap,BTreeSet},io,path::PathBuf};
const MAGIC:&[u8;8]=b"NMDHIS01";
pub(super) const MAX_INDEX:usize=8<<20;
pub(super) const MAX_RECORDS:usize=32768;
#[derive(Default,Clone,Debug)]
pub(super) struct Index {pub generation:u64,pub next:u64,pub docs:BTreeMap<DocId,Option<PathBuf>>,pub versions:Vec<Version>}
pub(super) fn checksum(bytes:&[u8])->u64 {
  // Accidental corruption detection only. Never used as the sole basis for content deduplication.
  bytes.iter().fold(0xcbf29ce484222325u64,|h,b|(h^u64::from(*b)).wrapping_mul(0x100000001b3))
}
fn u(w:&mut Vec<u8>,v:u64){w.extend(v.to_le_bytes())}
fn b(w:&mut Vec<u8>,v:&[u8]){u(w,v.len() as u64);w.extend_from_slice(v)}
struct R<'a>(&'a [u8]);
impl<'a> R<'a>{
 fn take(&mut self,n:usize)->io::Result<&'a [u8]>{let(head,rest)=self.0.split_at_checked(n).ok_or_else(||err("Truncated history index"))?;self.0=rest;Ok(head)}
 fn u(&mut self)->io::Result<u64>{Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))}
 fn count(&mut self,n:usize)->io::Result<usize>{let v=usize::try_from(self.u()?).map_err(|_|err("Length overflow"))?;if v>n{Err(err("Index field exceeds limit"))}else{Ok(v)}}
 fn bytes(&mut self,n:usize)->io::Result<&'a [u8]>{let l=self.count(n)?;self.take(l)}
}
impl Index{
 pub fn encode(&self)->io::Result<Vec<u8>>{
  if self.docs.len().saturating_add(self.versions.len())>MAX_RECORDS{return Err(err("History record limit reached"))}
  let mut w=MAGIC.to_vec();u(&mut w,self.generation);u(&mut w,self.next);u(&mut w,self.docs.len() as u64);
  for (id,p) in &self.docs{u(&mut w,id.0);let token=p.as_deref().map(crate::recent::encode_path).unwrap_or_default();if token.len()>32768{return Err(err("Path too long"))}b(&mut w,&token);}
  u(&mut w,self.versions.len() as u64);
  for v in &self.versions{for n in [v.id,v.doc.0,v.at,v.len,v.sum]{u(&mut w,n)}w.push(v.kind as u8);b(&mut w,v.label.as_bytes());}
  if w.len()+8>MAX_INDEX{return Err(err("History index cap reached"))}let c=checksum(&w);u(&mut w,c);Ok(w)
 }
 pub fn decode(data:&[u8])->io::Result<Self>{
  if !(48..=MAX_INDEX).contains(&data.len()){return Err(err("Invalid history index length"))}
  let (body,trailer)=data.split_at(data.len()-8);if checksum(body)!=u64::from_le_bytes(trailer.try_into().unwrap()){return Err(err("History index damaged"))}
  let mut r=R(body);if r.take(8)?!=MAGIC{return Err(err("Unknown history schema"))}
  let generation=r.u()?;let next=r.u()?;if generation==0 || next==0{return Err(err("Invalid sequence"))}
  let n=r.count(MAX_RECORDS)?;let mut docs=BTreeMap::new();let mut paths=BTreeSet::new();
  for _ in 0..n{let id=DocId(r.u()?);let p=r.bytes(32768)?;let path=if p.is_empty(){None}else{let p=crate::recent::decode_path(p).ok_or_else(||err("Invalid stored path"))?;if !p.is_absolute()||!paths.insert(p.clone()){return Err(err("Ambiguous file binding"))}Some(p)};
   if id.0==0|| id.0>=next||docs.insert(id,path).is_some(){return Err(err("Invalid document ID"))}}
  let m=r.count(MAX_RECORDS-n)?;let mut versions=Vec::with_capacity(m);let mut last=0;
  for _ in 0..m{let id=r.u()?;let doc=DocId(r.u()?);let at=r.u()?;let len=r.u()?;let sum=r.u()?;let kind=Kind::parse(r.take(1)?[0])?;
   let label=std::str::from_utf8(r.bytes(256)?).map_err(|_|err("Invalid label"))?.to_string();
   if id<=last||id>=next||docs.contains_key(&DocId(id))||!docs.contains_key(&doc)||len>super::MAX_BODY as u64{return Err(err("Invalid revision"))}
   last=id;versions.push(Version{id,doc,at,len,sum,label,kind});}
  if !r.0.is_empty(){return Err(err("Trailing history index data"))}
  Ok(Self{generation,next,docs,versions})
 }
 pub fn allocate(&mut self)->io::Result<u64>{let id=self.next;self.next=id.checked_add(1).ok_or_else(||err("History sequence exhausted"))?;Ok(id)}
}
