//! Content-free crash summary for the diagnostic bundle (#204).
//!
//! The panic hook records only where the panic happened (source file name and line), whether
//! it was the main thread, the build and the platform. The panic payload is never written: it
//! may quote document text, paths or other user data.
use std::{fs, io::Write, panic::Location, path::Path, time::SystemTime};

pub(crate) const FILE: &str = "last-crash.json";
pub(crate) const SCHEMA: &str = "nomder-crash/1";
/// Largest crash summary accepted into a bundle.
pub(crate) const MAX_BYTES: u64 = 4096;

/// Source file name without directories, limited to a short safe charset.
pub(crate) fn file_label(file: &str) -> String {
    let base = file.rsplit(['/', '\\']).next().unwrap_or("");
    let safe: String = base
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        .take(64)
        .collect();
    if safe.ends_with(".rs") { safe } else { "other".into() }
}

pub(crate) fn summary(location: Option<&Location<'_>>, main_thread: bool, now: SystemTime) -> String {
    format!(
        "{{\"schema\":\"{SCHEMA}\",\"ts\":\"{}\",\"build_version\":\"{}\",\"os\":\"{}\",\"arch\":\"{}\",\"file\":\"{}\",\"line\":{},\"main_thread\":{}}}\n",
        crate::app_log::format_time(now),
        crate::app_log::BUILD_VERSION,
        std::env::consts::OS,
        std::env::consts::ARCH,
        location.map_or_else(|| "other".into(), |l| file_label(l.file())),
        location.map_or(0, |l| l.line()),
        main_thread,
    )
}

/// Write the summary atomically into the log folder. Errors are ignored: a crash report must
/// never turn a panic into a second failure.
pub(crate) fn record(dir: &Path, location: Option<&Location<'_>>) {
    let main_thread = std::thread::current().name() == Some("main");
    let body = summary(location, main_thread, SystemTime::now());
    let tmp = dir.join(format!(".{FILE}.tmp"));
    let _ = fs::remove_file(&tmp);
    let written = super::private_options()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .and_then(|mut f| f.write_all(body.as_bytes()).and_then(|()| f.sync_all()));
    if written.and_then(|()| fs::rename(&tmp, dir.join(FILE))).is_err() {
        let _ = fs::remove_file(&tmp);
    }
}
