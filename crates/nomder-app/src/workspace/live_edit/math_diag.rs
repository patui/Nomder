//! Bounded typed local diagnostics. Never emit TeX, source/path, selection text,
//! clipboard or IME contents. Rune's public generation is not a Ready/Failed API.
use crate::app_log::{self,Level,Value as V};
use nomder_core::live_edit::{MathProjectionReason,Projection,Refusal};
use std::{cell::RefCell,collections::VecDeque,time::{Duration,Instant}};
#[derive(Clone,Copy)]
pub(crate) enum Command{Open,BeginInsert,Edit,Insert,Remove,Source,Cancel}
impl Command{pub(super) fn code(self)->&'static str{match self{Self::Open=>"open",Self::BeginInsert=>"begin_insert",Self::Edit=>"edit",Self::Insert=>"insert",Self::Remove=>"remove",Self::Source=>"source",Self::Cancel=>"cancel"}}}
#[derive(Clone,Copy)]
pub(crate) enum Outcome{Accepted,Noop,Stale,Guarded,Conflict,Structural,Boundary,Limit}
impl Outcome{pub(super) fn code(self)->&'static str{match self{Self::Accepted=>"accepted",Self::Noop=>"noop",Self::Stale=>"stale",Self::Guarded=>"guarded",Self::Conflict=>"external_conflict",Self::Structural=>"structural",Self::Boundary=>"boundary",Self::Limit=>"limit"}}}
impl From<&Refusal> for Outcome{fn from(r:&Refusal)->Self{match r{Refusal::Stale=>Self::Stale,Refusal::Structural=>Self::Structural,Refusal::Boundary=>Self::Boundary,Refusal::Limit=>Self::Limit}}}
fn us(t:Instant)->V{V::Count(t.elapsed().as_micros().min(u64::MAX as u128) as u64)}
fn n(x:usize)->V{V::Count(x as u64)}
pub(crate) fn command(model:u64,rev:u64,offset:usize,c:Command,outcome:Outcome,after:u64,t:Instant){
    app_log::log(if matches!(outcome,Outcome::Accepted|Outcome::Noop){Level::Info}else{Level::Warn},"live_math","command",&[
        ("mode",V::Code("live")),("command",V::Code(c.code())),("outcome",V::Code(outcome.code())),
        ("model",V::Count(model)),("source_rev_before",V::Count(rev)),("source_rev_after",V::Count(after)),("formula_offset",n(offset)),("elapsed_us",us(t))
    ]);
}
thread_local!{
    static PROJECTIONS:RefCell<VecDeque<(u64,u64,usize,MathProjectionReason,Instant)>>=const{RefCell::new(VecDeque::new())};
    static RENDERS:RefCell<VecDeque<(u64,usize,u64)>>=const{RefCell::new(VecDeque::new())};
}
pub(super) fn projection(v:&Projection,model:u64,rev:u64,t:Instant){
    for (ordinal,d) in v.math_diagnostics.iter().enumerate(){
        let now=Instant::now();let emit=PROJECTIONS.with(|log|{
            let mut q=log.borrow_mut();
            if let Some(i)=q.iter().position(|x|x.0==model&&x.2==ordinal&&x.3==d.reason){
                let x=q[i];if x.1==rev||now.saturating_duration_since(x.4)<Duration::from_secs(1){return false}q.remove(i);
            }
            if q.len()>=128{q.pop_front();}q.push_back((model,rev,ordinal,d.reason,now));true
        });
        if emit{
            let reason=match d.reason{MathProjectionReason::Native=>"native",MathProjectionReason::Context=>"raw_context",MathProjectionReason::Spelling=>"raw_spelling",MathProjectionReason::Limits=>"raw_limits",MathProjectionReason::Verbatim=>"raw_verbatim"};
            app_log::log(Level::Info,"live_math","projection",&[
                ("mode",V::Code("live")),("reason",V::Code(reason)),("model",V::Count(model)),("source_rev",V::Count(rev)),
                ("formula_offset",n(d.offset)),("ordinal",n(ordinal)),("source_bytes",n(d.bytes)),("elapsed_us",us(t))
            ]);
        }
    }
}
pub(crate) fn render(model:u64,rev:u64,ordinal:usize,offset:usize,generation:u64){
    let kind=RENDERS.with(|log|{
        let mut q=log.borrow_mut();
        let previous=q.iter().position(|x|x.0==model&&x.1==ordinal).and_then(|i|q.remove(i));
        if q.len()>=128{q.pop_front();}q.push_back((model,ordinal,generation));
        match previous{
            Some((_,_,old)) if old==generation=>None,
            Some(_)=>Some("generation_changed"),
            None=>Some("presented"),
        }
    });
    if let Some(kind)=kind{app_log::log(Level::Info,"live_math","render",&[
        ("mode",V::Code("live")),("state",V::Code(kind)),("model",V::Count(model)),("source_rev",V::Count(rev)),
        ("formula_offset",n(offset)),("ordinal",n(ordinal)),("generation",V::Count(generation))
    ]);}
}
pub(super) fn history(redo:bool,model:u64,before:u64,after:u64,count:usize,changed:bool){
    app_log::log(Level::Info,"live_math","history",&[
        ("mode",V::Code("live")),("operation",V::Code(if redo{"redo"}else{"undo"})),("model",V::Count(model)),
        ("source_rev_before",V::Count(before)),("source_rev_after",V::Count(after)),("formula_count",n(count)),("formula_changed",V::Flag(changed))
    ]);
}
