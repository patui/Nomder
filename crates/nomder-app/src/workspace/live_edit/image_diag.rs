//! Typed, content-free local image object diagnostics through the existing logger.
use crate::app_log::{self,Level,Value as V};
use nomder_core::live_edit::{ImageProjectionReason,Projection,Refusal};
use super::ImageTarget;
use std::{cell::RefCell,collections::VecDeque,time::{Duration,Instant}};
#[derive(Clone,Copy)]
pub(crate) enum Command{Open,Edit,Remove,Source,Cancel}
impl Command{fn code(self)->&'static str{match self{Self::Open=>"open",Self::Edit=>"edit",Self::Remove=>"remove",Self::Source=>"source",Self::Cancel=>"cancel"}}}
#[derive(Clone,Copy)]
pub(crate) enum Outcome{Accepted,Noop,Stale,Guarded,Conflict,Structural,Boundary,Limit}
impl Outcome{fn code(self)->&'static str{match self{Self::Accepted=>"accepted",Self::Noop=>"noop",Self::Stale=>"stale",Self::Guarded=>"guarded",Self::Conflict=>"external_conflict",Self::Structural=>"structural",Self::Boundary=>"boundary",Self::Limit=>"limit"}}}
impl From<&Refusal> for Outcome{fn from(r:&Refusal)->Self{match r{Refusal::Stale=>Self::Stale,Refusal::Structural=>Self::Structural,Refusal::Boundary=>Self::Boundary,Refusal::Limit=>Self::Limit}}}
fn us(t:Instant)->V{V::Count(t.elapsed().as_micros().min(u64::MAX as u128)as u64)}
fn n(x:usize)->V{V::Count(x as u64)}
pub(crate) fn command(a:ImageTarget,c:Command,outcome:Outcome,after:u64,t:Instant){
    app_log::log(if matches!(outcome,Outcome::Accepted|Outcome::Noop){Level::Info}else{Level::Warn},"live_image","command",&[
        ("mode",V::Code("live")),("command",V::Code(c.code())),("outcome",V::Code(outcome.code())),("model",V::Count(a.model)),
        ("source_rev_before",V::Count(a.revision)),("source_rev_after",V::Count(after)),("image_offset",n(a.start)),("elapsed_us",us(t)),
    ]);
}
#[derive(Clone,Copy,PartialEq,Eq)]
pub(crate) enum RenderState{Ready,Loading,Disabled,Missing,Failed}
impl RenderState{fn code(self)->&'static str{match self{Self::Ready=>"ready",Self::Loading=>"loading",Self::Disabled=>"disabled",Self::Missing=>"missing",Self::Failed=>"failed"}}}
thread_local!{
    static PROJECTIONS:RefCell<VecDeque<(u64,u64,usize,ImageProjectionReason,Instant)>>=const{RefCell::new(VecDeque::new())};
    static RENDERS:RefCell<VecDeque<(u64,u64,usize,RenderState)>>=const{RefCell::new(VecDeque::new())};
}
pub(super) fn projection(v:&Projection,model:u64,rev:u64,t:Instant){
    for (ordinal,d) in v.image_diagnostics.iter().enumerate(){
        let now=Instant::now();let emit=PROJECTIONS.with(|log|{let mut q=log.borrow_mut();
            if let Some(i)=q.iter().position(|x|x.0==model&&x.2==ordinal&&x.3==d.reason){
                let x=q[i];if x.1==rev||now.saturating_duration_since(x.4)<Duration::from_secs(1){return false}q.remove(i);
            }
            if q.len()>=128{q.pop_front();}q.push_back((model,rev,ordinal,d.reason,now));true
        });
        if emit{
            let reason=match d.reason{ImageProjectionReason::Native=>"native",ImageProjectionReason::Context=>"raw_context",ImageProjectionReason::Spelling=>"raw_spelling",ImageProjectionReason::Limits=>"raw_limits",ImageProjectionReason::Verbatim=>"raw_verbatim"};
            app_log::log(Level::Info,"live_image","projection",&[("mode",V::Code("live")),("reason",V::Code(reason)),("model",V::Count(model)),("source_rev",V::Count(rev)),("image_offset",n(d.offset)),("ordinal",n(ordinal)),("source_bytes",n(d.bytes)),("elapsed_us",us(t))]);
        }
    }
}
pub(crate) fn render(a:ImageTarget,ordinal:usize,state:RenderState){
    let emit=RENDERS.with(|log|{let mut q=log.borrow_mut();
        if let Some(i)=q.iter().position(|x|x.0==a.model&&x.2==ordinal){
            let x=q[i];if x.3==state{return false}q.remove(i);
        }
        if q.len()>=128{q.pop_front();}q.push_back((a.model,a.revision,ordinal,state));true
    });
    if emit{app_log::log(Level::Info,"live_image","render",&[("mode",V::Code("live")),("state",V::Code(state.code())),("model",V::Count(a.model)),("source_rev",V::Count(a.revision)),("image_offset",n(a.start)),("ordinal",n(ordinal))]);}
}
pub(super) fn history(redo:bool,model:u64,before:u64,after:u64,objects:usize,changed:bool){
    app_log::log(Level::Info,"live_image","history",&[("mode",V::Code("live")),("operation",V::Code(if redo{"redo"}else{"undo"})),("model",V::Count(model)),("source_rev_before",V::Count(before)),("source_rev_after",V::Count(after)),("image_count",n(objects)),("image_changed",V::Flag(changed))]);
}
