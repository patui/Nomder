//! One shared HTTP client and TLS trust configuration for every remote image request (#207).
//!
//! The client (and with it the OS TLS trust store) is built exactly once, on a dedicated
//! background thread named `net-trust-init`, so neither the UI thread nor app startup waits
//! for trust-store loading. Fetch workers that arrive earlier wait for that same build.
//!
//! The shared client never follows redirects itself. Ordinary image requests follow redirects
//! in `send`, applying the same public-HTTPS and hop-limit checks that the former per-policy
//! redirect client applied; validation and attachment-route requests never follow redirects.
use super::*;
use reqwest::blocking::{RequestBuilder, Response};
use std::{
    sync::{Condvar, Mutex},
    thread::{self},
};

/// Fixed, bounded error classes for TLS/client initialization diagnostics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TlsInitError {
    None = 0,
    /// The HTTP client or its TLS backend could not be built.
    ClientBuild = 1,
    /// The background init thread could not be spawned; the client was built on a fetch worker.
    ThreadSpawn = 2,
}

/// Bounded elapsed-time buckets (milliseconds): 0, 1-9, 10-49, 50-199, 200-999, >=1000.
pub(super) fn elapsed_bucket(ms: u64) -> u64 {
    match ms {
        0 => 0,
        1..=9 => 1,
        10..=49 => 2,
        50..=199 => 3,
        200..=999 => 4,
        _ => 5,
    }
}

#[derive(Default)]
struct State {
    started: bool,
    result: Option<Result<Client, ()>>,
}

struct Shared {
    state: Mutex<State>,
    ready: Condvar,
}

static SHARED: Shared = Shared {
    state: Mutex::new(State {
        started: false,
        result: None,
    }),
    ready: Condvar::new(),
};
/// Set when the background thread could not be spawned.
static SPAWN_FAILED: AtomicBool = AtomicBool::new(false);
#[cfg(test)]
static BUILD_COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
#[cfg(test)]
static BUILD_THREAD: Mutex<Option<std::thread::ThreadId>> = Mutex::new(None);

/// The single production HTTP client builder. Every remote image request uses this client.
fn build_client() -> Result<Client, reqwest::Error> {
    #[cfg(test)]
    BUILD_COUNT.fetch_add(1, Ordering::SeqCst);
    #[cfg(test)]
    {
        *BUILD_THREAD.lock().unwrap() = Some(thread::current().id());
    }
    Client::builder()
        .https_only(true)
        // A proxy can independently resolve URLs and bypass the public-address filter.
        .no_proxy()
        .referer(false)
        .dns_resolver(Arc::new(PublicDns))
        // Redirects are followed explicitly in `send`, so one client serves both the
        // redirect-following and the never-redirect (validation/attachment) request kinds.
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(12))
        .pool_max_idle_per_host(1)
        .build()
}

fn build_and_store(shared: &Shared, mut error: TlsInitError) {
    let started = std::time::Instant::now();
    let built = build_client().map_err(|_| ());
    if built.is_err() {
        error = TlsInitError::ClientBuild;
    }
    let bucket = elapsed_bucket(crate::diagnostics::millis(started));
    {
        let mut state = shared.state.lock().unwrap_or_else(|e| e.into_inner());
        state.result = Some(built);
    }
    shared.ready.notify_all();
    // Process-level record: fixed event names and bounded numbers only.
    let trace = crate::diagnostics::Trace::default();
    trace.emit(crate::diagnostics::Event::TlsInitElapsedBucket, bucket);
    if error != TlsInitError::None {
        trace.emit(crate::diagnostics::Event::TlsInitError, error as u64);
    }
}

/// Starts the background initialization once. Never blocks the caller on the build itself.
pub(super) fn prewarm() {
    let mut state = SHARED.state.lock().unwrap_or_else(|e| e.into_inner());
    if state.started {
        return;
    }
    state.started = true;
    drop(state);
    let spawned = thread::Builder::new()
        .name("net-trust-init".into())
        .spawn(|| build_and_store(&SHARED, TlsInitError::None));
    if spawned.is_err() {
        // Do not build here: `prewarm` may run on the UI thread. The first fetch worker builds.
        SPAWN_FAILED.store(true, Ordering::SeqCst);
    }
}

/// Returns the one shared client, waiting for the background initialization if needed.
pub(super) fn shared_client() -> Result<Client, &'static str> {
    prewarm();
    if SPAWN_FAILED.swap(false, Ordering::SeqCst) {
        let state = SHARED.state.lock().unwrap_or_else(|e| e.into_inner());
        let build_here = state.result.is_none();
        drop(state);
        if build_here {
            build_and_store(&SHARED, TlsInitError::ThreadSpawn);
        }
    }
    let mut state = SHARED.state.lock().unwrap_or_else(|e| e.into_inner());
    while state.result.is_none() {
        state = SHARED.ready.wait(state).unwrap_or_else(|e| e.into_inner());
    }
    state
        .result
        .as_ref()
        .unwrap()
        .clone()
        .map_err(|_| "Could not initialize image networking")
}

/// Same rule as the former `image_redirect` policy: `previous` counts the initial URL plus
/// already followed hops, matching reqwest's `Attempt::previous().len()`.
fn follow_hop(previous: usize, next: &Url) -> bool {
    previous < 5 && public_url(next)
}

fn redirect_status(status: StatusCode) -> bool {
    matches!(status.as_u16(), 301 | 302 | 303 | 307 | 308)
}

/// Sends one GET. With `follow`, redirects are followed like the former custom redirect
/// policy: at most while fewer than 5 URLs precede the hop, and only to public HTTPS URLs.
/// Without `follow`, the first response is returned unchanged (validation and attachment routes).
pub(super) fn send(
    client: &Client,
    url: &Url,
    follow: bool,
    build: impl Fn(&Client, Url) -> RequestBuilder,
) -> reqwest::Result<Response> {
    let mut current = url.clone();
    let mut previous = 0usize;
    loop {
        let response = build(client, current.clone()).send()?;
        if !follow || !redirect_status(response.status()) {
            return Ok(response);
        }
        let next = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|loc| current.join(loc).ok());
        let Some(next) = next else {
            return Ok(response);
        };
        previous += 1;
        if !follow_hop(previous, &next) {
            return Ok(response);
        }
        drop(response);
        current = next;
    }
}

#[cfg(test)]
fn build_count() -> usize {
    BUILD_COUNT.load(Ordering::SeqCst)
}

#[cfg(test)]
fn build_thread() -> Option<std::thread::ThreadId> {
    *BUILD_THREAD.lock().unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_tls_client_is_built_once_on_the_background_init_thread() {
        let caller = std::thread::current().id();
        // Startup prewarm and concurrent fetch workers all share one build.
        prewarm();
        let handles: Vec<_> = (0..8)
            .map(|_| std::thread::spawn(|| shared_client().map(|c| c as Client).is_ok()))
            .collect();
        for h in handles {
            assert!(h.join().unwrap());
        }
        assert!(shared_client().is_ok());
        prewarm();
        assert_eq!(build_count(), 1, "exactly one client/TLS config");
        let builder = build_thread().expect("client was built");
        assert_ne!(
            builder, caller,
            "TLS init must not run on the calling thread"
        );
    }

    #[test]
    fn tls_init_elapsed_buckets_are_bounded() {
        let buckets: Vec<u64> = [0, 1, 9, 10, 49, 50, 199, 200, 999, 1000, u64::MAX]
            .iter()
            .map(|&ms| elapsed_bucket(ms))
            .collect();
        assert_eq!(buckets, [0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5]);
        assert_eq!(TlsInitError::None as u64, 0);
    }

    #[test]
    fn redirect_hops_keep_the_previous_limit_and_public_https_targets() {
        let public = Url::parse("https://cdn.example.com/a.png").unwrap();
        for previous in 1..5 {
            assert!(follow_hop(previous, &public), "{previous}");
        }
        assert!(!follow_hop(5, &public));
        assert!(!follow_hop(9, &public));
        for target in [
            "http://cdn.example.com/a.png",
            "https://127.0.0.1/a.png",
            "https://10.0.0.1/a.png",
            "https://localhost/a.png",
            "https://cdn.example.com:444/a.png",
        ] {
            assert!(!follow_hop(1, &Url::parse(target).unwrap()), "{target}");
        }
    }

    #[test]
    fn requests_never_follow_redirects_to_non_public_targets() {
        use std::{io::Write, net::TcpListener};
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        let base = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let location = base.join("/image").unwrap();
        let server = std::thread::spawn(move || {
            // Exactly two requests: one direct, one with following enabled. A followed
            // redirect to the loopback target would be a third request.
            for _ in 0..2 {
                let (mut peer, _) = listener.accept().unwrap();
                let mut buf = [0; 2048];
                let n = peer.read(&mut buf).unwrap();
                let text = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
                assert!(!text.contains("referer:") && !text.contains("cookie:"));
                let _ = write!(
                    peer,
                    "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
            }
        });
        let client = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap();
        let get = |client: &Client, target: Url| client.get(target);
        let start = base.join("/start").unwrap();
        let direct = send(&client, &start, false, get).unwrap();
        assert_eq!(direct.status().as_u16(), 302);
        assert_eq!(direct.url().path(), "/start");
        let followed = send(&client, &start, true, get).unwrap();
        assert_eq!(followed.status().as_u16(), 302);
        assert_eq!(followed.url().path(), "/start");
        server.join().unwrap();
    }
}
