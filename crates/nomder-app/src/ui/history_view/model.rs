//! The history route is independent of the shared sidebar shell and the editable buffer.
use nomder_core::history::{DocId,History,Kind,Version,WorkbenchPage};
use rune::TextEdit;
use super::hunk_map::Plan;
use rune_kit::diff::{Annotation,DiffMode,DiffState,FileDiff,PreparedDiff};
use std::{io,sync::Arc};

#[derive(Clone)]
pub struct Stamp { route:Arc<()>, serial:u64 }
impl Stamp { pub fn same(&self, rhs:&Self)->bool {self.serial==rhs.serial && Arc::ptr_eq(&self.route,&rhs.route)} }
#[derive(Clone)]
pub struct Row { pub version:Version,pub day:String,pub clock:String,pub reason:String,pub auto_pick:bool }
// Accurate local dates and time zones are supplied by the host, never hard-coded as "Today".
pub fn read_page(h:&History,doc:DocId,before:Option<u64>,query:&str,
                 label:impl Fn(u64)->(String,String))->io::Result<(Vec<Row>,Option<u64>)>{
    let versions=h.versions(doc,before,100)?;
    Ok(rows_from(versions,query,label))
}
pub fn rows_from(versions:Vec<Version>,query:&str,label:impl Fn(u64)->(String,String))->(Vec<Row>,Option<u64>){
    rows_from_workbench(WorkbenchPage{versions,hidden_id:None,different_ids:None},query,label)
}
pub fn rows_from_workbench(page:WorkbenchPage,query:&str,label:impl Fn(u64)->(String,String))->(Vec<Row>,Option<u64>){
    let WorkbenchPage{versions,hidden_id,different_ids}=page;
    let next=if versions.len()==100 {versions.last().map(|r|r.id)} else {None};
    let query=query.trim().to_lowercase();
    let rows=versions.into_iter().filter_map(|v|{
        if hidden_id==Some(v.id){return None}
        let auto_pick=different_ids.as_ref().is_none_or(|ids|ids.contains(&v.id));
        let (day,clock)=label(v.at);
        let reason=if !v.label.is_empty() {v.label.clone()} else {match v.kind {
            Kind::Automatic=>"Automatic snapshot",Kind::Named=>"Manual snapshot",
            Kind::External=>"External update",Kind::BeforeRestore=>"Before restore"
        }.into()};
        let matches=query.is_empty()||format!("{} {} {reason} Revision {}",day,clock,v.id).to_lowercase().contains(&query);
        matches.then_some(Row{version:v,day,clock,reason,auto_pick})
    }).collect();
    (rows,next)
}
/// A single source-backed native diff provides layout AND immutable mapping inputs.
pub struct Ready {state:PreparedDiff,changes:usize,added:usize,removed:usize,mapping:Result<Plan,&'static str>,expand_short:bool}
impl Ready{
 pub const MAX_BYTES:usize=1<<20;
 pub fn prepare(file:&str,old:&str,current:&str,bom:bool)->Result<Self,&'static str>{
  if old.len().max(current.len())>Self::MAX_BYTES||old.lines().count().max(current.lines().count())>20000{return Err("This version is too large for interactive comparison.")}
  let diff=FileDiff::from_texts_with_context(file,old,current,3);
  let (changes,added,removed)=(diff.hunks.len(),diff.additions(),diff.deletions());
  let mapping=Plan::from_native(&diff,Self::MAX_BYTES-usize::from(bom)*3);
  Ok(Self{state:PreparedDiff::with_options(vec![diff],DiffMode::Split,false,None),changes,added,removed,mapping,expand_short:old.lines().count().max(current.lines().count())<=300})
 }
}
#[derive(Clone,Copy,PartialEq,Eq)]pub enum RestoreStage{Idle,Confirm,Protecting}
pub enum Phase{Pick,Loading,Ready,Error(String)}
pub struct Model{
 pub file:String,pub query:TextEdit,pub rows:Vec<Row>,pub current_id:Option<u64>,pub selected:Option<u64>,
 pub next:Option<u64>,pub load_pending:bool,pub page_error:Option<String>,pub phase:Phase,pub diff:DiffState,
 pub changes:usize,pub added:usize,pub removed:usize,mapping:Option<Plan>,pub map_issue:Option<&'static str>,pub part:Option<u64>,pub confirmation:u64,pub writable:bool,pub restore:RestoreStage,
 pub saved:bool,pub can_manage:bool,pub narrow_compare:bool,pub status:String,pub storage_summary:String,
 route:Arc<()>,page_generation:u64,compare_generation:u64,pub rows_generation:u64,
}
impl Model{
 pub fn new(name:String)->Self{ Self{file:name,query:TextEdit::new(String::new()),rows:vec![],current_id:None,selected:None,
  next:None,load_pending:false,page_error:None,phase:Phase::Pick,diff:DiffState::new(vec![]),changes:0,added:0,removed:0,mapping:None,map_issue:None,part:None,confirmation:0,
  writable:false,restore:RestoreStage::Idle,saved:false,can_manage:false,narrow_compare:false,status:String::new(),storage_summary:String::new(),
  route:Arc::new(()),page_generation:0,compare_generation:0,rows_generation:0}}
 fn token(&self,serial:u64)->Stamp{Stamp{route:self.route.clone(),serial}}
 pub fn page_stamp(&self)->Stamp{self.token(self.page_generation)}
 pub fn compare_stamp(&self)->Stamp{self.token(self.compare_generation)}
 pub fn query_reset(&mut self)->Stamp{self.invalidate_compare();self.rows.clear();self.next=None;self.load_pending=true;self.page_error=None;self.page_generation+=1;self.rows_generation+=1;self.page_stamp()}
 pub fn more(&mut self)->Option<(Stamp,u64)>{if self.load_pending{return None}let before=self.next?;self.page_generation+=1;self.load_pending=true;self.page_error=None;Some((self.page_stamp(),before))}
 pub fn deliver_page(&mut self,t:&Stamp,result:Result<(Vec<Row>,Option<u64>),String>)->bool{
  if !self.load_pending||!t.same(&self.page_stamp()){return false}self.load_pending=false;
  match result{Ok((rows,next))=>{self.rows.extend(rows);self.next=next;self.rows_generation+=1;},Err(e)=>self.page_error=Some(e)}true
 }
 pub fn choose(&mut self,id:u64)->Option<Stamp>{if !self.rows.iter().any(|r|r.version.id==id){return None}
  self.restore=RestoreStage::Idle;self.writable=false;self.compare_generation+=1;self.selected=Some(id);self.phase=Phase::Loading;self.narrow_compare=true;self.mapping=None;self.map_issue=None;self.part=None;Some(self.compare_stamp())}
 pub fn invalidate_compare(&mut self){self.restore=RestoreStage::Idle;self.writable=false;self.compare_generation+=1;self.phase=Phase::Pick;self.mapping=None;self.map_issue=None;self.part=None;self.selected=None;}
 pub fn deliver_compare(&mut self,stamp:&Stamp,result:Result<Ready,String>)->bool{
  if !matches!(self.phase,Phase::Loading)||!stamp.same(&self.compare_stamp()){return false}
  match result{Err(e)=>self.phase=Phase::Error(e),Ok(r)=>{let mut diff=r.state.into_state();
   if r.expand_short {diff.set_gaps_expanded(true);}
   match r.mapping{Ok(plan)=>{
    diff.set_annotations(plan.changes.iter().map(|c|Annotation::new(0,c.at,c.id.to_string())).collect());
    self.mapping=Some(plan);self.map_issue=None;
   },Err(e)=>{self.mapping=None;self.map_issue=Some(e);}}
   self.diff=diff;self.changes=r.changes;self.added=r.added;self.removed=r.removed;self.phase=Phase::Ready;}}true
 }
 fn change(&self,id:u64)->Option<&super::hunk_map::Change>{
  let i=usize::try_from(id.checked_sub(1)?).ok()?;
  self.mapping.as_ref()?.changes.get(i).filter(|c|c.id==id)
 }
 pub fn change_count(&self)->Option<usize>{self.mapping.as_ref().map(|p|p.changes.len())}
 pub fn part_label(&self,id:u64)->Option<String>{let c=self.change(id)?;let first=c.current_lines.start+1;
   Some(if !c.within_limit{format!("Change {id} would exceed the 1 MiB interactive limit")}
    else if c.current_lines.is_empty(){format!("Change {id}: insert at current line {first}")}
    else if c.current_lines.len()==1{format!("Change {id}: current line {first}")}
    else{format!("Change {id}: current lines {first}–{}",c.current_lines.end)})}
 pub fn begin_restore(&mut self,part:Option<u64>){self.part=part;self.confirmation=self.confirmation.wrapping_add(1);self.restore=RestoreStage::Confirm;}
 pub fn merged_part(&self,stamp:&Stamp,id:u64,current:&str,target:&str)->Result<String,&'static str>{
   if !self.allows(stamp,Some(id))||self.part!=Some(id){return Err("The selected change is no longer available.")}
   let file=self.diff.files().first().ok_or("No active native comparison.")?;
   self.mapping.as_ref().ok_or("Partial restore is unavailable.")?.replacement(id,file,current,target)
 }
 pub fn can_restore(&self)->bool{self.writable&&matches!(self.phase,Phase::Ready)&&self.selected.is_some()}
 pub fn allows(&self,stamp:&Stamp,part:Option<u64>)->bool{stamp.same(&self.compare_stamp())&&self.can_restore()&&part.is_none_or(|id|self.change(id).is_some_and(|c|c.within_limit))}
}
