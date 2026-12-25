//! Local typed diagram diagnostics. MermaidError can include literal headers/
//! source statements; never emit or format those values for logs or telemetry.
use super::math_diag::{Command, Outcome};
use crate::app_log::{self, Level, Value as V};
use nomder_core::live_edit::{DiagramProjectionReason, Projection};
use std::{cell::RefCell, collections::VecDeque, time::{Duration, Instant}};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RenderState {
    Native, Empty, Unsupported, Items, Depth, Layout, NoItems, Internal, Unavailable, Other,
}
impl RenderState {
    pub(crate) fn error(e: &rune_kit::mermaid::MermaidError) -> Self {
        use rune_kit::mermaid::MermaidError as E;
        match e {
            E::Empty => Self::Empty,
            E::UnsupportedDiagram{..} => Self::Unsupported,
            E::ItemLimitExceeded{..} => Self::Items,
            E::DepthLimitExceeded{..} => Self::Depth,
            E::LayoutLimitExceeded{..} => Self::Layout,
            E::NoItems{..} => Self::NoItems,
            E::InternalError => Self::Internal,
            E::ModuleUnavailable => Self::Unavailable,
            _ => Self::Other,
        }
    }
    fn code(self) -> &'static str {
        match self {
            Self::Native=>"native_figure",Self::Empty=>"empty",Self::Unsupported=>"unsupported",
            Self::Items=>"item_limit",Self::Depth=>"depth_limit",Self::Layout=>"layout_limit",
            Self::NoItems=>"no_items",Self::Internal=>"internal",Self::Unavailable=>"unavailable",Self::Other=>"other",
        }
    }
    pub(crate) fn message(self) -> &'static str {
        match self {
            Self::Native=>"Mermaid diagram",
            Self::Empty=>"Diagram source is empty.",
            Self::Unsupported=>"Unsupported Mermaid diagram type.",
            Self::Items=>"Mermaid diagram exceeds the item limit.",
            Self::Depth=>"Mermaid nesting exceeds the limit.",
            Self::Layout=>"Mermaid layout exceeds the complexity limit.",
            Self::NoItems=>"No drawable Mermaid items were recognized.",
            Self::Internal|Self::Unavailable|Self::Other=>"Native Mermaid diagram could not be drawn.",
        }
    }
}
fn n(x:usize)->V { V::Count(x as u64) }
fn us(t:Instant)->V { V::Count(t.elapsed().as_micros().min(u64::MAX as u128) as u64) }
fn points(x:f32)->u64 { if x.is_finite()&&x>=0.{(x as f64 * 1000.).round().min(u64::MAX as f64) as u64}else{0} }
thread_local!{
    static PROJECTIONS:RefCell<VecDeque<(u64,u64,usize,DiagramProjectionReason,Instant)>>=const{RefCell::new(VecDeque::new())};
    static RENDERS:RefCell<VecDeque<(u64,usize,RenderSample)>>=const{RefCell::new(VecDeque::new())};
}

#[derive(Clone, Copy)]
struct RenderSample {
    state: RenderState,
    w: u64,
    h: u64,
    emitted: Instant,
}
impl RenderSample {
    fn warrants(self, state: RenderState, w: u64, h: u64, now: Instant) -> bool {
        // Outcome changes are meaningful immediately. Same scene outcome and
        // size after ordinary source typing are not a new render diagnostic.
        // During resize/zoom report at most four dimension changes/second.
        self.state != state
            || ((self.w,self.h)!=(w,h)
                && now.saturating_duration_since(self.emitted)>=Duration::from_millis(250))
    }
}
pub(super) fn projection(v:&Projection,model:u64,rev:u64,t:Instant){
    for (ordinal,d) in v.diagram_diagnostics.iter().enumerate(){
        let now=Instant::now();let emit=PROJECTIONS.with(|log|{
            let mut q=log.borrow_mut();
            if let Some(i)=q.iter().position(|x|x.0==model&&x.2==ordinal&&x.3==d.reason){
                let x=q[i];if x.1==rev||now.saturating_duration_since(x.4)<Duration::from_secs(1){return false}q.remove(i);
            }
            if q.len()>=128{q.pop_front();}q.push_back((model,rev,ordinal,d.reason,now));true
        });
        if emit{
            let reason=match d.reason{
                DiagramProjectionReason::Native=>"native",DiagramProjectionReason::Context=>"raw_context",
                DiagramProjectionReason::Spelling=>"raw_spelling",DiagramProjectionReason::Limits=>"raw_limits",
                DiagramProjectionReason::Verbatim=>"raw_verbatim",
            };
            app_log::log(Level::Info,"live_mermaid","projection",&[
                ("mode",V::Code("live")),("reason",V::Code(reason)),("model",V::Count(model)),("source_rev",V::Count(rev)),
                ("diagram_offset",n(d.offset)),("ordinal",n(ordinal)),("source_bytes",n(d.bytes)),("elapsed_us",us(t)),
            ]);
        }
    }
}
pub(crate) fn render(model:u64,rev:u64,ordinal:usize,offset:usize,state:RenderState,size:Option<[f32;2]>){
    let [w,h]=size.unwrap_or([0.,0.]).map(points);
    let emit=RENDERS.with(|log|{
        let mut q=log.borrow_mut();
        let now=Instant::now();
        let prior=q.iter().position(|x|x.0==model&&x.1==ordinal).and_then(|i|q.remove(i)).map(|x|x.2);
        let emit=prior.is_none_or(|old|old.warrants(state,w,h,now));
        let sample=if emit{RenderSample{state,w,h,emitted:now}}else{prior.expect("previous sample")};
        if q.len()>=128{q.pop_front();}q.push_back((model,ordinal,sample));
        emit
    });
    if emit {
        app_log::log(if state==RenderState::Native{Level::Info}else{Level::Warn},"live_mermaid","render",&[
            ("mode",V::Code("live")),("state",V::Code(state.code())),("model",V::Count(model)),
            ("source_rev",V::Count(rev)),("ordinal",n(ordinal)),("diagram_offset",n(offset)),
            ("width_millipt",V::Count(w)),("height_millipt",V::Count(h)),
        ]);
    }
}
pub(super) fn command(model:u64,rev:u64,offset:usize,c:Command,outcome:Outcome,after:u64,t:Instant){
    app_log::log(if matches!(outcome,Outcome::Accepted|Outcome::Noop){Level::Info}else{Level::Warn},"live_mermaid","command",&[
        ("mode",V::Code("live")),("command",V::Code(c.code())),("outcome",V::Code(outcome.code())),
        ("model",V::Count(model)),("source_rev_before",V::Count(rev)),("source_rev_after",V::Count(after)),
        ("diagram_offset",n(offset)),("elapsed_us",us(t)),
    ]);
}
pub(super) fn history(redo:bool,model:u64,before:u64,after:u64,count:usize,changed:bool){
    app_log::log(Level::Info,"live_mermaid","history",&[
        ("mode",V::Code("live")),("operation",V::Code(if redo{"redo"}else{"undo"})),("model",V::Count(model)),
        ("source_rev_before",V::Count(before)),("source_rev_after",V::Count(after)),("diagram_count",n(count)),
        ("diagram_changed",V::Flag(changed)),
    ]);
}


#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeated_native_frames_and_resize_do_not_flood_but_outcome_changes_emit() {
        let now=Instant::now();
        let a=RenderSample{state:RenderState::Native,w:120000,h:60000,emitted:now};
        assert!(!a.warrants(RenderState::Native,120000,60000,now+Duration::from_secs(2)));
        assert!(!a.warrants(RenderState::Native,130000,60000,now+Duration::from_millis(249)));
        assert!(a.warrants(RenderState::Native,130000,60000,now+Duration::from_millis(250)));
        assert!(a.warrants(RenderState::Unsupported,0,0,now));
        let b=RenderSample{state:RenderState::Unsupported,w:0,h:0,emitted:now};
        assert!(b.warrants(RenderState::Native,120000,60000,now));
    }
}
