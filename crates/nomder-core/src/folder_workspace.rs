//! Local-only ordered workspace roots and lazy expanded/selection paths.
//! Native path encoding matches session/recent storage, with bounded input
//! and atomic publication. No document payloads or directory enumeration.
use crate::{files::replace,recent::{decode_path,encode_path,state_dir}};
use std::{collections::HashSet,fs,io::Read,path::{Component,Path,PathBuf}};
const MAGIC:&[u8]=b"Nomder folder workspace v1\0";
pub const MAX_ROOTS:usize=32;
pub const MAX_EXPANDED:usize=4096;
const MAX_PATH:usize=64*1024;
const MAX_FILE:usize=8*1024*1024+MAGIC.len();

#[derive(Clone,Debug,Default,PartialEq,Eq)]
pub struct Snapshot {
    pub roots:Vec<Root>,
    pub selected:Option<(PathBuf,PathBuf)>, // root, relative native path
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Root {
    pub path:PathBuf,
    pub expanded:Vec<PathBuf>, // relative path; empty is the root itself
}
#[derive(Default)]
pub struct Store {
    file:Option<PathBuf>,
    value:Snapshot,
    error:Option<String>,
}
impl Store {
    pub fn load_user()->Self{
        state_dir().map(|path|Self::load(path.join("folder-workspace-v1"))).unwrap_or_default()
    }
    pub fn load(file:PathBuf)->Self{
        let result=match fs::File::open(&file){
            Ok(f)=>{let mut bytes=Vec::new();f.take((MAX_FILE+1)as u64).read_to_end(&mut bytes)
                .map_err(|e|e.to_string()).and_then(|_|decode(&bytes).ok_or_else(||"Invalid folder workspace state".into()))},
            Err(e)if e.kind()==std::io::ErrorKind::NotFound=>Ok(Snapshot::default()),
            Err(e)=>Err(e.to_string()),
        };
        match result{
            Ok(value)=>Self{file:Some(file),value,error:None},
            Err(error)=>Self{file:Some(file),value:Snapshot::default(),error:Some(error)},
        }
    }
    pub fn value(&self)->&Snapshot{&self.value}
    pub fn error(&self)->Option<&str>{self.error.as_deref()}
    pub fn save(&mut self,value:Snapshot)->Result<(),String>{
        if value==self.value{return Ok(())}
        let data=encode(&value).ok_or("Workspace folder state exceeds its safe bounds.")?;
        if let Some(file)=&self.file{
            let parent=file.parent().ok_or("Missing workspace state directory")?;
            fs::create_dir_all(parent).map_err(|e|e.to_string())?;
            replace(file,&data,false,||Ok(()))?;
        }
        self.value=value;self.error=None;Ok(())
    }
}
fn valid_root(p:&Path)->bool{
    p.is_absolute()&&!p.components().any(|part|matches!(part,Component::ParentDir|Component::CurDir))
}
fn valid_relative(p:&Path)->bool{
    let mut parts=p.components();let mut count=0;
    while let Some(part)=parts.next(){
        count+=1;
        let Component::Normal(name)=part else{return false};
        if count>32||name.to_str().is_some_and(|s|s.eq_ignore_ascii_case(".git")){return false}
    }
    !p.is_absolute()
}
fn push_path(dst:&mut Vec<u8>,p:&Path)->Option<()>{
    let raw=encode_path(p);
    if raw.len()>MAX_PATH||dst.len().checked_add(raw.len()+4)?>MAX_FILE{return None}
    dst.extend_from_slice(&(raw.len()as u32).to_le_bytes());dst.extend_from_slice(&raw);Some(())
}
fn encode(s:&Snapshot)->Option<Vec<u8>>{
    if s.roots.len()>MAX_ROOTS{return None}
    let mut roots=HashSet::new();let mut count=0;let mut out=MAGIC.to_vec();
    out.extend_from_slice(&(s.roots.len()as u32).to_le_bytes());
    for root in &s.roots{
        if !valid_root(&root.path)||!roots.insert(&root.path){return None}
        push_path(&mut out,&root.path)?;
        count+=root.expanded.len();
        if count>MAX_EXPANDED{return None}
        out.extend_from_slice(&(root.expanded.len()as u32).to_le_bytes());
        let mut expanded=HashSet::new();
        for path in &root.expanded{
            if !valid_relative(path)||!expanded.insert(path){return None}
            push_path(&mut out,path)?;
        }
    }
    if let Some((root,path))=&s.selected{
        if !roots.contains(root)||!valid_relative(path){return None}
        out.push(1);push_path(&mut out,root)?;push_path(&mut out,path)?;
    }else{out.push(0)}
    (out.len()<=MAX_FILE).then_some(out)
}
fn word(input:&mut &[u8])->Option<usize>{
    let (n,rest)=input.split_at_checked(4)?;*input=rest;
    Some(u32::from_le_bytes(n.try_into().ok()?)as usize)
}
fn pull_path(input:&mut &[u8])->Option<PathBuf>{
    let count=word(input)?;if count>MAX_PATH{return None}
    let (raw,rest)=input.split_at_checked(count)?;*input=rest;
    // The encoded empty native path intentionally represents the root.
    decode_path(raw)
}
fn decode(data:&[u8])->Option<Snapshot>{
    if data.len()>MAX_FILE{return None}
    let mut input=data.strip_prefix(MAGIC)?;
    let n=word(&mut input)?;if n>MAX_ROOTS{return None}
    let mut roots=Vec::with_capacity(n);let mut total:usize=0;
    for _ in 0..n{
        let path=pull_path(&mut input)?;let count=word(&mut input)?;
        total=total.checked_add(count)?;if total>MAX_EXPANDED{return None}
        let mut expanded=Vec::with_capacity(count);
        for _ in 0..count{expanded.push(pull_path(&mut input)?)}
        roots.push(Root{path,expanded});
    }
    let (&tag,rest)=input.split_first()?;input=rest;
    let selected=match tag{0=>None,1=>Some((pull_path(&mut input)?,pull_path(&mut input)?)),_=>return None};
    if !input.is_empty(){return None}
    let s=Snapshot{roots,selected};
    // Repeat the complete validation for decoded paths, duplicates and containment.
    encode(&s)?;Some(s)
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn ordered_roots_and_relative_paths_round_trip_with_empty_root_expansion(){
        let base=std::env::current_dir().unwrap();let a=base.join("项目 A");let b=base.join("Imported");
        let s=Snapshot{roots:vec![Root{path:a.clone(),expanded:vec![PathBuf::new(),PathBuf::from("Guide")]},Root{path:b.clone(),expanded:vec![]}],selected:Some((b,PathBuf::from("note.md")))};
        assert_eq!(decode(&encode(&s).unwrap()),Some(s));
    }
    #[test]
    fn bad_paths_and_duplicates_fail_closed(){
        let base=std::env::current_dir().unwrap();
        let root=Root{path:base,expanded:vec![PathBuf::from("../escape")]};
        assert!(encode(&Snapshot{roots:vec![root.clone()],selected:None}).is_none());
        let root=Root{expanded:vec![],..root};
        assert!(encode(&Snapshot{roots:vec![root.clone(),root],selected:None}).is_none());
        assert!(decode(b"wrong").is_none());
    }
}
