//! Typed image and workspace diagnostics (#62). Events go to the structured
//! application log (`app_log`, `nomder-app.log`) instead of a separate
//! `nomder-images-*.log` file. Records carry only fixed event names and typed
//! numbers, never URLs, paths or document content.
//!
//! Filter image loading records by `"target":"image"` and workspace records
//! by `"target":"workspace"`; `"module":"image"` is kept as a field so
//! older grep habits still work. `request` correlates one request's events.
use std::{
    cell::Cell,
    sync::atomic::{AtomicU64, Ordering},
    time::Instant,
};
static NEXT: AtomicU64 = AtomicU64::new(1);
thread_local! {
    static IMAGE: Cell<Option<Trace>> = const { Cell::new(None) };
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
    TlsInitElapsedBucket,
    TlsInitError,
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
impl Event {
    /// Fixed log event name: the variant name, as written by the former
    /// per-run image log, so existing notes about event names stay valid.
    fn name(self) -> &'static str {
        match self {
            Event::Started => "Started",
            Event::LookupReady => "LookupReady",
            Event::DiskFresh => "DiskFresh",
            Event::DiskOfflineStale => "DiskOfflineStale",
            Event::StaleFirst => "StaleFirst",
            Event::BlockingPolicy => "BlockingPolicy",
            Event::BlockingAttachment => "BlockingAttachment",
            Event::BlockingExpired => "BlockingExpired",
            Event::DiskMiss => "DiskMiss",
            Event::OfflineUnavailable => "OfflineUnavailable",
            Event::CacheDisabled => "CacheDisabled",
            Event::CacheKeyUnavailable => "CacheKeyUnavailable",
            Event::CacheInvalidOrUnavailable => "CacheInvalidOrUnavailable",
            Event::DiskStored => "DiskStored",
            Event::DiskStoreFailed => "DiskStoreFailed",
            Event::HttpRoute => "HttpRoute",
            Event::HttpRouteElapsed => "HttpRouteElapsed",
            Event::HttpImage => "HttpImage",
            Event::HttpHeadersElapsed => "HttpHeadersElapsed",
            Event::HttpRedirected => "HttpRedirected",
            Event::HttpTimeout => "HttpTimeout",
            Event::HttpFailed => "HttpFailed",
            Event::TlsInitElapsedBucket => "TlsInitElapsedBucket",
            Event::TlsInitError => "TlsInitError",
            Event::BodyReady => "BodyReady",
            Event::NotModified => "NotModified",
            Event::NewBody => "NewBody",
            Event::NotPersistable => "NotPersistable",
            Event::DecodeReady => "DecodeReady",
            Event::DecodeFailed => "DecodeFailed",
            Event::TextureReady => "TextureReady",
            Event::UpdateDecodeReady => "UpdateDecodeReady",
            Event::UpdateTextureReady => "UpdateTextureReady",
            Event::UpdateDecodeFailed => "UpdateDecodeFailed",
            Event::ImageUnwanted => "ImageUnwanted",
            Event::ValidationQueueFull => "ValidationQueueFull",
            Event::WorkspaceLoaded => "WorkspaceLoaded",
            Event::WorkspaceReadFailed => "WorkspaceReadFailed",
            Event::WorkspaceSaved => "WorkspaceSaved",
            Event::WorkspaceSaveFailed => "WorkspaceSaveFailed",
        }
    }
    fn workspace(self) -> bool {
        matches!(
            self,
            Event::WorkspaceLoaded
                | Event::WorkspaceReadFailed
                | Event::WorkspaceSaved
                | Event::WorkspaceSaveFailed
        )
    }
    /// Failures are logged at WARN so they stand out in the shared log.
    fn level(self) -> crate::app_log::Level {
        use crate::app_log::Level;
        match self {
            Event::DiskStoreFailed
            | Event::HttpTimeout
            | Event::HttpFailed
            | Event::TlsInitError
            | Event::DecodeFailed
            | Event::UpdateDecodeFailed
            | Event::WorkspaceReadFailed
            | Event::WorkspaceSaveFailed => Level::Warn,
            _ => Level::Info,
        }
    }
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
        use crate::app_log::Value as V;
        let module = if event.workspace() {
            "workspace"
        } else {
            "image"
        };
        crate::app_log::log(
            event.level(),
            module,
            event.name(),
            &[
                ("module", V::Code(module)),
                ("request", V::Count(self.id)),
                ("elapsed_ms", V::Count(millis(self.began))),
                ("value", V::Count(value)),
            ],
        );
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
#[cfg(test)]
mod tests {
    use super::*;
    fn records_for(request: u64) -> Vec<String> {
        let needle = format!("\"request\":{request},");
        crate::app_log::captured()
            .into_iter()
            .filter(|l| l.contains(&needle) && l.contains("\"module\":"))
            .collect()
    }
    #[test]
    fn image_events_are_structured_app_log_records_without_content() {
        let trace = Trace::default();
        trace.emit(Event::HttpRoute, 302);
        trace.emit(Event::DecodeFailed, 0);
        let recs = records_for(trace.id);
        assert_eq!(recs.len(), 2, "{recs:?}");
        let v = rune_json::parse(recs[0].trim()).unwrap();
        let root = v.root();
        assert_eq!(root.get("target").unwrap().as_str(), Some("image"));
        assert_eq!(root.get("event").unwrap().as_str(), Some("HttpRoute"));
        assert_eq!(root.get("level").unwrap().as_str(), Some("INFO"));
        let fields = root.get("fields").unwrap();
        assert_eq!(fields.get("module").unwrap().as_str(), Some("image"));
        assert_eq!(fields.get("request").unwrap().as_u64(), Some(trace.id));
        assert_eq!(fields.get("value").unwrap().as_u64(), Some(302));
        assert!(fields.get("elapsed_ms").is_some());
        let v = rune_json::parse(recs[1].trim()).unwrap();
        assert_eq!(v.root().get("level").unwrap().as_str(), Some("WARN"));
        assert_eq!(v.root().get("event").unwrap().as_str(), Some("DecodeFailed"));
        for line in &recs {
            assert!(
                !line.contains("http://")
                    && !line.contains("https://")
                    && !line.contains("authorization")
            );
        }
    }
    #[test]
    fn workspace_events_use_workspace_target_and_current_trace_correlates() {
        let trace = Trace::default();
        trace.emit(Event::WorkspaceSaved, 3);
        trace.around(|| current(Event::DiskFresh, 7));
        current(Event::DiskFresh, 9); // outside any trace: not recorded
        let recs = records_for(trace.id);
        assert_eq!(recs.len(), 2, "{recs:?}");
        assert!(
            recs[0].contains("\"target\":\"workspace\"")
                && recs[0].contains("\"module\":\"workspace\"")
        );
        assert!(recs[1].contains("\"event\":\"DiskFresh\"") && recs[1].contains("\"value\":7"));
    }
    #[test]
    fn event_names_are_distinct_variant_names() {
        let mut names: Vec<_> = [
            Event::Started,
            Event::HttpRoute,
            Event::WorkspaceSaveFailed,
            Event::ImageUnwanted,
        ]
        .iter()
        .map(|e| e.name())
        .collect();
        assert_eq!(names, ["Started", "HttpRoute", "WorkspaceSaveFailed", "ImageUnwanted"]);
        names.dedup();
        assert_eq!(names.len(), 4);
    }
    #[test]
    fn emitting_creates_no_separate_image_log_file() {
        let f = crate::menu_tests::Fixture::new();
        let dir = f.0.join("logs");
        std::fs::create_dir(&dir).unwrap();
        let legacy = dir.join("nomder-images-1-1.log");
        std::fs::write(&legacy, "legacy").unwrap();
        Trace::default().emit(Event::Started, 0);
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["nomder-images-1-1.log".to_owned()]);
        assert_eq!(std::fs::read_to_string(&legacy).unwrap(), "legacy");
    }
}

/// Writes one formatted diagnostic line to stderr, ignoring I/O errors so a detached,
/// read-only, full, or broken standard error handle (such as on Windows GUI launches of a
/// `windows_subsystem = "windows"` binary) never panics the process. Callers pass only
/// fixed messages and error classifications, never document content or private payloads.
#[doc(hidden)]
#[inline]
pub(crate) fn __diag_eprintln(args: std::fmt::Arguments<'_>) {
    use std::io::Write;
    let mut out = std::io::stderr().lock();
    if out.write_fmt(args).is_ok() {
        let _ = out.write_all(b"\n");
    }
}

/// `eprintln!` that never panics when stderr is detached or broken (#205).
#[macro_export]
macro_rules! diag_eprintln {
    () => {{
        let _ = ::std::io::Write::write_all(&mut ::std::io::stderr(), b"\n");
    }};
    ($($arg:tt)*) => {
        $crate::diagnostics::__diag_eprintln(::std::format_args!($($arg)*))
    };
}

#[cfg(test)]
mod stderr_safety_tests {
    use std::process::{Command, Stdio};

    const CHILD: &str = "NOMDER_DIAG_STDERR_CHILD";

    /// Re-executed test child: emit through both macros on the inherited failing stderr.
    #[test]
    fn stderr_child_emits_diagnostics() {
        let Ok(mode) = std::env::var(CHILD) else { return };
        if mode.ends_with("-raw") {
            eprintln!("raw diagnostic probe");
        } else {
            crate::diag_eprintln!("safe diagnostic probe");
            crate::diag_eprintln!();
        }
    }

    fn run_child(mode: &str, stderr: Stdio) -> std::process::ExitStatus {
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "diagnostics::stderr_safety_tests::stderr_child_emits_diagnostics", "--nocapture"])
            .env(CHILD, mode)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(stderr)
            .status()
            .unwrap()
    }

    fn broken_pipe() -> Stdio {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        Stdio::from(writer)
    }

    #[test]
    fn diag_eprintln_survives_broken_pipe_stderr() {
        assert!(run_child("broken-safe", broken_pipe()).success());
        // Control: the raw macro does panic on the same broken pipe, so the probe is real.
        assert!(!run_child("broken-raw", broken_pipe()).success());
    }

    #[cfg(unix)]
    #[test]
    fn diag_eprintln_survives_unwritable_stderr() {
        let full = || Stdio::from(std::fs::OpenOptions::new().write(true).open("/dev/full").unwrap());
        assert!(run_child("full-safe", full()).success());
        assert!(!run_child("full-raw", full()).success());
    }
}
