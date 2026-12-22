use super::*;
use notify::event::{AccessKind, DataChange, RenameMode};

fn notice(
    inbox: &mut Inbox,
    time: Instant,
    kind: EventKind,
    paths: &[&str],
    tracker: Option<usize>,
) -> bool {
    let mut event = Event::new(kind);
    for path in paths {
        event = event.add_path(PathBuf::from(path));
    }
    if let Some(tracker) = tracker {
        event = event.set_tracker(tracker);
    }
    inbox.notice(Ok(event), time)
}

const DOC: &str = "/folder/open.md";
const TEMP: &str = "/folder/.other-editor.tmp";
const DATA: EventKind = EventKind::Modify(ModifyKind::Data(DataChange::Any));

fn temporary_write(inbox: &mut Inbox, now: Instant, close: bool) {
    use notify::event::{AccessMode, CreateKind};
    notice(
        inbox,
        now,
        EventKind::Create(CreateKind::File),
        &[TEMP],
        None,
    );
    notice(
        inbox,
        now,
        EventKind::Access(AccessKind::Open(AccessMode::Any)),
        &[TEMP],
        None,
    );
    notice(inbox, now, DATA, &[TEMP], None);
    if close {
        notice(
            inbox,
            now,
            EventKind::Access(AccessKind::Close(AccessMode::Write)),
            &[TEMP],
            None,
        );
    }
}

fn rename_pair(inbox: &mut Inbox, now: Instant, to_cookie: usize, pair_cookie: usize) -> bool {
    use EventKind::Modify;
    notice(
        inbox,
        now,
        Modify(ModifyKind::Name(RenameMode::From)),
        &[TEMP],
        Some(pair_cookie),
    );
    notice(
        inbox,
        now,
        Modify(ModifyKind::Name(RenameMode::To)),
        &[DOC],
        Some(to_cookie),
    );
    notice(
        inbox,
        now,
        Modify(ModifyKind::Name(RenameMode::Both)),
        &[TEMP, DOC],
        Some(pair_cookie),
    )
}

fn opened_doc() -> Inbox {
    let mut inbox = Inbox::default();
    inbox.opened.insert(PathBuf::from(DOC));
    inbox
}

#[test]
fn a_certified_atomic_replace_schedules_one_read_and_wakes_before_the_regular_settle() {
    let mut inbox = opened_doc();
    let now = Instant::now();
    temporary_write(&mut inbox, now, true);
    assert!(inbox.drain(now, false).ready.is_empty());
    let rename = now + Duration::from_millis(2);
    assert!(
        rename_pair(&mut inbox, rename, 71, 71),
        "paired proof must wake again because the unpaired To may have scheduled a later wake"
    );
    let soon = inbox.drain(rename + Duration::from_millis(45), true);
    assert_eq!(soon.ready, HashSet::from([PathBuf::from(DOC)]));
    assert_eq!(soon.skip_poll, HashSet::from([PathBuf::from(DOC)]));
    assert!(inbox.drain(rename + SETTLE, false).ready.is_empty());
}

#[test]
fn a_direct_write_after_atomic_publish_reverts_to_the_regular_quiet_window() {
    let mut inbox = opened_doc();
    let now = Instant::now();
    temporary_write(&mut inbox, now, true);
    rename_pair(&mut inbox, now, 72, 72);
    let write = now + Duration::from_millis(5);
    notice(&mut inbox, write, DATA, &[DOC], None);
    let pending = inbox.drain(write + Duration::from_millis(45), true);
    assert!(pending.ready.is_empty());
    assert!(pending.skip_poll.contains(Path::new(DOC)));
    let done = inbox.drain(write + SETTLE, false);
    assert_eq!(done.ready, HashSet::from([PathBuf::from(DOC)]));
}

#[test]
fn a_pending_direct_write_cannot_be_shortened_by_a_subsequent_rename() {
    let mut inbox = opened_doc();
    let now = Instant::now();
    temporary_write(&mut inbox, now, true);
    notice(&mut inbox, now, DATA, &[DOC], None);
    let rename = now + Duration::from_millis(5);
    rename_pair(&mut inbox, rename, 73, 73);
    assert!(
        inbox
            .drain(rename + Duration::from_millis(45), true)
            .ready
            .is_empty()
    );
    assert_eq!(
        inbox.drain(rename + SETTLE, false).ready,
        HashSet::from([PathBuf::from(DOC)])
    );
}

#[test]
fn incomplete_or_contradictory_native_evidence_retains_the_safe_settle() {
    use notify::event::AccessMode;
    for scenario in [
        "unclosed",
        "reopened",
        "lost-event",
        "mismatched-pair",
        "written-after-close",
    ] {
        let mut inbox = opened_doc();
        let now = Instant::now();
        temporary_write(&mut inbox, now, scenario != "unclosed");
        let later = now + Duration::from_millis(5);
        match scenario {
            "reopened" => {
                notice(
                    &mut inbox,
                    later,
                    EventKind::Access(AccessKind::Open(AccessMode::Any)),
                    &[TEMP],
                    None,
                );
            }
            "lost-event" => {
                inbox.notice(Err(notify::Error::generic("lost events")), later);
            }
            "written-after-close" => {
                notice(&mut inbox, later, DATA, &[TEMP], None);
            }
            _ => {}
        }
        let publish = now + Duration::from_millis(10);
        let other = scenario == "mismatched-pair";
        rename_pair(&mut inbox, publish, if other { 74 } else { 75 }, 75);
        assert!(
            inbox
                .drain(publish + Duration::from_millis(45), true)
                .ready
                .is_empty(),
            "{scenario}"
        );
        assert_eq!(
            inbox.drain(publish + SETTLE, false).ready,
            HashSet::from([PathBuf::from(DOC)]),
            "{scenario}"
        );
    }
}

#[test]
fn continuous_in_place_changes_have_the_original_upper_bound() {
    let mut inbox = opened_doc();
    let now = Instant::now();
    for millis in (0..230).step_by(25) {
        notice(
            &mut inbox,
            now + Duration::from_millis(millis),
            DATA,
            &[DOC],
            None,
        );
    }
    let pending = inbox.drain(now + MAX_WAIT - Duration::from_millis(1), true);
    assert!(pending.ready.is_empty());
    assert!(pending.skip_poll.contains(Path::new(DOC)));
    assert_eq!(
        inbox.drain(now + MAX_WAIT, false).ready,
        HashSet::from([PathBuf::from(DOC)])
    );
}

#[test]
fn inotify_proves_a_real_closed_temporary_file_published_to_a_watched_name() {
    use std::{
        fs::{self, OpenOptions},
        io::Write,
        sync::atomic::{AtomicU64, Ordering},
    };

    static SEQ: AtomicU64 = AtomicU64::new(0);
    struct Sandbox(PathBuf);
    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let root = Sandbox(std::env::temp_dir().join(format!(
        "nomder-file-watch-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    )));
    fs::create_dir(&root.0).unwrap();
    let root_path = fs::canonicalize(&root.0).unwrap();
    let target = root_path.join("open.md");
    let temp = root_path.join(".external.tmp");
    fs::write(&target, "# Original").unwrap();

    let (events, incoming) = mpsc::channel::<notify::Result<Event>>();
    let mut watcher = notify::recommended_watcher(move |event| {
        let _ = events.send(event);
    })
    .unwrap();
    watcher
        .watch(&root_path, RecursiveMode::NonRecursive)
        .unwrap();

    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temp)
        .unwrap();
    file.write_all(b"# Replacement").unwrap();
    file.sync_all().unwrap();
    drop(file);
    fs::rename(temp, &target).unwrap();

    let mut inbox = Inbox::default();
    inbox.opened.insert(target.clone());
    let synthetic_now = Instant::now();
    let deadline = synthetic_now + Duration::from_secs(3);
    let mut count = 0;
    loop {
        let next = incoming
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("observed the matching native From, To and Both events");
        let is_pair = next.as_ref().is_ok_and(|event| {
            matches!(
                event.kind,
                EventKind::Modify(ModifyKind::Name(RenameMode::Both))
            ) && event.paths.last() == Some(&target)
        });
        let changed_schedule = inbox.notice(next, synthetic_now + Duration::from_millis(count));
        if is_pair {
            assert!(
                changed_schedule,
                "real native evidence must shorten the deadline"
            );
            break;
        }
        count += 1;
    }
    let soon = inbox.drain(synthetic_now + Duration::from_millis(count + 45), true);
    assert_eq!(soon.ready, HashSet::from([target.clone()]));
    assert_eq!(fs::read_to_string(target).unwrap(), "# Replacement");
}
