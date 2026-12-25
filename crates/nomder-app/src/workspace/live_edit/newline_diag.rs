//! Bounded, typed local editor operation diagnostics. Never inspect document
//! text, paths, link/clipboard/IME data or user input contents for logging.
use super::Document;
use crate::app_log::{self, Level, Value as V};
use nomder_core::live_edit::{LineBreakKind, LineEnding, Refusal};
use std::{cell::RefCell, collections::VecDeque, time::{Duration,Instant}};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(super) enum Outcome { Accepted, SelectionOnly, Noop, ImeDeferred, ImeCancelled, ImeGuard, Pending, Conflict, Modal, Limit, Boundary, Structural, Stale, CommitRefused }
impl From<Refusal> for Outcome {
    fn from(r:Refusal)->Self{match r{Refusal::Limit=>Self::Limit,Refusal::Boundary=>Self::Boundary,Refusal::Structural=>Self::Structural,Refusal::Stale=>Self::Stale}}
}
impl Outcome{
    fn code(self)->&'static str{match self{
        Self::Accepted=>"accepted",Self::SelectionOnly=>"selection_only",Self::Noop=>"noop",Self::ImeDeferred=>"ime_deferred",Self::ImeCancelled=>"ime_cancelled",Self::ImeGuard=>"ime_guard",Self::Pending=>"pending",
        Self::Conflict=>"external_conflict",Self::Modal=>"modal",Self::Limit=>"limit",Self::Boundary=>"boundary",
        Self::Structural=>"structural",Self::Stale=>"stale",Self::CommitRefused=>"commit_refused",
    }}
    fn level(self)->Level{if matches!(self,Self::Accepted|Self::SelectionOnly|Self::Noop|Self::ImeDeferred|Self::ImeCancelled){Level::Info}else{Level::Warn}}
    pub(super) fn notice(self)->&'static str{match self{
        Self::Pending=>"Review the unapplied edit before inserting a line. Your Markdown is unchanged.",
        Self::Conflict=>"Resolve the external file change before inserting a line. Your Markdown is unchanged.",
        Self::Limit=>"This line break exceeds the Live Edit limit. Use Source; your Markdown is unchanged.",
        Self::Stale|Self::CommitRefused=>"The document or caret changed. Try again; your Markdown is unchanged.",
        Self::Modal=>"Close the active dialog or menu before inserting a line.",
        _=>"Cannot safely insert a line at this Markdown boundary. Use Source; your Markdown is unchanged.",
    }}
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(super) struct Snapshot{
    model:u64,pub(super) rev:u64,bytes:u64,source:[u64;2],field:u64,field_rev:u64,visible:[u64;2],epoch:u64,
}
impl Snapshot{
    pub(super) fn read(d:&Document)->Self{
        let s=d.editor();let l=d.live.as_ref();
        Self{model:s.model_id(),rev:s.content_revision(),bytes:s.text.len()as u64,source:[s.anchor as u64,s.focus as u64],
            field:l.map_or(0,|l|l.field.model_id()),field_rev:l.map_or(0,|l|l.field.content_revision()),
            visible:l.map_or([0;2],|l|[l.field.anchor as u64,l.field.focus as u64]),epoch:l.map_or(0,|l|l.input_epoch)}
    }
}
fn kind(k:LineBreakKind)->&'static str{match k{LineBreakKind::Plain=>"plain",LineBreakKind::Shift=>"shift",LineBreakKind::ListContinue=>"list_continue",LineBreakKind::ListExit=>"list_exit",LineBreakKind::QuoteContinue=>"quote_continue",LineBreakKind::QuoteExit=>"quote_exit"}}
fn eol(e:LineEnding)->&'static str{match e{LineEnding::Lf=>"lf",LineEnding::CrLf=>"crlf"}}
#[derive(Clone,Copy,PartialEq,Eq)]
struct Sample{snapshot:Snapshot,operation:&'static str,outcome:Outcome}
thread_local!{static RECENT:RefCell<VecDeque<(Sample,Instant)>>=const{RefCell::new(VecDeque::new())};}
fn emit(before:Snapshot,operation:&'static str,outcome:Outcome)->bool{
    if outcome==Outcome::Accepted{return true}
    RECENT.with(|log|{
        let now=Instant::now();let mut q=log.borrow_mut();let sample=Sample{snapshot:before,operation,outcome};
        if let Some(i)=q.iter().position(|(s,_)|*s==sample){
            if now.saturating_duration_since(q[i].1)<Duration::from_millis(250){return false}
            q.remove(i);
        }
        if q.len()>=64{q.pop_front();}q.push_back((sample,now));true
    })
}
fn state(before:Snapshot,after:Snapshot)->[(&'static str,V);15]{[
    ("mode",V::Code("live")),("model",V::Count(before.model)),("field_model",V::Count(before.field)),
    ("field_rev",V::Count(before.field_rev)),("input_epoch",V::Count(before.epoch)),
    ("source_rev_before",V::Count(before.rev)),("source_rev_after",V::Count(after.rev)),
    ("source_bytes_before",V::Count(before.bytes)),("source_bytes_after",V::Count(after.bytes)),
    ("source_anchor_before",V::Count(before.source[0])),("source_focus_before",V::Count(before.source[1])),
    ("visible_anchor_before",V::Count(before.visible[0])),("visible_focus_before",V::Count(before.visible[1])),
    ("source_anchor_after",V::Count(after.source[0])),("source_focus_after",V::Count(after.source[1])),
]}
pub(super) fn line_break(before:Snapshot,after:Snapshot,shift:bool,kind_:Option<LineBreakKind>,ending:Option<LineEnding>,outcome:Outcome,start:Instant){
    break_route(before,after,shift,kind_.map_or("none",kind),ending,outcome,start)
}
pub(super) fn code_break(before:Snapshot,after:Snapshot,shift:bool,outcome:Outcome,start:Instant){
    // The existing dedicated code planner owns its EOL and indentation.
    break_route(before,after,shift,"code",None,outcome,start)
}
fn break_route(before:Snapshot,after:Snapshot,shift:bool,route:&'static str,ending:Option<LineEnding>,outcome:Outcome,start:Instant){
    let gesture=if shift{"shift"}else{"plain"};
    if !emit(before,gesture,outcome){return}
    let mut fields=state(before,after).to_vec();
    fields.extend([("gesture",V::Code(gesture)),("route",V::Code(route)),
        ("outcome",V::Code(outcome.code())),("eol",V::Code(ending.map_or("none",eol))),
        ("visible_anchor_after",V::Count(after.visible[0])),("visible_focus_after",V::Count(after.visible[1])),
        ("elapsed_us",V::Count(start.elapsed().as_micros().min(u64::MAX as u128)as u64))]);
    app_log::log(outcome.level(),"live_input","line_break",&fields)
}
pub(super) fn history(redo:bool,before:Snapshot,after:Snapshot,outcome:Outcome){
    let op=if redo{"redo"}else{"undo"};
    if !emit(before,op,outcome){return}
    let mut fields=state(before,after).to_vec();
    fields.extend([("operation",V::Code(op)),("outcome",V::Code(outcome.code())),
        ("visible_anchor_after",V::Count(after.visible[0])),("visible_focus_after",V::Count(after.visible[1]))]);
    app_log::log(outcome.level(),"live_input","history",&fields);
}

pub(super) fn exact_paste(before:Snapshot,after:Snapshot,bytes:usize,outcome:Outcome,start:Instant){
    if !emit(before,"exact_paste",outcome){return}
    let mut fields=state(before,after).to_vec();
    fields.extend([("route",V::Code("exact_eol_payload")),("outcome",V::Code(outcome.code())),("payload_bytes",V::Count(bytes as u64)),
        ("visible_anchor_after",V::Count(after.visible[0])),("visible_focus_after",V::Count(after.visible[1])),
        ("elapsed_us",V::Count(start.elapsed().as_micros().min(u64::MAX as u128)as u64))]);
    app_log::log(outcome.level(),"live_input","paste",&fields);
}

pub(super) fn source_escape(before:Snapshot,after:Snapshot,opened:bool){
    let exact=opened&&before.model==after.model&&before.rev==after.rev&&before.bytes==after.bytes&&before.source==after.source;
    let mut fields=state(before,after).to_vec();
    fields.extend([("outcome",V::Code(if exact{"opened_exact_selection"}else{"not_exact"})),("target_mode",V::Code("source"))]);
    app_log::log(if exact{Level::Info}else{Level::Warn},"live_input","source_escape",&fields);
}
