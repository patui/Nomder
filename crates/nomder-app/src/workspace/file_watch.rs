//! Native notifications only schedule work. Re-read and reconcile through the
//! same document policy as polling; the watcher cannot save or edit a buffer.
use notify::{
    Event, EventKind, RecursiveMode, Watcher,
    event::{MetadataKind, ModifyKind},
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{self, RecvTimeoutError, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

#[cfg(target_os = "linux")]
mod atomic_publish;
#[cfg(all(test, target_os = "linux"))]
mod atomic_publish_tests;

const SETTLE: Duration = Duration::from_millis(100);
#[cfg(target_os = "linux")]
const ATOMIC_SETTLE: Duration = Duration::from_millis(25);
const MAX_WAIT: Duration = Duration::from_millis(230);
const RETRY_WATCH: Duration = Duration::from_secs(15);

pub(crate) struct FileWatch {
    inbox: Arc<Mutex<Inbox>>,
    // A single slot stands for "read the latest subscription set". Even a slow
    // network directory cannot block the UI or create an unbounded command queue.
    update: SyncSender<()>,
}

#[derive(Default)]
struct Inbox {
    opened: HashSet<PathBuf>,
    dirs: HashSet<PathBuf>,
    pending_dirs: HashMap<PathBuf, Burst>,
    pending: HashMap<PathBuf, Burst>,
    #[cfg(target_os = "linux")]
    atomic: atomic_publish::Evidence,
}

struct Burst {
    first: Instant,
    due: Instant,
    #[cfg(target_os = "linux")]
    awaiting_pair: Option<usize>,
}

#[derive(Default)]
pub(crate) struct Batch {
    pub(crate) ready: HashSet<PathBuf>,
    pub(crate) ready_dirs: HashSet<PathBuf>,
    pub(crate) skip_poll: HashSet<PathBuf>,
    pub(crate) wake_after: Option<Duration>,
}

impl FileWatch {
    #[cfg_attr(test, allow(dead_code))]
    pub(crate) fn start(wake: rune::Waker) -> Option<Self> {
        let inbox = Arc::new(Mutex::new(Inbox::default()));
        let shared = Arc::clone(&inbox);
        let (update, updates) = mpsc::sync_channel(1);

        // Some native backends wait for registration to complete (especially
        // network paths). Keep their lifetime and directory registration away
        // from the UI thread. Dropping FileWatch disconnects the worker.
        thread::Builder::new()
            .name("nomder-file-watch".into())
            .spawn(move || {
                let callback_state = Arc::clone(&shared);
                let Ok(mut watcher) =
                    notify::recommended_watcher(move |event: notify::Result<Event>| {
                        let fresh = {
                            let mut state =
                                callback_state.lock().unwrap_or_else(|err| err.into_inner());
                            state.notice(event, Instant::now())
                        };
                        if fresh {
                            wake();
                        }
                    })
                else {
                    return;
                };
                let mut registered = HashSet::new();
                loop {
                    match updates.recv_timeout(RETRY_WATCH) {
                        Ok(()) | Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                    let wanted: HashSet<PathBuf> = {
                        let state = shared.lock().unwrap_or_else(|err| err.into_inner());
                        state
                            .opened
                            .iter()
                            .filter_map(|p| p.parent().map(Path::to_path_buf))
                            .chain(state.dirs.iter().cloned())
                            .collect()
                    };
                    // Forget missing/removed roots so a recreated directory can
                    // register again on the retry tick. File deletion does not
                    // require re-registering its still-open parent.
                    registered.retain(|dir: &PathBuf| {
                        if wanted.contains(dir) && dir.is_dir() {
                            true
                        } else {
                            let _ = watcher.unwatch(dir);
                            false
                        }
                    });
                    for dir in wanted {
                        if !registered.contains(&dir)
                            && watcher.watch(&dir, RecursiveMode::NonRecursive).is_ok()
                        {
                            registered.insert(dir);
                        }
                    }
                }
            })
            .ok()?;
        Some(Self { inbox, update })
    }

    pub(crate) fn set_paths<'a>(&self, paths: impl Iterator<Item = &'a Path>) {
        let next: HashSet<_> = paths.map(Path::to_path_buf).collect();
        let mut state = self.inbox.lock().unwrap_or_else(|err| err.into_inner());
        if next != state.opened {
            state.pending.retain(|path, _| next.contains(path));
            state.opened = next;
            #[cfg(target_os = "linux")]
            {
                state.atomic = atomic_publish::Evidence::default();
            }
            drop(state);
            let _ = self.update.try_send(());
        }
    }

    pub(crate) fn set_dirs(&self, dirs: impl IntoIterator<Item = PathBuf>) {
        let next: HashSet<_> = dirs.into_iter().collect();
        let mut state = self.inbox.lock().unwrap_or_else(|err| err.into_inner());
        if next != state.dirs {
            state.pending_dirs.retain(|path, _| next.contains(path));
            state.dirs = next;
            drop(state);
            let _ = self.update.try_send(());
        }
    }

    pub(crate) fn drain(&self, now: Instant, fallback_due: bool) -> Batch {
        self.inbox
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .drain(now, fallback_due)
    }
}

impl Inbox {
    fn notice(&mut self, result: notify::Result<Event>, now: Instant) -> bool {
        // Independent directory lane. File content/metadata edits must not rebuild the tree.
        let dirs = match &result {
            Ok(event) if !event.need_rescan() => {
                if matches!(event.kind, EventKind::Create(_) | EventKind::Remove(_) | EventKind::Any
                    | EventKind::Modify(ModifyKind::Name(_) | ModifyKind::Any | ModifyKind::Other)) {
                    self.dirs.iter().filter(|dir| event.paths.iter().any(|path|
                        path == *dir || same_file_path(path, dir) || path.parent().is_some_and(|parent| same_file_path(parent, dir))))
                        .cloned().collect()
                } else { HashSet::new() }
            }
            _ => self.dirs.clone(),
        };
        let mut dir_fresh = false;
        for path in dirs {
            self.pending_dirs.entry(path).and_modify(|queued| {
                queued.due = (now + SETTLE).min(queued.first + MAX_WAIT);
            }).or_insert_with(|| {
                dir_fresh = true;
                Burst { first: now, due: now + SETTLE, #[cfg(target_os = "linux")] awaiting_pair: None }
            });
        }
        #[cfg(target_os = "linux")]
        let hint = match &result {
            Ok(event) if !event.need_rescan() => self.atomic.observe(event, now, &self.opened),
            _ => {
                self.atomic = atomic_publish::Evidence::default();
                atomic_publish::Hint::Ordinary
            }
        };
        let paths = match result {
            Ok(event) if !event.need_rescan() => {
                if event.kind.is_access()
                    || matches!(
                        event.kind,
                        EventKind::Modify(ModifyKind::Metadata(MetadataKind::AccessTime))
                    )
                {
                    return dir_fresh;
                }
                let mut hit = HashSet::new();
                for p in &event.paths {
                    if self.opened.contains(p) {
                        hit.insert(p.clone());
                    } else {
                        // Some backends only report the parent; renamed file
                        // events can also report both destination and source.
                        for opened in &self.opened {
                            if same_file_path(opened, p) || opened.parent() == Some(p) {
                                hit.insert(opened.clone());
                            }
                        }
                    }
                }
                hit
            }
            // Native queue overflow or driver errors cannot discard changes.
            // Recheck currently open files and keep the independent poll tick.
            _ => self.opened.clone(),
        };
        let mut fresh = dir_fresh;
        for path in paths {
            self.pending
                .entry(path)
                .and_modify(|queued| {
                    #[cfg(target_os = "linux")]
                    {
                        use atomic_publish::Hint;
                        if let Hint::VerifiedPair(tracker) = hint
                            && queued.awaiting_pair.take() == Some(tracker)
                        {
                            let before = queued.due;
                            queued.due = before.min(now + ATOMIC_SETTLE);
                            fresh |= queued.due < before;
                            return;
                        }
                        queued.awaiting_pair = None;
                    }
                    queued.due = (now + SETTLE).min(queued.first + MAX_WAIT);
                })
                .or_insert_with(|| {
                    fresh = true;
                    Burst {
                        first: now,
                        due: now + SETTLE,
                        #[cfg(target_os = "linux")]
                        awaiting_pair: match hint {
                            atomic_publish::Hint::UnpairedTo(tracker) => Some(tracker),
                            _ => None,
                        },
                    }
                });
        }
        fresh
    }

    fn drain(&mut self, now: Instant, fallback_due: bool) -> Batch {
        let mut result = Batch::default();
        self.pending.retain(|path, queued| {
            if fallback_due {
                result.skip_poll.insert(path.clone());
            }
            if queued.due <= now {
                result.ready.insert(path.clone());
                false
            } else {
                let left = queued.due - now;
                result.wake_after =
                    Some(result.wake_after.map_or(left, |earlier| earlier.min(left)));
                true
            }
        });
        self.pending_dirs.retain(|path, queued| {
            if queued.due <= now {
                result.ready_dirs.insert(path.clone());
                false
            } else {
                let left = queued.due - now;
                result.wake_after = Some(result.wake_after.map_or(left, |earlier| earlier.min(left)));
                true
            }
        });
        result
    }
}

fn same_file_path(opened: &Path, reported: &Path) -> bool {
    #[cfg(windows)]
    {
        opened
            .as_os_str()
            .eq_ignore_ascii_case(reported.as_os_str())
    }
    #[cfg(not(windows))]
    {
        opened == reported
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{AccessKind, DataChange, RenameMode};

    #[test]
    fn directory_notifications_are_independent_and_include_both_rename_parents() {
        let a=PathBuf::from("root/a");let b=PathBuf::from("root/b");
        let now=Instant::now();let mut inbox=Inbox::default();
        inbox.dirs.extend([a.clone(),b.clone()]);
        let doc=a.join("existing.md");inbox.opened.insert(doc.clone());
        let event=Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Any))).add_path(doc.clone());
        assert!(inbox.notice(Ok(event),now));
        assert!(inbox.pending_dirs.is_empty());
        let event=Event::new(EventKind::Modify(ModifyKind::Name(RenameMode::Both)))
            .add_path(a.join("old.md")).add_path(b.join("new.md"));
        assert!(inbox.notice(Ok(event),now));
        let batch=inbox.drain(now+SETTLE,false);
        assert_eq!(batch.ready_dirs,HashSet::from([a,b]));
        assert_eq!(batch.ready,HashSet::from([doc]));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn real_native_watch_receives_folder_only_changes_without_document_or_polling() {
        let dir = std::env::temp_dir().join(format!("nomder-dir-watch-{}-{}",std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&dir).unwrap();
        let dir=std::fs::canonicalize(dir).unwrap();
        let watch=FileWatch::start(Arc::new(||{})).expect("native watcher");
        watch.set_dirs([dir.clone()]);
        // The registration thread is asynchronous. Trigger distinct real file
        // additions until it sees one; drain never invokes any polling fallback.
        let start=Instant::now();let mut seen=false;let mut index=0;
        while start.elapsed()<Duration::from_secs(5){
            std::fs::write(dir.join(format!("probe-{index}.md")),b"test").unwrap();index+=1;
            thread::sleep(Duration::from_millis(150));
            let batch=watch.drain(Instant::now(),false);
            assert!(batch.ready.is_empty());
            if batch.ready_dirs.contains(&dir){seen=true;break;}
        }
        drop(watch);std::fs::remove_dir_all(dir).unwrap();
        assert!(seen,"real directory event never arrived");
    }

    #[test]
    fn ignores_reads_and_unopened_files_and_coalesces_repeated_renames() {
        let doc = PathBuf::from("project/open.md");
        let other = PathBuf::from("project/unrelated.md");
        let now = Instant::now();
        let mut inbox = Inbox::default();
        inbox.opened.insert(doc.clone());
        let data = EventKind::Modify(ModifyKind::Data(DataChange::Any));
        assert!(!inbox.notice(Ok(Event::new(data).add_path(other.clone())), now));
        assert!(!inbox.notice(
            Ok(Event::new(EventKind::Access(AccessKind::Read)).add_path(doc.clone())),
            now
        ));
        let rename = EventKind::Modify(ModifyKind::Name(RenameMode::Both));
        assert!(inbox.notice(
            Ok(Event::new(rename).add_path(other).add_path(doc.clone())),
            now
        ));
        assert!(!inbox.notice(
            Ok(Event::new(data).add_path(doc.clone())),
            now + Duration::from_millis(50)
        ));
        let mid = inbox.drain(now + SETTLE, true);
        assert!(mid.ready.is_empty());
        assert!(mid.skip_poll.contains(&doc));
        assert_eq!(mid.wake_after, Some(Duration::from_millis(50)));
        let due = inbox.drain(now + Duration::from_millis(150), true);
        assert_eq!(due.ready, HashSet::from([doc]));
        assert!(inbox.drain(now + MAX_WAIT, false).ready.is_empty());
    }

    #[test]
    fn busy_file_has_a_bounded_deadline_and_a_rescan_is_not_lost() {
        let path = PathBuf::from("open.md");
        let mut inbox = Inbox::default();
        inbox.opened.insert(path.clone());
        let now = Instant::now();
        for n in [0, 70, 140, 210] {
            inbox.notice(
                Err(notify::Error::generic("lost events")),
                now + Duration::from_millis(n),
            );
        }
        assert!(
            inbox
                .drain(now + MAX_WAIT - Duration::from_millis(1), false)
                .ready
                .is_empty()
        );
        assert_eq!(
            inbox.drain(now + MAX_WAIT, false).ready,
            HashSet::from([path])
        );
    }
}
