//! Bounded, local, content-free table diagnostics. Use the existing app_log
//! queue and rotation, never a separate logger or content-bearing payload.
use crate::app_log::{self, Level, Value as V};
use nomder_core::{live_edit::{CellAddress, Projection, Refusal, TableProjectionReason}, table_edit::Row};
use std::{cell::RefCell, collections::VecDeque, time::{Duration, Instant}};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    Accepted, Noop, Stale, Guarded, ImeActive, Boundary, Structural, Limit,
    ExternalConflict, RecoveryUnavailable, MissingGeometry, InvalidOffset, Pending, Unsupported, ImeCanceled,
}
impl Outcome {
    fn code(self)->&'static str {
        match self {
            Self::Accepted=>"accepted",Self::Noop=>"noop",Self::Stale=>"stale",
            Self::Guarded=>"guarded",Self::ImeActive=>"ime_active",Self::Boundary=>"boundary",
            Self::Structural=>"structural",Self::Limit=>"limit",Self::ExternalConflict=>"external_conflict",
            Self::RecoveryUnavailable=>"recovery_unavailable",Self::MissingGeometry=>"missing_geometry",
            Self::InvalidOffset=>"invalid_offset",Self::Pending=>"pending",Self::Unsupported=>"unsupported",Self::ImeCanceled=>"ime_canceled",
        }
    }
    fn level(self)->Level {
        if matches!(self,Self::Accepted|Self::Noop|Self::ImeCanceled){Level::Info}else{Level::Warn}
    }
}
impl From<Refusal> for Outcome {
    fn from(r:Refusal)->Self {
        match r {
            Refusal::Limit=>Self::Limit,Refusal::Boundary=>Self::Boundary,
            Refusal::Structural=>Self::Structural,Refusal::Stale=>Self::Stale,
        }
    }
}
fn row(a:CellAddress)->u64 {
    match a.row {Row::Header=>0,Row::Body(n)=>(n+1)as u64}
}
fn count(x:usize)->V {V::Count(x as u64)}
fn micros(start:Instant)->u64 {start.elapsed().as_micros().min(u64::MAX as u128)as u64}
pub(super) fn pointer(a:CellAddress,model:u64,revision:u64,offset:Option<usize>,xy:Option<(f32,f32)>,outcome:Outcome,started:Instant){
    let mut fields=vec![
        ("mode",V::Code("live")),("outcome",V::Code(outcome.code())),
        ("table_offset",count(a.table_start)),("row",V::Count(row(a))),("column",count(a.column)),
        ("model",V::Count(model)),("source_rev",V::Count(revision)),
        ("has_offset",V::Flag(offset.is_some())),("offset",count(offset.unwrap_or(0))),
        ("has_point",V::Flag(xy.is_some())),("elapsed_us",V::Count(micros(started))),
    ];
    if let Some((x,y))=xy {
        if x.is_finite()&&y.is_finite(){
            fields.extend([("window_x_pt",V::Count(x.round().max(0.)as u64)),("window_y_pt",V::Count(y.round().max(0.)as u64))]);
        }
    }
    app_log::log(outcome.level(),"live_table","pointer_entry",&fields);
}
// A view-only failure may repaint every frame. Bound storage and dedupe both
// the same source revision and consecutive rapid failures at one table.
thread_local!{static NOTICES:RefCell<VecDeque<(u64,u64,usize,Outcome,Instant)>>=const{RefCell::new(VecDeque::new())};}
fn notice_once(model:u64,rev:u64,offset:usize,code:Outcome)->bool{
    let now=Instant::now();
    NOTICES.with(|v|{
        let mut v=v.borrow_mut();
        if let Some(i)=v.iter().position(|n|n.0==model&&n.2==offset&&n.3==code){
            let prior=v[i];
            if prior.1==rev||now.saturating_duration_since(prior.4)<Duration::from_secs(1){return false;}
            v.remove(i);
        }
        if v.len()==64{v.pop_front();}
        v.push_back((model,rev,offset,code,now));true
    })
}
pub(crate) fn geometry_once(model:u64,rev:u64,offset:usize,stale:bool){
    let code=if stale{Outcome::Stale}else{Outcome::MissingGeometry};
    if notice_once(model,rev,offset,code){
        app_log::log(Level::Warn,"live_table","geometry_fallback",&[
            ("mode",V::Code("live")),("outcome",V::Code(code.code())),("model",V::Count(model)),
            ("source_rev",V::Count(rev)),("table_offset",count(offset)),
        ]);
    }
}


#[derive(Clone,Copy,PartialEq,Eq)]
pub(super) enum Operation {Input,Delete,Format,Paste,Cut,ImeCommit,ImePin,Undo,Redo}
impl Operation {
    fn code(self)->&'static str {
        match self {Self::Input=>"input",Self::Delete=>"delete",Self::Format=>"format",Self::Paste=>"paste",
            Self::Cut=>"cut",Self::ImeCommit=>"ime_commit",Self::ImePin=>"ime_pin",
            Self::Undo=>"undo",Self::Redo=>"redo"}
    }
}
#[derive(Clone,Copy)]
pub(super) struct Stamp {
    pub address:CellAddress,pub model:u64,pub revision:u64,pub epoch:u64,pub field_revision:u64,
    pub local:(usize,usize),pub source:(usize,usize),pub source_bytes:usize,pub visible_bytes:usize,
}
struct Aggregate {op:Operation,before:Stamp,after:Stamp,started:Instant,count:u64,conflict:bool}
/// First actual accepted ordinary edit emits immediately. Continuous typing
/// emits at most twice per second with the real initial/final certified
/// selection and revision of aggregated transactions. Flush on discrete
/// command, refusal or leaf-owner retirement (including mode/tab exit).
#[derive(Default)]
pub(super) struct Rate {last:Option<Instant>,pending:Option<Aggregate>}
impl Rate {
    pub fn input(&mut self,before:Stamp,after:Stamp,started:Instant,conflict:bool){
        self.input_at(before,after,started,conflict,Instant::now())
    }
    pub fn delete_repeat(&mut self,before:Stamp,after:Stamp,started:Instant,conflict:bool){
        self.add(Operation::Delete,before,after,started,conflict,Instant::now())
    }
    fn input_at(&mut self,before:Stamp,after:Stamp,started:Instant,conflict:bool,now:Instant){
        self.add(Operation::Input,before,after,started,conflict,now);
    }
    fn add(&mut self,op:Operation,before:Stamp,after:Stamp,started:Instant,conflict:bool,now:Instant){
        if self.pending.as_ref().is_some_and(|a|a.op!=op){self.flush();}
        match self.pending.as_mut(){
            Some(a)=>{a.after=after;a.count=a.count.saturating_add(1);a.conflict|=conflict;}
            None=>{self.pending=Some(Aggregate{op,before,after,started,count:1,conflict});}
        }
        if self.last.is_none_or(|t|now.saturating_duration_since(t)>=Duration::from_millis(500)){
            self.flush();
            self.last=Some(now);
        }
    }
    pub fn flush(&mut self){
        if let Some(a)=self.pending.take(){
            transaction(a.op,Outcome::Accepted,a.before,a.after,a.started,a.count,a.conflict);
        }
    }
}
impl Drop for Rate{
    fn drop(&mut self){self.flush();}
}

pub(super) fn delete_intent(outcome:Outcome,before:Stamp,after:Stamp,started:Instant,conflict:bool,repeat:bool){
    // Repeated exact failures are bounded; real discrete refusal is visible.
    if repeat&&outcome!=Outcome::Accepted&&!notice_once(before.model,before.revision,before.address.table_start,outcome){return}
    transaction(Operation::Delete,outcome,before,after,started,1,conflict)
}
pub(super) fn transaction(op:Operation,outcome:Outcome,before:Stamp,after:Stamp,started:Instant,counted:u64,conflict:bool){
    app_log::log(outcome.level(),"live_table","cell_transaction",&[
        ("operation",V::Code(op.code())),("outcome",V::Code(outcome.code())),("mode",V::Code("live")),
        ("table_offset",count(before.address.table_start)),("row",V::Count(row(before.address))),("column",count(before.address.column)),
        ("model",V::Count(before.model)),("source_rev_before",V::Count(before.revision)),("source_rev_after",V::Count(after.revision)),
        ("input_epoch",V::Count(before.epoch)),("field_rev_before",V::Count(before.field_revision)),("field_rev_after",V::Count(after.field_revision)),
        ("local_anchor_before",count(before.local.0)),("local_focus_before",count(before.local.1)),
        ("local_anchor_after",count(after.local.0)),("local_focus_after",count(after.local.1)),
        ("source_anchor_before",count(before.source.0)),("source_focus_before",count(before.source.1)),
        ("source_anchor_after",count(after.source.0)),("source_focus_after",count(after.source.1)),
        ("source_bytes_before",count(before.source_bytes)),("source_bytes_after",count(after.source_bytes)),
        ("visible_bytes_before",count(before.visible_bytes)),("visible_bytes_after",count(after.visible_bytes)),
        ("sampled_operations",V::Count(counted)),("conflict",V::Flag(conflict)),("elapsed_us",V::Count(micros(started))),
    ]);
}
thread_local!{static PROJECTION_NOTICES:RefCell<VecDeque<(u64,u64,usize,TableProjectionReason,Instant)>>=const{RefCell::new(VecDeque::new())};}
fn projection_once(model:u64,rev:u64,offset:usize,reason:TableProjectionReason)->bool{
    let now=Instant::now();
    PROJECTION_NOTICES.with(|v|{
        let mut v=v.borrow_mut();
        if let Some(i)=v.iter().position(|n|n.0==model&&n.2==offset&&n.3==reason){
            let prior=v[i];
            if prior.1==rev||now.saturating_duration_since(prior.4)<Duration::from_secs(1){return false;}
            v.remove(i);
        }
        if v.len()==64{v.pop_front();}
        v.push_back((model,rev,offset,reason,now));true
    })
}
pub(super) fn projection(view:&Projection,model:u64,rev:u64,source_bytes:usize,trigger:&'static str,started:Instant){
    for t in &view.table_diagnostics {
        if trigger=="refresh"&&!projection_once(model,rev,t.offset,t.reason){continue;}
        app_log::log(if t.reason==TableProjectionReason::Native{Level::Info}else{Level::Warn},"live_table","projection",&[
            ("mode",V::Code("live")),("trigger",V::Code(trigger)),("reason",V::Code(t.reason.code())),
            ("model",V::Count(model)),("source_rev",V::Count(rev)),("source_bytes",count(source_bytes)),
            ("table_offset",count(t.offset)),("table_bytes",count(t.bytes)),("rows",count(t.rows)),("columns",count(t.columns)),
            ("elapsed_us",V::Count(micros(started))),
        ]);
    }
    if view.table_diagnostics_omitted>0&&notice_once(model,rev,usize::MAX-1,Outcome::Limit){
        app_log::log(Level::Info,"live_table","projection_capped",&[
            ("model",V::Count(model)),("source_rev",V::Count(rev)),("omitted",count(view.table_diagnostics_omitted)),
        ]);
    }
}
pub(super) fn projection_failure(model:u64,rev:u64,bytes:usize,reason:Refusal,started:Instant){
    let why=Outcome::from(reason);
    if !notice_once(model,rev,usize::MAX,why){return;}
    app_log::log(Level::Warn,"live_table","projection_failure",&[
        ("mode",V::Code("live")),("reason",V::Code(why.code())),("model",V::Count(model)),
        ("source_rev",V::Count(rev)),("source_bytes",count(bytes)),("elapsed_us",V::Count(micros(started))),
    ]);
}
pub(super) fn structural(a:CellAddress,model:u64,before:u64,after:u64,source:(usize,usize),command:&'static str,outcome:Outcome,started:Instant){
    app_log::log(outcome.level(),"live_table","structure_transaction",&[
        ("mode",V::Code("live")),("command",V::Code(command)),("outcome",V::Code(outcome.code())),
        ("table_offset",count(a.table_start)),("row",V::Count(row(a))),("column",count(a.column)),
        ("model",V::Count(model)),("source_rev_before",V::Count(before)),("source_rev_after",V::Count(after)),
        ("source_anchor_before",count(source.0)),("source_focus_before",count(source.1)),("elapsed_us",V::Count(micros(started))),
    ]);
}
pub(super) fn history(op:Operation,outcome:Outcome,model:u64,before:u64,after:u64,tables:usize,changed:bool){
    app_log::log(outcome.level(),"live_table","history",&[
        ("mode",V::Code("live")),("operation",V::Code(op.code())),("outcome",V::Code(outcome.code())),("model",V::Count(model)),
        ("source_rev_before",V::Count(before)),("source_rev_after",V::Count(after)),("table_count",count(tables)),("table_changed",V::Flag(changed)),
    ]);
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn typed_table_diagnostics_bounded_and_content_free(){
        let a=CellAddress{table_start:789,row:Row::Body(2),column:1};
        let before=Stamp{address:a,model:71,revision:31,epoch:4,field_revision:8,local:(6,2),source:(801,797),source_bytes:2048,visible_bytes:12};
        let after=Stamp{revision:32,field_revision:9,local:(4,4),source:(804,804),..before};
        let now=Instant::now();let old=app_log::captured().len();
        let mut rate=Rate::default();
        rate.input_at(before,after,now,false,now);
        for _ in 0..20{rate.input_at(before,after,now,false,now+Duration::from_millis(200));}
        assert_eq!(rate.pending.as_ref().map(|a|a.count),Some(20));rate.flush();assert!(rate.pending.is_none());
        pointer(a,71,31,Some(6),Some((12.,34.)),Outcome::Accepted,Instant::now());
        geometry_once(71,90123,789,true);geometry_once(71,90123,789,true);
        let records=app_log::captured();let rows=&records[old..];
        assert_eq!(rows.iter().filter(|r|r.contains("\"event\":\"cell_transaction\"")).count(),2);
        assert!(rows.iter().any(|r|r.contains("\"event\":\"cell_transaction\"")&&r.contains("\"sampled_operations\":20")&&r.contains("\"source_rev_after\":32")));
        assert!(rows.iter().any(|r|r.contains("\"event\":\"pointer_entry\"")&&r.contains("\"offset\":6")));
        assert_eq!(rows.iter().filter(|r|r.contains("\"event\":\"geometry_fallback\"")&&r.contains("\"source_rev\":90123")).count(),1);
        assert!(rows.iter().all(|r|!r.contains("https://")&&!r.contains(".md")&&!r.contains("clipboard_text")&&!r.contains("ime_text")&&!r.contains("\"path\"")));
    }
}
