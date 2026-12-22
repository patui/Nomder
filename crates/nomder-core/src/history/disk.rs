use super::{err,format::{Index,MAX_INDEX}};
use std::{fs::{self,File,OpenOptions},io::{self,Read,Write},path::{Path,PathBuf}};
#[cfg(unix)]use std::os::unix::fs::{OpenOptionsExt,PermissionsExt,MetadataExt,DirBuilderExt};
pub(super) fn private_dir(p:&Path)->io::Result<()>{
  match fs::symlink_metadata(p) {Ok(m)=>{if !m.is_dir(){return Err(err("History path is not a private directory"))}
    #[cfg(unix)] if m.mode() & 0o077!=0 || m.uid()!=fs::metadata(p.parent().ok_or_else(||err("No state directory"))?)?.uid(){return Err(err("History directory is not private"))}
    Ok(())},Err(e) if e.kind()==io::ErrorKind::NotFound=>{let mut d=fs::DirBuilder::new();#[cfg(unix)]d.mode(0o700);d.create(p)},Err(e)=>Err(e)}
}
pub(super) fn regular(p:&Path)->io::Result<Option<fs::Metadata>>{
 match fs::symlink_metadata(p){Ok(m)=>{if !m.is_file(){return Err(err("Unexpected file type in history store"))}
  #[cfg(unix)]if m.nlink()!=1||m.permissions().mode()&0o077!=0{return Err(err("History file is linked or public"))} Ok(Some(m))},
 Err(e)if e.kind()==io::ErrorKind::NotFound=>Ok(None),Err(e)=>Err(e)}
}
fn new_file(p:&Path)->io::Result<File>{let mut o=OpenOptions::new();o.read(true).write(true).create_new(true);#[cfg(unix)]o.mode(0o600);o.open(p)}
pub(super) fn sync(root:&Path)->io::Result<()>{#[cfg(unix)]{File::open(root)?.sync_all()?;}#[cfg(not(unix))]let _=root;Ok(())}
pub(super) fn lock(root:&Path)->io::Result<File>{let p=root.join("writer.lock");let f=match regular(&p)?{Some(_)=>OpenOptions::new().read(true).write(true).open(p)?,None=>new_file(&p)?};f.try_lock().map_err(|_|err("Local history already in use"))?;Ok(f)}
pub(super) fn limited(p:&Path,limit:usize)->io::Result<Vec<u8>>{let m=regular(p)?.ok_or_else(||err("History file missing"))?;if m.len()>limit as u64{return Err(err("History file exceeds limit"))}let mut data=vec![];File::open(p)?.take(limit as u64+1).read_to_end(&mut data)?;if data.len()>limit{return Err(err("History read exceeded limit"))}Ok(data)}
pub(super) fn slot(root:&Path,i:usize)->PathBuf{root.join(if i==0{"index.0"}else{"index.1"})}
pub(super) fn indexes(root:&Path)->io::Result<[Option<Index>;2]>{let mut v=[None,None];for (i,val) in v.iter_mut().enumerate(){let p=slot(root,i);if regular(&p)?.is_some(){let ix=Index::decode(&limited(&p,MAX_INDEX)?)?;if ix.generation%2!=i as u64{return Err(err("Unexpected history generation"))}*val=Some(ix)}} Ok(v)}
pub(super) fn prior(idx:&[Option<Index>;2])->io::Result<Index>{let mut v=idx.iter().flatten().collect::<Vec<_>>();v.sort_by_key(|x|x.generation);match v.as_slice(){[]=>Ok(Index{next:1,..Index::default()}),[a] if a.generation==1=>Ok((*a).clone()),[a,b] if a.generation.checked_add(1)==Some(b.generation)=>Ok((*b).clone()),_=>Err(err("History generation missing; use read-only recovery"))}}
pub(super) fn charge(size:u64)->u64{size.max(1).div_ceil(4096).saturating_mul(4096)}
pub(super) fn usage(root:&Path)->io::Result<u64>{let mut total=0u64;for ent in fs::read_dir(root)?{let m=fs::symlink_metadata(ent?.path())?;if !m.is_file(){return Err(err("Unexpected non-file in history directory"))}let billed=charge(m.len());#[cfg(unix)]let billed=billed.max(m.blocks().saturating_mul(512));total=total.checked_add(billed).ok_or_else(||err("Budget accounting overflow"))?}Ok(total)}
pub(super) fn blob(root:&Path,id:u64)->PathBuf{root.join(format!("revision-{id:016x}.md"))}
pub(super) fn publish(root:&Path,p:&Path,bytes:&[u8],create:bool)->io::Result<()>{
 // A private sibling is synced before publish; no user/source path reaches this helper.
 // Existing files::replace creates temp via default umask. History needs 0600 from creation.
 let mut seq=0u64;let(tmp,mut f)=loop{let t=root.join(format!(".temp-{}-{seq}",std::process::id()));match new_file(&t){Ok(f)=>break(t,f),Err(e)if e.kind()==io::ErrorKind::AlreadyExists=>{seq=seq.checked_add(1).ok_or_else(||err("Temporary name exhausted"))?},Err(e)=>return Err(e)}};
 let task=(||{f.write_all(bytes)?;f.sync_all()?;drop(f);if create && fs::symlink_metadata(p).is_ok(){return Err(err("Refusing to replace an existing revision"))}
 // All writers hold the store lock; parent is per-user private.
 fs::rename(&tmp,p)?;sync(root)})();if task.is_err(){let _=fs::remove_file(&tmp);}task
}
