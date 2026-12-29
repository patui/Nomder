//! Network and file I/O run only on image workers (or the single maintenance worker).
use super::{
    disk::{self, Meta},
    *,
};
use crate::diagnostics::{Event, Trace, millis};
use std::{
    fs,
    path::PathBuf,
    sync::{
        Mutex,
        atomic::AtomicU64,
        mpsc::{SyncSender, sync_channel},
    },
};
// Opt-in diagnostics contain neither URLs nor names, headers or filesystem paths.
fn cache_event(kind: &'static str) {
    static TRACE: OnceLock<bool> = OnceLock::new();
    if *TRACE.get_or_init(|| std::env::var_os("NOMDER_IMAGE_CACHE_TRACE").is_some_and(|v| v == "1"))
    {
        crate::diag_eprintln!("nomder-image-cache {kind}");
    }
}
type Bytes = Arc<[u8]>;
type ErrMsg = &'static str;
#[derive(Clone)]
pub(super) enum Reply {
    Body(Meta, Bytes),
    Same(Meta),
}
#[derive(Default)]
pub(super) struct Notice {
    pub meta: Option<Meta>,
    pub replacement: Option<Bytes>,
    pub validated: bool,
    pub trace: Trace,
}
pub(super) type Ticket = Arc<Mutex<Notice>>;
type Job = Box<dyn FnOnce() + Send>;
type WireResult = Result<Reply, ErrMsg>;
type Fetch = fn(&Url, usize, Option<&Meta>) -> WireResult;
#[derive(Default)]
struct Flight {
    result: Mutex<Option<WireResult>>,
    ready: std::sync::Condvar,
}
type Flights = HashMap<(Url, Option<String>, u64, usize), Arc<Flight>>;
pub(super) struct Service {
    #[cfg(test)]
    pub(super) fixture_fetch: OnceLock<Fetch>,
    flights: Mutex<Flights>,
    settings_jobs: Mutex<Vec<std::thread::JoinHandle<()>>>,
    dir: PathBuf,
    prefs: PathBuf,
    pub disk: AtomicBool,
    pub offline: AtomicBool,
    generation: AtomicU64,
    files: Mutex<()>,
    work: SyncSender<Job>,
    wake: OnceLock<rune::Waker>,
}
fn locations() -> Option<(PathBuf, PathBuf)> {
    let state = nomder_core::recent::state_dir()?;
    let cache = if std::env::var_os("NOMDER_STATE_DIR").is_some() {
        state.join("cache")
    } else if cfg!(windows) {
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Nomder/cache")
    } else if cfg!(target_os = "macos") {
        PathBuf::from(std::env::var_os("HOME")?).join("Library/Caches/Nomder")
    } else {
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".cache")))?
            .join("Nomder")
    };
    Some((
        cache.join("https-images-v1"),
        state.join("image-cache-settings-v1"),
    ))
}
impl Service {
    pub fn for_user(wake: rune::Waker) -> Option<Arc<Self>> {
        let (d, p) = locations()?;
        let service = Self::new(d, p);
        let _ = service.wake.set(wake);
        Some(service)
    }
    pub fn new(dir: PathBuf, prefs: PathBuf) -> Arc<Self> {
        let p = fs::read_to_string(&prefs).unwrap_or_default();
        let (tx, rx) = sync_channel::<Job>(64);
        std::thread::spawn(move || {
            while let Ok(j) = rx.recv() {
                j()
            }
        });
        Arc::new(Self {
            dir,
            prefs,
            disk: AtomicBool::new(!p.contains("disk=0")),
            offline: AtomicBool::new(p.contains("offline=1")),
            generation: AtomicU64::new(0),
            files: Mutex::new(()),
            work: tx,
            wake: OnceLock::new(),
            #[cfg(test)]
            fixture_fetch: OnceLock::new(),
            flights: Mutex::default(),
            settings_jobs: Mutex::default(),
        })
    }
    pub fn settings(self: &Arc<Self>, which: u8) {
        let ticket = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        match which {
            0 => {
                self.disk.fetch_xor(true, Ordering::SeqCst);
            }
            1 => {
                self.offline.fetch_xor(true, Ordering::SeqCst);
            }
            _ => (),
        }
        let s = self.clone();
        let job = std::thread::spawn(move || {
            let _guard = s.files.lock().unwrap();
            if which == 2 {
                let _ = disk::trim(&s.dir, 0);
            }
            if s.generation.load(Ordering::SeqCst) == ticket {
                if let Some(p) = s.prefs.parent() {
                    let _ = fs::create_dir_all(p);
                }
                let temp = s
                    .prefs
                    .with_extension(format!("tmp-{}", std::process::id()));
                if fs::write(
                    &temp,
                    format!(
                        "disk={}\noffline={}\n",
                        s.disk.load(Ordering::SeqCst) as u8,
                        s.offline.load(Ordering::SeqCst) as u8
                    ),
                )
                .is_ok()
                {
                    let _ = fs::rename(temp, &s.prefs);
                }
            }
        });
        let mut jobs = self.settings_jobs.lock().unwrap();
        jobs.retain(|j| !j.is_finished());
        jobs.push(job);
    }
    // Normal shutdown waits only for requested local settings/purge operations, never for HTTP.
    /// Settings generation: incremented once per settings toggle or purge.
    pub fn settings_generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }
    pub fn finish_settings(&self) {
        for job in self.settings_jobs.lock().unwrap().drain(..) {
            let _ = job.join();
        }
    }
    fn disk_action<T>(&self, generation: u64, f: impl FnOnce(&std::path::Path) -> T) -> Option<T> {
        let _guard = self.files.lock().unwrap();
        (self.disk.load(Ordering::SeqCst) && self.generation.load(Ordering::SeqCst) == generation)
            .then(|| f(&self.dir))
    }
    pub fn load(
        self: &Arc<Self>,
        url: &Url,
        max: usize,
        ticket: Ticket,
        fetch: fn(&Url, usize, Option<&Meta>) -> Result<Reply, ErrMsg>,
    ) -> Result<Bytes, ErrMsg> {
        let trace = ticket.lock().unwrap().trace;
        trace.emit(Event::Started, 0);
        let lookup = std::time::Instant::now();
        let generation = self.generation.load(Ordering::SeqCst);
        let key = disk::key(url);
        let old = key
            .as_ref()
            .and_then(|k| self.disk_action(generation, |dir| disk::read(dir, k)))
            .and_then(|r| match r {
                Ok(x) => Some(x),
                Err(e) => {
                    trace.emit(
                        if e.kind() == std::io::ErrorKind::NotFound {
                            Event::DiskMiss
                        } else {
                            Event::CacheInvalidOrUnavailable
                        },
                        0,
                    );
                    None
                }
            });
        trace.emit(Event::LookupReady, millis(lookup));
        if !self.disk.load(Ordering::SeqCst) {
            trace.emit(Event::CacheDisabled, 0);
        } else if key.is_none() {
            trace.emit(Event::CacheKeyUnavailable, 0);
        }
        let now = disk::now();
        let offline = self.offline.load(Ordering::SeqCst);
        if let Some((m, b)) = &old {
            if now >= m.stamp && (now < m.fresh || (offline && !m.restricted)) {
                trace.emit(
                    if now < m.fresh {
                        Event::DiskFresh
                    } else {
                        Event::DiskOfflineStale
                    },
                    0,
                );
                cache_event(if now < m.fresh {
                    "disk-fresh"
                } else {
                    "disk-offline-stale"
                });
                ticket.lock().unwrap().meta = Some(m.clone());
                return Ok(Arc::from(b.as_slice()));
            }
            if !offline && now >= m.stamp && now < m.fresh.saturating_add(m.swr) && !m.restricted {
                trace.emit(Event::StaleFirst, 0);
                cache_event("disk-stale-revalidate");
                let result: Bytes = Arc::from(b.as_slice());
                ticket.lock().unwrap().meta = Some(m.clone());
                let s = self.clone();
                let u = url.clone();
                let queued = self.work.try_send(Box::new(move || {
                    if s.refresh(
                        &u,
                        max,
                        key.as_deref(),
                        generation,
                        old,
                        ticket,
                        true,
                        fetch,
                    )
                    .is_ok()
                    {
                        s.wake_preview();
                    }
                }));
                if queued.is_err() {
                    trace.emit(Event::ValidationQueueFull, 0);
                }
                return Ok(result);
            }
        }
        if offline {
            trace.emit(Event::OfflineUnavailable, 0);
            cache_event("offline-unavailable");
            return Err("Remote image unavailable offline");
        }
        if let Some((m, _)) = &old {
            trace.emit(
                if attachment::is_origin(url) {
                    Event::BlockingAttachment
                } else if m.restricted {
                    Event::BlockingPolicy
                } else {
                    Event::BlockingExpired
                },
                0,
            );
        }
        cache_event(if old.is_some() {
            "blocking-validation"
        } else {
            "disk-miss"
        });
        self.refresh(
            url,
            max,
            key.as_deref(),
            generation,
            old,
            ticket,
            false,
            fetch,
        )
    }
    fn wake_preview(&self) {
        if let Some(wake) = self.wake.get() {
            wake();
        }
    }
    pub fn recheck(self: &Arc<Self>, url: Url, ticket: Ticket) {
        let s = self.clone();
        let generation = s.generation.load(Ordering::SeqCst);
        let _ = self.work.try_send(Box::new(move || {
            let key = disk::key(&url);
            // The active renderer already owns this checked decoded frame. A successful 304
            // only reveals that frame; don't re-read and rewrite multi-MiB bytes on a tab switch.
            let warm = ticket
                .lock()
                .unwrap()
                .meta
                .clone()
                .filter(|m| !m.object.is_empty());
            let old = warm
                .map(|m| (m, Vec::new()))
                .or_else(|| {
                    key.as_ref().and_then(|k| {
                        s.disk_action(generation, |dir| disk::read(dir, k).ok())
                            .flatten()
                    })
                })
                .or_else(|| {
                    (!s.disk.load(Ordering::SeqCst))
                        .then(|| ticket.lock().unwrap().meta.clone().map(|m| (m, Vec::new())))
                        .flatten()
                });
            #[cfg(test)]
            let fetch = s.fixture_fetch.get().copied().unwrap_or(network);
            #[cfg(not(test))]
            let fetch = network;
            if s.refresh(
                &url,
                MAX_BYTES as usize,
                key.as_deref(),
                generation,
                old,
                ticket.clone(),
                true,
                fetch,
            )
            .is_ok()
            {
                ticket.lock().unwrap().validated = true;
                s.wake_preview();
            }
        }));
    }
    // Deduplicate overlapping mounts (including rapid cross-tab remounts). The key lives only in RAM.
    fn wire(
        &self,
        url: &Url,
        max: usize,
        generation: u64,
        old: Option<&Meta>,
        fetch: Fetch,
    ) -> WireResult {
        let key = (
            url.clone(),
            old.map(|m| format!("{}\n{}\n{}", m.object, m.etag, m.modified)),
            generation,
            max,
        );
        let (f, leader) = {
            let mut entries = self.flights.lock().unwrap();
            match entries.entry(key.clone()) {
                std::collections::hash_map::Entry::Occupied(v) => (v.get().clone(), false),
                std::collections::hash_map::Entry::Vacant(v) => {
                    (v.insert(Arc::new(Flight::default())).clone(), true)
                }
            }
        };
        if !leader {
            let guard = f.result.lock().unwrap();
            return f
                .ready
                .wait_while(guard, |r| r.is_none())
                .unwrap()
                .as_ref()
                .unwrap()
                .clone();
        }
        let result = fetch(url, max, old);
        *f.result.lock().unwrap() = Some(result.clone());
        f.ready.notify_all();
        self.flights.lock().unwrap().remove(&key);
        result
    }
    #[allow(clippy::too_many_arguments)]
    fn refresh(
        &self,
        url: &Url,
        max: usize,
        key: Option<&str>,
        generation: u64,
        old: Option<(Meta, Vec<u8>)>,
        ticket: Ticket,
        background: bool,
        fetch: fn(&Url, usize, Option<&Meta>) -> Result<Reply, ErrMsg>,
    ) -> Result<Bytes, ErrMsg> {
        if self.offline.load(Ordering::SeqCst)
            || self.generation.load(Ordering::SeqCst) != generation
        {
            return Err("Image request cancelled");
        }
        let trace = ticket.lock().unwrap().trace;
        let started = std::time::Instant::now();
        let (mut m, b, changed) = match trace
            .around(|| self.wire(url, max, generation, old.as_ref().map(|p| &p.0), fetch))
            .inspect_err(|e| {
                trace.emit(Event::HttpFailed, millis(started));
                if *e == "Image access withdrawn" {
                    if let Some(k) = key {
                        self.disk_action(generation, |dir| disk::remove(dir, k));
                    }
                }
            })? {
            Reply::Same(m) => {
                let (_, b) = old.ok_or("Unexpected image validation response")?;
                (m, Bytes::from(b), false)
            }
            Reply::Body(m, b) => (m, b, true),
        };
        trace.emit(
            if changed {
                Event::NewBody
            } else {
                Event::NotModified
            },
            millis(started),
        );
        if !m.store {
            trace.emit(Event::NotPersistable, 0);
        }
        m.store &= key.is_some();
        cache_event(if !m.store {
            "not-persistable"
        } else if changed {
            "received-body"
        } else {
            "not-modified"
        });
        if let Some(k) = key {
            if !m.store {
                self.disk_action(generation, |dir| disk::remove(dir, k));
            }
        }
        if changed && m.store && self.disk.load(Ordering::SeqCst) {
            if rune::raster_rgba_contain(&b, 780, 780, LIMITS).is_err()
                && (!b
                    .iter()
                    .copied()
                    .skip_while(u8::is_ascii_whitespace)
                    .next()
                    .is_some_and(|v| v == b'<')
                    || rune::svg_rgba_with_options(
                        &b,
                        &rune::SvgRasterOptions::new(780).limits(LIMITS),
                    )
                    .is_err())
            {
                return Err("Image did not decode within preview limits");
            }
        }
        if m.store && (changed || !b.is_empty()) {
            if let Some(k) = key {
                self.disk_action(generation, |dir| {
                    let now = std::time::Instant::now();
                    trace.emit(
                        if disk::write(dir, k, &m, &b, disk::BUDGET).is_ok() {
                            Event::DiskStored
                        } else {
                            Event::DiskStoreFailed
                        },
                        millis(now),
                    );
                });
            }
        }
        let mut t = ticket.lock().unwrap();
        t.meta = Some(m);
        if changed && background {
            t.replacement = Some(b.clone())
        }
        Ok(b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::{HeaderMap, HeaderValue};
    use std::{path::Path, sync::atomic::AtomicUsize, time::Instant};
    const PNG: &[u8] = include_bytes!("../../../../assets/nomder.png");
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            static N: AtomicUsize = AtomicUsize::new(0);
            let p = std::env::temp_dir().join(format!(
                "nomder-l2-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&p).unwrap();
            Self(p)
        }
        fn service(&self) -> Arc<Service> {
            Service::new(self.0.join("imgs"), self.0.join("prefs"))
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn url() -> Url {
        Url::parse("https://images.example.org/nomder.png").unwrap()
    }
    fn meta(cc: &str) -> Meta {
        let mut h = HeaderMap::new();
        h.insert("cache-control", HeaderValue::from_str(cc).unwrap());
        h.insert("etag", HeaderValue::from_static("\"v1\""));
        Meta::response(&h, disk::now(), disk::now(), None)
    }
    fn missed(_: &Url, _: usize, _: Option<&Meta>) -> Result<Reply, ErrMsg> {
        panic!("network must not run")
    }
    fn success(_: &Url, _: usize, _: Option<&Meta>) -> Result<Reply, ErrMsg> {
        Ok(Reply::Body(meta("max-age=3600"), Arc::from(PNG)))
    }
    fn same(_: &Url, _: usize, old: Option<&Meta>) -> Result<Reply, ErrMsg> {
        assert_eq!(old.unwrap().etag, "\"v1\"");
        Ok(Reply::Same(meta("max-age=60")))
    }
    fn fail(_: &Url, _: usize, _: Option<&Meta>) -> Result<Reply, ErrMsg> {
        Err("unavailable")
    }
    fn seed(s: &Service, m: &Meta) {
        disk::write(&s.dir, &disk::key(&url()).unwrap(), m, PNG, disk::BUDGET).unwrap();
    }
    fn read(s: &Service) -> Meta {
        disk::read(&s.dir, &disk::key(&url()).unwrap()).unwrap().0
    }
    fn wait(f: impl Fn() -> bool) {
        let t = Instant::now();
        while !f() {
            assert!(t.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    #[test]
    fn redirected_object_reuses_fresh_cache_and_rejects_corrupt_and_withdrawn() {
        fn asset(_: &Url, _: usize, old: Option<&Meta>) -> WireResult {
            let mut m = meta("max-age=2592000");
            m.object = "a".repeat(64);
            assert!(old.is_none());
            Ok(Reply::Body(m, Arc::from(PNG)))
        }
        let f = Fixture::new();
        let u = Url::parse(
            "https://github.com/user-attachments/assets/00000000-0000-4000-8000-000000000001",
        )
        .unwrap();
        let s = f.service();
        let t = Ticket::default();
        s.load(&u, MAX_BYTES as usize, t.clone(), asset).unwrap();
        drop(s);
        let s = f.service();
        let cached = disk::read(&s.dir, &disk::key(&u).unwrap()).unwrap().0;
        assert_eq!(cached.object, "a".repeat(64));
        assert!(cached.fresh > disk::now());
        s.offline.store(true, Ordering::SeqCst);
        assert_eq!(
            s.load(&u, MAX_BYTES as usize, t.clone(), missed)
                .unwrap()
                .as_ref(),
            PNG
        );
        s.offline.store(false, Ordering::SeqCst);
        assert_eq!(
            s.load(&u, MAX_BYTES as usize, t.clone(), missed)
                .unwrap()
                .as_ref(),
            PNG
        );
        let file = fs::read_dir(&s.dir)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let mut bytes = fs::read(&file).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        fs::write(file, bytes).unwrap();
        s.load(&u, MAX_BYTES as usize, t.clone(), asset).unwrap();
        let mut stale = disk::read(&s.dir, &disk::key(&u).unwrap()).unwrap().0;
        stale.cc = "no-cache".into();
        stale.fresh = stale.stamp;
        stale.restricted = true;
        disk::write(&s.dir, &disk::key(&u).unwrap(), &stale, PNG, disk::BUDGET).unwrap();
        assert!(
            s.load(&u, MAX_BYTES as usize, t, |_, _, _| Err(
                "Image access withdrawn"
            ))
            .is_err()
        );
        assert!(disk::read(&s.dir, &disk::key(&u).unwrap()).is_err());
    }
    #[test]
    fn ordinary_negotiated_cdn_image_survives_restart_without_another_request() {
        use std::{
            io::Write,
            net::{SocketAddr, TcpListener},
        };
        static FIXTURE: OnceLock<SocketAddr> = OnceLock::new();
        fn fixture(_: &Url, max: usize, old: Option<&Meta>) -> WireResult {
            let url = Url::parse(&format!("http://{}/image", FIXTURE.get().unwrap())).unwrap();
            let client = Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(3))
                .build()
                .unwrap();
            transfer(&client, &url, max, old, true)
        }
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        FIXTURE.set(listener.local_addr().unwrap()).unwrap();
        let server = std::thread::spawn(move || {
            let (mut peer, _) = listener.accept().unwrap();
            let mut request = [0; 2048];
            let n = peer.read(&mut request).unwrap();
            assert!(
                String::from_utf8_lossy(&request[..n])
                    .to_ascii_lowercase()
                    .contains("accept-encoding: identity")
            );
            write!(peer, "HTTP/1.1 200 OK\r\nVary: Accept-Encoding\r\nCache-Control: max-age=600, stale-while-revalidate=60\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", PNG.len()).unwrap();
            peer.write_all(PNG).unwrap();
        });
        let f = Fixture::new();
        let first = f.service();
        assert_eq!(
            &*first
                .load(&url(), MAX_BYTES as usize, Ticket::default(), fixture)
                .unwrap(),
            PNG
        );
        server.join().unwrap();
        drop(first);
        let restarted = f.service();
        assert_eq!(
            &*restarted
                .load(&url(), MAX_BYTES as usize, Ticket::default(), missed)
                .unwrap(),
            PNG
        );
    }
    #[test]
    fn simultaneous_same_url_mounts_share_one_request() {
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        fn counted(_: &Url, _: usize, _: Option<&Meta>) -> WireResult {
            CALLS.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(150));
            Ok(Reply::Body(meta("no-store"), Arc::from(PNG)))
        }
        let f = Fixture::new();
        let s = f.service();
        let start = Arc::new(std::sync::Barrier::new(5));
        std::thread::scope(|scope| {
            for _ in 0..4 {
                let s = s.clone();
                let start = start.clone();
                scope.spawn(move || {
                    start.wait();
                    assert!(
                        s.load(&url(), MAX_BYTES as usize, Ticket::default(), counted)
                            .is_ok()
                    );
                });
            }
            start.wait();
        });
        assert_eq!(CALLS.load(Ordering::SeqCst), 1);
    }
    #[test]
    fn restart_uses_disk_and_zero_requests() {
        let f = Fixture::new();
        {
            let s = f.service();
            assert_eq!(
                &*s.load(&url(), MAX_BYTES as usize, Ticket::default(), success)
                    .unwrap(),
                PNG
            );
        }
        let s = f.service();
        assert_eq!(
            &*s.load(&url(), MAX_BYTES as usize, Ticket::default(), missed)
                .unwrap(),
            PNG
        );
    }
    #[test]
    fn stale_304_keeps_same_handle_and_refreshes_metadata() {
        let f = Fixture::new();
        let s = f.service();
        seed(&s, &meta("max-age=0, stale-while-revalidate=60"));
        let t = Ticket::default();
        assert_eq!(
            &*s.load(&url(), MAX_BYTES as usize, t.clone(), same).unwrap(),
            PNG
        );
        wait(|| read(&s).fresh > disk::now());
        assert!(t.lock().unwrap().replacement.is_none());
    }
    #[test]
    fn stale_200_validated_before_publish_bad_200_keeps_old() {
        let f = Fixture::new();
        let s = f.service();
        seed(&s, &meta("max-age=0, stale-while-revalidate=60"));
        let t = Ticket::default();
        const UPDATED:&[u8]=br##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><rect width="32" height="32" fill="blue"/></svg>"##;
        s.load(&url(), MAX_BYTES as usize, t.clone(), |_, _, _| {
            Ok(Reply::Body(meta("max-age=90"), Arc::from(UPDATED)))
        })
        .unwrap();
        wait(|| t.lock().unwrap().replacement.is_some());
        assert_eq!(&**t.lock().unwrap().replacement.as_ref().unwrap(), UPDATED);
        assert_eq!(
            disk::read(&s.dir, &disk::key(&url()).unwrap()).unwrap().1,
            UPDATED
        );
        seed(&s, &meta("no-cache"));
        let x = s.load(&url(), MAX_BYTES as usize, Ticket::default(), |_, _, _| {
            Ok(Reply::Body(
                meta("max-age=900"),
                Arc::from(b"not an image".as_slice()),
            ))
        });
        assert!(x.is_err());
        assert_eq!(read(&s).cc, "no-cache");
    }
    #[test]
    fn offline_respects_revalidation_and_no_store() {
        let f = Fixture::new();
        let s = f.service();
        s.offline.store(true, Ordering::SeqCst);
        assert!(s.load(&url(), 42, Ticket::default(), missed).is_err());
        seed(&s, &meta("max-age=0"));
        assert!(
            s.load(&url(), MAX_BYTES as usize, Ticket::default(), missed)
                .is_ok()
        );
        for cc in ["no-cache", "max-age=0, must-revalidate"] {
            seed(&s, &meta(cc));
            assert!(
                s.load(&url(), MAX_BYTES as usize, Ticket::default(), missed)
                    .is_err()
            )
        }
        s.offline.store(false, Ordering::SeqCst);
        assert!(
            s.load(&url(), MAX_BYTES as usize, Ticket::default(), fail)
                .is_err()
        );
        s.load(&url(), MAX_BYTES as usize, Ticket::default(), |_, _, _| {
            Ok(Reply::Body(meta("no-store"), Arc::from(PNG)))
        })
        .unwrap();
        assert!(
            !s.dir
                .join(format!("{}.nimg", disk::key(&url()).unwrap()))
                .exists()
        );
    }
    #[test]
    fn corrupt_entry_recovers_and_purge_is_scoped() {
        let f = Fixture::new();
        let s = f.service();
        seed(&s, &meta("max-age=3600"));
        let p = s.dir.join(format!("{}.nimg", disk::key(&url()).unwrap()));
        fs::write(&p, b"broken").unwrap();
        s.load(&url(), MAX_BYTES as usize, Ticket::default(), success)
            .unwrap();
        assert!(read(&s).store);
        fs::write(s.dir.join("unrelated"), b"x").unwrap();
        s.settings(2);
        wait(|| !p.exists());
        assert!(s.dir.join("unrelated").exists());
    }
    #[test]
    fn private_filenames_budget_and_conditional_age() {
        let f = Fixture::new();
        let sub = f.0.join("cache");
        let dir = &sub;
        let mut h = HeaderMap::new();
        h.insert(
            "date",
            HeaderValue::from_static("Thu, 01 Jan 1970 00:01:40 GMT"),
        );
        h.insert(
            "expires",
            HeaderValue::from_static("Thu, 01 Jan 1970 00:02:00 GMT"),
        );
        h.insert("age", HeaderValue::from_static("12"));
        let m = Meta::response(&h, 103, 105, None);
        assert_eq!(m.fresh, 111);
        h.insert("vary", HeaderValue::from_static("accept-language"));
        assert!(!Meta::response(&h, 103, 105, None).store);
        for n in 0..2 {
            let k = format!("{n:064x}");
            disk::write(dir, &k, &meta("max-age=3600"), PNG, PNG.len() as u64 + 1024).unwrap();
        }
        assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
        assert!(disk::read(dir, "../escape").is_err());
        assert!(
            disk::key(&Url::parse("https://images.example.org/p?token=secret").unwrap()).is_none()
        );
        assert!(!Path::new(dir).join("escape").exists());
    }
}
