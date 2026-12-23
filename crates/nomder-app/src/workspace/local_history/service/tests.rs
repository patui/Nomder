use super::*;
use std::sync::atomic::AtomicU64;
struct Temp(PathBuf);
impl Temp{fn new()->Self{static ID:AtomicU64=AtomicU64::new(0);let p=std::env::temp_dir().join(format!("nomder-app-history-{}-{}",std::process::id(),ID.fetch_add(1,Ordering::Relaxed)));fs::create_dir(&p).unwrap();Self(p)}}
impl Drop for Temp{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
fn receipt(s:&Service,id:u64)->Reply{let d=s.rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();assert_eq!(d.ticket,id);d.result.unwrap()}
fn start(t:&Temp)->Service{Service::start(t.0.clone(),observe).unwrap()}
#[cfg(unix)]fn observe(p:&Path,id:(u64,u64),b:&[u8])->io::Result<bool>{use std::os::unix::fs::MetadataExt;let m=match fs::symlink_metadata(p){Ok(m)=>m,Err(e)if e.kind()==io::ErrorKind::NotFound=>return Ok(false),Err(e)=>return Err(e)};Ok(m.is_file()&&(m.dev(),m.ino())==id&&fs::read(p)?==b)}
#[cfg(not(unix))]fn observe(_:&Path,_:(u64,u64),_:&[u8])->io::Result<bool>{Ok(false)}
fn text(s:&str)->Text<'_>{Text{text:s,bom:false}}
#[test]fn worker_writes_first_baseline_and_actual_committed_bytes(){let t=Temp::new();let mut w=start(&t);let a=t.0.join("A.md");
 let n=w.capture(&a,Some(text("first")),Text{text:"second\r\n",bom:true},Kind::Automatic,"").unwrap();let Reply::Saved(rev)=receipt(&w,n)else{panic!("not saved")};
 let n=w.page(&a,None).unwrap();let Reply::Page(rows)=receipt(&w,n)else{panic!("not a page")};assert_eq!(rows.len(),2);
 let n=w.preview(&a,rev).unwrap();let Reply::Preview(body,len)=receipt(&w,n)else{panic!("no preview")};assert_eq!(body.as_bytes(),b"\xef\xbb\xbfsecond\r\n");assert_eq!(len,11);assert!(!a.exists());}
#[test]fn external_observation_keeps_previous_and_new_without_writing_source(){let t=Temp::new();let mut w=start(&t);let p=t.0.join("A.md");fs::write(&p,b"outside").unwrap();
 let n=w.capture(&p,Some(text("prior")),text("outside"),Kind::External,"External update").unwrap();receipt(&w,n);let n=w.page(&p,None).unwrap();
 let Reply::Page(rows)=receipt(&w,n)else{panic!()};assert_eq!(rows.iter().map(|v|v.label.as_str()).collect::<Vec<_>>(),["External update","Before external change"]);assert_eq!(fs::read(p).unwrap(),b"outside");}
#[test]fn named_snapshot_does_not_write_editor_or_rebind_save_as(){let t=Temp::new();let mut w=start(&t);let a=t.0.join("A.md");let b=t.0.join("B.md");fs::write(&a,b"disk").unwrap();
 let n=w.capture(&a,None,text("unsaved"),Kind::Named,"Checkpoint").unwrap();receipt(&w,n);let n=w.capture(&b,None,text("save as"),Kind::Automatic,"").unwrap();receipt(&w,n);
 for (p,k)in[(&a,Kind::Named),(&b,Kind::Automatic)]{let n=w.page(p,None).unwrap();let Reply::Page(vs)=receipt(&w,n)else{panic!()};assert_eq!(vs.len(),1);assert_eq!(vs[0].kind,k)}
 assert_eq!(fs::read(a).unwrap(),b"disk");assert!(!b.exists());}
#[test]fn read_only_empty_timeline_never_creates_a_document_binding(){let t=Temp::new();let mut w=start(&t);let p=t.0.join("never.md");let n=w.page(&p,None).unwrap();let Reply::Page(v)=receipt(&w,n)else{panic!()};assert!(v.is_empty());w.finish();let h=History::open(&t.0,Limits::default()).unwrap();assert_eq!(h.lookup(&p).unwrap(),None);}
#[cfg(unix)]#[test]fn prepared_rename_orders_later_reads_and_rebinds_once(){use std::os::unix::fs::MetadataExt;let t=Temp::new();let mut w=start(&t);let a=t.0.join("A.md");let b=t.0.join("B.md");fs::write(&a,b"A").unwrap();let m=fs::metadata(&a).unwrap();
 let n=w.capture(&a,None,text("A"),Kind::Named,"keep").unwrap();let Reply::Saved(v)=receipt(&w,n)else{panic!()};
 let n=w.stage_move(&a,&b,(m.dev(),m.ino()),text("A")).unwrap();assert!(matches!(receipt(&w,n),Reply::MoveReady));
 let later=w.page(&b,None).unwrap();assert!(w.rx.recv_timeout(std::time::Duration::from_millis(30)).is_err());fs::rename(&a,&b).unwrap();let n=w.resolve_move().unwrap();
 assert!(matches!(receipt(&w,n),Reply::Resolved));let Reply::Page(vs)=receipt(&w,later)else{panic!()};assert!(vs.iter().any(|r|r.id==v));w.finish();
 fs::write(&a,b"unrelated").unwrap();let mut w=start(&t);let n=w.page(&a,None).unwrap();let Reply::Page(vs)=receipt(&w,n)else{panic!()};assert!(vs.is_empty());}
#[test]fn full_budget_rejects_before_work_or_content_copy(){let t=Temp::new();let mut w=start(&t);let p=t.0.join("file.md");let hold=w.usage.take(BYTES).unwrap();assert!(w.capture(&p,None,text("not stored"),Kind::Named,"x").is_err());drop(hold);let n=w.page(&p,None).unwrap();let Reply::Page(rows)=receipt(&w,n)else{panic!()};assert!(rows.is_empty());}
#[test]fn shutdown_drains_accepted_work_before_reopen(){let t=Temp::new();let p=t.0.join("file.md");let mut w=start(&t);for i in 0..5{w.capture(&p,None,text(&i.to_string()),Kind::Named,&i.to_string()).unwrap();}w.finish();drop(w);
 let mut w=start(&t);let n=w.page(&p,None).unwrap();let Reply::Page(rows)=receipt(&w,n)else{panic!()};assert_eq!(rows.len(),5);}

#[test]
fn pending_manual_snapshot_does_not_hide_the_first_actual_disk_baseline() {
    let temp = Temp::new();
    let path = temp.0.join("sample.md");
    let mut worker = start(&temp);
    let named = worker.capture(&path, None, text("draft"), Kind::Named, "review").unwrap();
    receipt(&worker, named);
    let saved = worker.capture(&path, Some(text("old disk")), text("draft"), Kind::Automatic, "").unwrap();
    receipt(&worker, saved);
    let req = worker.page(&path, None).unwrap();
    let Reply::Page(versions) = receipt(&worker, req) else { panic!() };
    let original = versions.iter().find(|v| v.label == "Original on disk").expect("first source transaction lost its previous on-disk bytes");
    let req = worker.preview(&path, original.id).unwrap();
    let Reply::Preview(first, _) = receipt(&worker, req) else { panic!() };
    assert_eq!(first, "old disk");
    assert!(versions.iter().any(|v| v.label == "review"));
}

#[test]
fn failure_to_get_writer_lock_is_reported_and_a_later_attempt_can_succeed() {
    let temp = Temp::new();
    let source = temp.0.join("sample.md");
    fs::write(&source, "disk").unwrap();
    let held = History::open(&temp.0, Limits::default()).unwrap();
    let mut worker = start(&temp);
    let req = worker.capture(&source, None, text("unsaved"), Kind::Named, "review").unwrap();
    let failed = worker.rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
    assert_eq!(failed.ticket, req);
    assert!(failed.result.is_err());
    drop(failed);
    assert!(held.lookup(&source).unwrap().is_none());
    drop(held);
    let req = worker.capture(&source, None, text("unsaved"), Kind::Named, "review").unwrap();
    assert!(matches!(receipt(&worker, req), Reply::Saved(_)));
    assert_eq!(fs::read(source).unwrap(), b"disk");
}

#[cfg(unix)]
#[test]
fn whole_restore_requires_durable_dirty_buffer_protection_and_a_live_open_binding() {
    let t=Temp::new(); let p=t.0.join("guard.md"); fs::write(&p,"disk").unwrap();
    let mut s=start(&t); let n=s.capture(&p,None,text("old\r\n😀"),Kind::Named,"old").unwrap();
    let Reply::Saved(target)=receipt(&s,n) else {panic!()};
    let n=s.page(&p,None).unwrap();let Reply::Page(rows)=receipt(&s,n)else{panic!()};
    let doc=rows[0].doc;let open=Arc::new(());let guard=Arc::new(HistorySource::open(&p).unwrap());
    let n=s.prepare_restore(&p,doc,open.clone(),3,guard.clone(),target,text("dirty"),text("disk"),1024).unwrap();
    let Reply::Prepared(done)=receipt(&s,n) else {panic!()};let protected=done.protected_snapshot();
    let n=s.preview(&p,protected).unwrap();let Reply::Preview(old,5)=receipt(&s,n) else {panic!()};assert_eq!(old,"dirty");
    let foreign=Input::freeze(&Binding::for_open(doc,Arc::new(())),3,Arc::from(&b"dirty"[..])).unwrap();
    assert!(done.into_replacement(&foreign,true,false).is_err()); // close/reopen ABA, identical bytes
    let n=s.prepare_restore(&p,doc,open.clone(),3,guard.clone(),target,text("dirty"),text("disk"),1024).unwrap();
    let Reply::Prepared(done)=receipt(&s,n)else{panic!()};
    let mismatch=Input::freeze(&Binding::for_open(doc,open.clone()),4,Arc::from(&b"dirty"[..])).unwrap();
    assert!(done.into_replacement(&mismatch,true,false).is_err()); // edit + undo ABA
    let n=s.prepare_restore(&p,doc,open.clone(),3,guard.clone(),target,text("dirty"),text("disk"),1024).unwrap();
    let Reply::Prepared(done)=receipt(&s,n)else{panic!()};
    let active=Input::freeze(&Binding::for_open(doc,open),3,Arc::from(&b"dirty"[..])).unwrap();
    assert_eq!(done.into_replacement(&active,true,false).unwrap(),"old\r\n😀".as_bytes());
    assert_eq!(fs::read(&p).unwrap(),b"disk");
}

#[cfg(unix)]
#[test]
fn original_replaced_before_or_after_protection_blocks_restore() {
    let t=Temp::new(); let p=t.0.join("guard.md");fs::write(&p,"disk").unwrap();
    let mut s=start(&t);let n=s.capture(&p,None,text("target"),Kind::Named,"old").unwrap();
    let Reply::Saved(target)=receipt(&s,n)else{panic!()};let n=s.page(&p,None).unwrap();
    let Reply::Page(rows)=receipt(&s,n)else{panic!()};let doc=rows[0].doc;
    let guard=Arc::new(HistorySource::open(&p).unwrap());let open=Arc::new(());
    fs::write(&p,"ours").unwrap();
    let n=s.prepare_restore(&p,doc,open.clone(),0,guard.clone(),target,text("dirty"),text("disk"),1024).unwrap();
    let done=s.rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap();assert_eq!(done.ticket,n);assert!(done.result.is_err());
    let n=s.page(&p,None).unwrap();let Reply::Page(rows)=receipt(&s,n)else{panic!()};assert_eq!(rows.len(),1);
    fs::write(&p,"disk").unwrap();let n=s.prepare_restore(&p,doc,open,0,guard.clone(),target,text("dirty"),text("disk"),1024).unwrap();
    assert!(matches!(receipt(&s,n),Reply::Prepared(_)));
    let replacement=t.0.join("replacement.md");fs::write(&replacement,"disk").unwrap();fs::rename(replacement,&p).unwrap();
    assert!(guard.verify(b"disk").is_err()); // path changed even if bytes are identical
    fs::write(&p,"external").unwrap(); assert!(guard.verify(b"disk").is_err());assert_eq!(fs::read(&p).unwrap(),b"external");
}

#[test]fn workbench_page_filters_only_display_and_preserves_existing_service(){
 let t=Temp::new();let mut w=start(&t);let p=t.0.join("file.md");
 let original=w.capture(&p,None,Text{text:"older\r\n",bom:true},Kind::Automatic,"").unwrap();let Reply::Saved(old)=receipt(&w,original)else{panic!()};
 let latest=w.capture(&p,None,Text{text:"current\r\n",bom:true},Kind::Automatic,"").unwrap();let Reply::Saved(new)=receipt(&w,latest)else{panic!()};
 let query=w.workbench_page(&p,None,Some(Text{text:"current\r\n",bom:true})).unwrap();let Reply::WorkbenchPage(rows)=receipt(&w,query)else{panic!()};
 assert_eq!(rows.hidden_id,Some(new));assert_eq!(rows.versions.len(),2);assert!(rows.different_ids.unwrap().contains(&old));
 let query=w.workbench_page(&p,None,Some(Text{text:"current\r\n",bom:false})).unwrap();let Reply::WorkbenchPage(rows)=receipt(&w,query)else{panic!()};assert_eq!(rows.hidden_id,None);
 let query=w.page(&p,None).unwrap();let Reply::Page(rows)=receipt(&w,query)else{panic!()};assert_eq!(rows.len(),2);assert!(rows.iter().any(|r|r.id==new));
}
