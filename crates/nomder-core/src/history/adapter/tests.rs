use super::*;
use std::{fs,path::PathBuf,sync::atomic::{AtomicU64,Ordering}};
struct Test{h:Option<History>,root:PathBuf,b:Binding}
impl Test{fn new()->Self{static ID:AtomicU64=AtomicU64::new(1);let root=std::env::temp_dir().join(format!("nomder-adapter-r-{}-{}",std::process::id(),ID.fetch_add(1,Ordering::Relaxed)));fs::create_dir(&root).unwrap();let h=History::open(&root,Default::default()).unwrap();let b=Binding::opened(h.bind(None).unwrap());Self{h:Some(h),root,b}}fn h(&self)->&History{self.h.as_ref().unwrap()}fn input(&self,g:u64,b:&[u8])->Input{Input::freeze(&self.b,g,b.into()).unwrap()}fn stored(&self,b:&[u8])->u64{self.h().capture(self.b.doc,1,Kind::Named,"stable",b).unwrap()}fn restore(&self)->PreparedRestore{let v=self.stored(b"old\r\n");RestoreRequest::begin(self.input(8,b"current"),v,10,true,false).unwrap().prepare(self.h()).unwrap()}}
impl Drop for Test{fn drop(&mut self){drop(self.h.take());let _=fs::remove_dir_all(&self.root);}}
#[test]fn automatic_burst_coalesces_without_crossing_named_snapshot(){let t=Test::new();let mut q=CaptureQueue::default();for (g,b,k)in[(1,b"a".as_slice(),Kind::Automatic),(2,b"b",Kind::Automatic),(3,b"named",Kind::Named),(4,b"c",Kind::Automatic)]{q.push(t.input(g,b),k,"",g).unwrap()}
 let mut items=vec![];while let Some(job)=q.start(){assert!(q.start().is_none());let result=job.run(t.h());let id=q.finish(result).unwrap();items.push(t.h().read(t.b.doc,id).unwrap());}assert_eq!(items,vec![b"b".to_vec(),b"named".to_vec(),b"c".to_vec()]);assert_eq!(q.reserved(),0);}
#[test]fn queue_capacity_and_foreign_completion_do_not_evict_jobs(){let t=Test::new();let mut q=CaptureQueue::default();for i in 0..QUEUE_JOBS{q.push(t.input(i as u64,b"a"),Kind::Named,"",i as u64).unwrap();}let first=q.start().unwrap();assert!(q.push(t.input(65,b"b"),Kind::Named,"",65).is_err());let mut other=CaptureQueue::default();other.push(t.input(66,b"c"),Kind::Automatic,"",66).unwrap();assert!(q.finish(other.start().unwrap().run(t.h())).is_err());assert_eq!(q.reserved(),QUEUE_JOBS);assert!(q.finish(first.run(t.h())).is_ok());}
#[test]fn frozen_bytes_remain_attached_to_original_tab(){let t=Test::new();let another=Binding::opened(t.h().bind(None).unwrap());let mut q=CaptureQueue::default();q.push(t.input(2,b"first doc"),Kind::Automatic,"",1).unwrap();q.push(Input::freeze(&another,2,Arc::from(&b"other"[..])).unwrap(),Kind::Automatic,"",2).unwrap();let one=q.start().unwrap().run(t.h());assert_eq!(one.doc,t.b.doc);q.finish(one).unwrap();let two=q.start().unwrap().run(t.h());assert_eq!(two.doc,another.doc);q.finish(two).unwrap();}
#[test]fn protected_transaction_has_exact_editor_bytes_and_no_original_write(){let t=Test::new();let p=t.restore();assert_eq!(t.h().read(t.b.doc,p.protected_snapshot()).unwrap(),b"current");assert_eq!(p.into_replacement(&t.input(8,b"current"),true,false).unwrap(),b"old\r\n");}
#[test]fn reopened_same_id_generation_and_bytes_is_not_same_tab(){let t=Test::new();let p=t.restore();let reopened=Input::freeze(&Binding::opened(t.b.doc),8,Arc::from(&b"current"[..])).unwrap();assert!(p.into_replacement(&reopened,true,false).is_err());}
#[test]fn restore_checks_generation_exact_source_and_external_conflict(){let t=Test::new();assert!(t.restore().into_replacement(&t.input(9,b"current"),true,false).is_err());assert!(t.restore().into_replacement(&t.input(8,b"changed"),true,false).is_err());assert!(t.restore().into_replacement(&t.input(8,b"current"),true,true).is_err());assert!(t.restore().into_replacement(&t.input(8,b"current"),false,false).is_err());}
#[test]fn no_work_scheduled_for_readonly_or_conflicted_document(){let t=Test::new();let v=t.stored(b"stored");for(e,c)in[(false,false),(true,true)]{assert!(RestoreRequest::begin(t.input(1,b"working"),v,2,e,c).is_err());}assert_eq!(t.h().versions(t.b.doc,None,20).unwrap().len(),1);}

#[test]
fn limited_restore_must_reject_oversized_target_before_recording_any_safety_snapshot() {
    let t=Test::new(); let target=t.stored(b"not just a preview");
    let before=t.h().versions(t.b.doc,None,20).unwrap().len();
    let req=RestoreRequest::begin(t.input(3,b"important dirty text"),target,9,true,false).unwrap();
    assert!(req.prepare_bounded(t.h(),5).is_err());
    assert_eq!(t.h().versions(t.b.doc,None,20).unwrap().len(),before);
}
