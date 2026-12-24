//! A local typed diagnostics log. Rune supplies the logging facade; this sink accepts
//! Nomder image and workspace events. It never renders arbitrary message arguments.
use std::{
    cell::Cell,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
        mpsc::{SyncSender, sync_channel},
    },
    time::{Instant, SystemTime, UNIX_EPOCH},
};
const TARGET: &str = "nomder::image-diagnostics";
const CAP: usize = 512 * 1024;
const KEEP: usize = 5;
static SINK: OnceLock<Sink> = OnceLock::new();
static NEXT: AtomicU64 = AtomicU64::new(1);
thread_local! {
    static IMAGE: Cell<Option<Trace>> = const { Cell::new(None) };
    static PACKET: Cell<Option<Record>> = const { Cell::new(None) };
}
#[derive(Clone, Copy, Debug)]
pub(crate) enum Event {
    Started,
    LookupReady,
    DiskFresh,
    DiskOfflineStale,
    StaleFirst,
    BlockingPolicy,
    BlockingAttachment,
    BlockingExpired,
    DiskMiss,
    OfflineUnavailable,
    CacheDisabled,
    CacheKeyUnavailable,
    CacheInvalidOrUnavailable,
    DiskStored,
    DiskStoreFailed,
    HttpRoute,
    HttpRouteElapsed,
    HttpImage,
    HttpHeadersElapsed,
    HttpRedirected,
    HttpTimeout,
    HttpFailed,
    BodyReady,
    NotModified,
    NewBody,
    NotPersistable,
    DecodeReady,
    DecodeFailed,
    TextureReady,
    UpdateDecodeReady,
    UpdateTextureReady,
    UpdateDecodeFailed,
    ImageUnwanted,
    ValidationQueueFull,
    WorkspaceLoaded,
    WorkspaceReadFailed,
    WorkspaceSaved,
    WorkspaceSaveFailed,
}
#[derive(Clone, Copy)]
pub(crate) struct Trace {
    id: u64,
    began: Instant,
}
impl Default for Trace {
    fn default() -> Self {
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            began: Instant::now(),
        }
    }
}
impl Trace {
    pub(crate) fn emit(self, event: Event, value: u64) {
        if SINK.get().is_none() {
            return;
        }
        let r = Record {
            id: self.id,
            elapsed_ms: millis(self.began),
            event,
            value,
        };
        PACKET.with(|slot| {
            slot.set(Some(r));
            rune_log::info!(target: TARGET, "image-event");
            slot.set(None);
        });
    }
    pub(crate) fn around<T>(self, f: impl FnOnce() -> T) -> T {
        struct Reset(Option<Trace>);
        impl Drop for Reset {
            fn drop(&mut self) {
                IMAGE.with(|slot| slot.set(self.0));
            }
        }
        let _reset = Reset(IMAGE.with(|slot| slot.replace(Some(self))));
        f()
    }
}
pub(crate) fn current(event: Event, value: u64) {
    IMAGE.with(|slot| {
        if let Some(t) = slot.get() {
            t.emit(event, value);
        }
    });
}
pub(crate) fn millis(start: Instant) -> u64 {
    start.elapsed().as_millis().min(u64::MAX as u128) as u64
}
#[derive(Clone, Copy)]
struct Record {
    id: u64,
    elapsed_ms: u64,
    event: Event,
    value: u64,
}
struct Sink {
    tx: SyncSender<Record>,
    folder: PathBuf,
}
impl rune_log::Log for Sink {
    fn enabled(&self, meta: &rune_log::Metadata<'_>) -> bool {
        meta.target() == TARGET
    }
    fn log(&self, record: &rune_log::Record<'_>) {
        if record.target() == TARGET {
            PACKET.with(|slot| {
                if let Some(event) = slot.take() {
                    let _ = self.tx.try_send(event);
                }
            });
        }
    }
    fn flush(&self) {}
}
pub(crate) fn folder() -> Option<PathBuf> {
    SINK.get().map(|s| s.folder.clone())
}
pub(crate) fn init() {
    let Some(state) = nomder_core::recent::state_dir() else {
        return;
    };
    let folder = state.join("logs");
    let (tx, rx) = sync_channel(512);
    let path = folder.clone();
    if std::thread::Builder::new()
        .name("nomder-image-log".into())
        .spawn(move || {
            if let Ok(file) = open_run(&path) {
                let mut writer = Bounded { file, written: 0 };
                while let Ok(record) = rx.recv() {
                    if writer.write(record).is_err() {
                        break;
                    }
                }
            }
        })
        .is_err()
    {
        return;
    }
    if SINK.set(Sink { tx, folder }).is_ok() {
        if let Some(sink) = SINK.get() {
            if rune_log::set_logger(sink).is_ok() {
                rune_log::set_max_level(rune_log::LevelFilter::Info);
            }
        }
    }
}
fn open_run(dir: &Path) -> io::Result<fs::File> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)?;
    if !fs::symlink_metadata(dir)?.is_dir() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let name = format!("nomder-images-{suffix:020}-{}.log", std::process::id());
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(dir.join(&name))?;
    let mut runs: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|e| {
            e.file_name()
                .to_str()
                .and_then(|s| s.strip_prefix("nomder-images-"))
                .and_then(|s| s.strip_suffix(".log"))
                .and_then(|s| s.split_once('-'))
                .is_some_and(|(n, p)| {
                    !n.is_empty()
                        && !p.is_empty()
                        && n.bytes().all(|b| b.is_ascii_digit())
                        && p.bytes().all(|b| b.is_ascii_digit())
                })
                && e.file_type().is_ok_and(|m| m.is_file())
        })
        .collect();
    runs.sort_by_key(|e| e.file_name());
    let excess = runs.len().saturating_sub(KEEP);
    for e in runs.into_iter().take(excess) {
        let _ = fs::remove_file(e.path());
    }
    Ok(file)
}
struct Bounded<W> {
    file: W,
    written: usize,
}
impl<W: Write> Bounded<W> {
    fn write(&mut self, r: Record) -> io::Result<()> {
        if self.written >= CAP {
            return Ok(());
        }
        let line = format!(
            "v={} build={} platform={}/{} level=INFO module={} request={} elapsed_ms={} event={:?} value={}\n",
            env!("CARGO_PKG_VERSION"),
            crate::app_log::BUILD_VERSION,
            std::env::consts::OS,
            std::env::consts::ARCH,
            match r.event{Event::WorkspaceLoaded|Event::WorkspaceReadFailed|Event::WorkspaceSaved|Event::WorkspaceSaveFailed=>"workspace",_=>"image"},
            r.id,
            r.elapsed_ms,
            r.event,
            r.value
        );
        if self.written + line.len() > CAP {
            self.written = CAP;
            return Ok(());
        }
        self.file.write_all(line.as_bytes())?;
        self.written += line.len();
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn payload_only_fixed_schema_and_size_is_bounded() {
        let mut writer = Bounded {
            file: Vec::new(),
            written: 0,
        };
        for _ in 0..8000 {
            writer
                .write(Record {
                    id: 1,
                    elapsed_ms: 2,
                    event: Event::HttpRoute,
                    value: 302,
                })
                .unwrap();
        }
        let s = std::str::from_utf8(&writer.file).unwrap();
        assert!(s.contains("request=1 elapsed_ms=2 event=HttpRoute value=302"));
        assert!(writer.file.len() <= CAP);
        assert!(!s.contains("http://") && !s.contains("https://") && !s.contains("authorization"));
    }
    #[test]
    fn retention_only_removes_our_old_runs() {
        let f = crate::menu_tests::Fixture::new();
        let dir = f.0.join("logs");
        fs::create_dir(&dir).unwrap();
        let note = dir.join("nomder-images-user-note.log");
        fs::write(&note, "keep").unwrap();
        for _ in 0..(KEEP + 3) {
            drop(open_run(&dir).unwrap());
        }
        assert_eq!(fs::read_dir(dir).unwrap().count(), KEEP + 1);
        assert_eq!(fs::read_to_string(note).unwrap(), "keep");
    }
    #[test]
    fn bad_directory_is_contained() {
        let f = crate::menu_tests::Fixture::new();
        let not_dir = f.file("not-a-directory", "x");
        assert!(open_run(&not_dir).is_err());
        assert_eq!(fs::read_to_string(not_dir).unwrap(), "x");
    }
}
