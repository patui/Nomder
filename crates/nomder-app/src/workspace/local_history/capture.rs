//! Capture scheduling and actual committed-byte handoff. History is an observer:
//! a failed checkpoint can report an issue but cannot reverse a source save.
use super::{Bridge, Document, Intent, Live, cadence::{Cadence, Offer}, service::Text};
use nomder_core::history::{Kind, MAX_BODY};
use rune::Tx;
use std::time::{Duration, Instant};

const BASELINE_BUDGET: usize = 2 * MAX_BODY;
const RETRY_MS: u64 = 2_000;

#[derive(Default)]
enum Baseline {
    #[default]
    Uninitialized,
    Pending { text: String, bom: bool, ticket: Option<u64>, retry_at: u64 },
    Resolved,
    // New files have no old disk version, and a budget failure must never
    // substitute a later, already-edited version for the true original.
    NotAvailable,
}

#[derive(Default)]
pub(super) struct CaptureState { pub(super) cadence: Cadence, baseline: Baseline }

impl CaptureState {
    fn baseline_bytes(&self) -> usize {
        match &self.baseline { Baseline::Pending { text, bom, .. } => text.len() + 3 * usize::from(*bom), _ => 0 }
    }
}

impl Bridge {
    fn capture_now(&mut self) -> u64 {
        self.capture_epoch.get_or_insert_with(Instant::now).elapsed().as_millis().min(u64::MAX as u128) as u64
    }

    pub(super) fn observe_commit(&mut self,id:u64,path:&std::path::Path,before:Option<(&str,bool)>,text:&str,bom:bool,explicit:bool) {
        if !self.enabled() { return; }
        let changed = before.is_none_or(|(old, old_bom)| old != text || old_bom != bom);
        if !changed && !explicit { return; }
        let live = self.route(id,path);
        let now = self.capture_now();
        let mut state = self.captures.remove(&id).unwrap_or_default();
        if changed {
            if matches!(state.baseline,Baseline::Uninitialized) {
                state.baseline = match before {
                    Some((old,old_bom)) => {
                        let used:usize=self.captures.values().map(CaptureState::baseline_bytes).sum();
                        let bytes=old.len().saturating_add(3*usize::from(old_bom));
                        if bytes<=MAX_BODY && used.saturating_add(bytes)<=BASELINE_BUDGET {
                            Baseline::Pending{text:old.to_owned(),bom:old_bom,ticket:None,retry_at:now}
                        } else {
                            self.issue=Some("Original history baseline exceeds the capture budget.".into());
                            Baseline::NotAvailable
                        }
                    }
                    None => Baseline::NotAvailable,
                };
            }
            if !state.cadence.changed(now){self.issue=Some("History capture generation exhausted.".into());}
        }
        if explicit { self.queue_checkpoint(&live,&mut state,text,bom,now,true); }
        else { self.queue_baseline(&live,&mut state,now); }
        self.captures.insert(id,state);
    }

    fn queue_baseline(&mut self,live:&Live,state:&mut CaptureState,now:u64) {
        let Baseline::Pending{text,bom,ticket,retry_at}=&mut state.baseline else{return};
        if ticket.is_some() || now<*retry_at{return}
        let result=self.service().and_then(|w|w.capture(&live.path,None,Text{text,bom:*bom},Kind::Automatic,"Original on disk").map_err(|e|e.to_string()));
        match self.track(result,Intent::Baseline(live.clone())) {
            Ok(id)=>*ticket=Some(id), Err(_)=>*retry_at=now.saturating_add(RETRY_MS),
        }
    }

    /// Forced checkpoints are deliberate Save/close/rebind boundaries. They
    /// can queue the latest bytes after an older in-flight checkpoint, because
    /// the worker is FIFO and the latest immutable receipt owns the cadence.
    fn queue_checkpoint(&mut self,live:&Live,state:&mut CaptureState,text:&str,bom:bool,now:u64,force:bool)->bool {
        let offer=if force{state.cadence.flush_offer()}else{state.cadence.offer(now)};
        let Some(offer)=offer else{return true};
        let before=match &state.baseline {
            Baseline::Pending{text,bom,..} if force=>Some(Text{text,bom:*bom}),
            Baseline::Pending{..}=>return false,
            _=>None,
        };
        let baseline_included=before.is_some();
        let result=self.service().and_then(|w|w.capture(&live.path,before,Text{text,bom},Kind::Automatic,"").map_err(|e|e.to_string()));
        match self.track(result,Intent::Automatic(live.clone(),offer,baseline_included)) {
            Ok(_)=> {
                let queued=if force{state.cadence.force_queued(offer)}else{state.cadence.queued(offer)};
                debug_assert!(queued);queued
            }
            Err(_)=>{state.cadence.queue_failed(now);false}
        }
    }

    pub(super) fn finish_baseline(&mut self,live:&Live,ticket:u64,success:bool) {
        let now=self.capture_now();
        let Some(state)=self.captures.get_mut(&live.tab)else{return};
        let Baseline::Pending{ticket:current,retry_at,..}=&mut state.baseline else{return};
        if *current!=Some(ticket){return}
        if success{state.baseline=Baseline::Resolved;self.seen.insert(live.tab,live.path.clone());}
        else{*current=None;*retry_at=now.saturating_add(RETRY_MS);}
    }

    pub(super) fn finish_checkpoint(&mut self,live:&Live,offer:Offer,baseline:bool,success:bool) {
        let now=self.capture_now();let Some(state)=self.captures.get_mut(&live.tab)else{return};
        state.cadence.receipt(offer,success,now);
        if success && baseline {state.baseline=Baseline::Resolved;self.seen.insert(live.tab,live.path.clone());}
    }

    /// Save As, close and rename capture only the committed bytes, not dirty text.
    pub(crate) fn flush_document(&mut self,doc:&Document)->bool {
        let Some(path)=doc.path.as_ref()else{return true};
        let Some(live)=self.routes.get(&doc.id).filter(|r|r.path==*path).cloned()else{return true};
        let Some(mut state)=self.captures.remove(&doc.id)else{return true};
        let now=self.capture_now();
        let ok=if doc.resident(){self.queue_checkpoint(&live,&mut state,doc.disk_source(),doc.bom,now,true)}else{state.cadence.flush_offer().is_none()};
        self.captures.insert(doc.id,state);ok
    }

    pub(crate) fn flush_documents(&mut self,docs:&[Document]) {
        for d in docs{if !self.flush_document(d){crate::diag_eprintln!("Nomder: an automatic history checkpoint could not be queued at shutdown");}}
    }

    pub(super) fn reset_after_external(&mut self,id:u64) {
        if let Some(state)=self.captures.get_mut(&id){state.cadence.discard_pending();}
    }

    pub(super) fn poll_captures(&mut self,docs:&[Document],tx:&mut Tx) {
        if self.captures.is_empty(){return}
        let now=self.capture_now();let mut next=None::<u64>;
        let ids=self.captures.keys().copied().collect::<Vec<_>>();
        for id in ids {
            let Some(live)=self.routes.get(&id).cloned()else{continue};
            let Some(doc)=docs.iter().find(|d|d.id==id&&d.path.as_ref()==Some(&live.path)&&d.resident())else{continue};
            let Some(mut state)=self.captures.remove(&id)else{continue};
            self.queue_baseline(&live,&mut state,now);
            match &state.baseline {
                Baseline::Pending{ticket:None,retry_at,..}=>next=Some(next.map_or(*retry_at,|t|t.min(*retry_at))),
                Baseline::Pending{..}=>{},
                _=>{
                    self.queue_checkpoint(&live,&mut state,doc.disk_source(),doc.bom,now,false);
                    if let Some(at)=state.cadence.due_at(){next=Some(next.map_or(at,|t|t.min(at)));}
                }
            }
            self.captures.insert(id,state);
        }
        if let Some(at)=next{tx.wake_after(Duration::from_millis(at.saturating_sub(now).max(1)));}
    }
}
