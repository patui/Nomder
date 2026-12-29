//! Structured application log and exportable diagnostics report (#14).
//!
//! Records use a fixed schema: an RFC 3339 UTC timestamp, a level, a subsystem
//! target and an event name from a closed set, plus typed fields (counts,
//! booleans, static codes). Callers cannot attach document text, clipboard
//! contents, file names or paths, so the log never carries user content.
//! Records are formatted on the calling thread and handed to a background
//! writer through a bounded queue; a full queue drops records instead of
//! blocking the UI, and every I/O failure disables or skips logging silently.
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
        mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub(crate) const FILE: &str = "nomder-app.log";
const ROTATED_PREFIX: &str = "nomder-app.";
/// Size cap of one log file before it rotates.
pub(crate) const CAP: u64 = 512 * 1024;
/// Rotated files kept beside the current one.
pub(crate) const KEEP: usize = 3;
/// Newest bytes of the log included in an exported report.
const TAIL_BYTES: u64 = 64 * 1024;
const QUEUE: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Level {
    Info,
    Warn,
    Error,
}
impl Level {
    fn name(self) -> &'static str {
        match self {
            Level::Info => "INFO",
            Level::Warn => "WARN",
            Level::Error => "ERROR",
        }
    }
}

/// Static field value. There is deliberately no owned-string variant.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Value {
    Count(u64),
    Flag(bool),
    Code(&'static str),
}

/// Map an arbitrary error message to a coarse, content-free category.
pub(crate) fn classify(message: &str) -> &'static str {
    let m = message.to_ascii_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|n| m.contains(n));
    if has(&["changed on disk", "conflict", "points elsewhere"]) {
        "conflict"
    } else if has(&["gib limit"]) {
        // "Read-only file exceeds the 1 GiB limit." is a size refusal, not a permission error (#275).
        "too_large"
    } else if has(&["permission", "denied", "read-only", "readonly"]) {
        "permission"
    } else if has(&["not found", "no such file", "os error 2"]) {
        "not_found"
    } else if has(&["utf-8", "utf8", "encoding"]) {
        "encoding"
    } else if has(&["too large", "16 mib", "limit", "exceed"]) {
        "too_large"
    } else if has(&["extension", "markdown or text"]) {
        "unsupported_type"
    } else if has(&["unavailable", "recovery", "draft"]) {
        "recovery_unavailable"
    } else if has(&["space", "disk full"]) {
        "no_space"
    } else if has(&["already open"]) {
        "already_open"
    } else {
        "other"
    }
}

fn escape(out: &mut String, s: &str) {
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
}

pub(crate) fn format_time(t: SystemTime) -> String {
    let d = t.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = d.as_secs() as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60,
        d.subsec_millis()
    )
}

pub(crate) fn format_record(
    level: Level,
    target: &'static str,
    event: &'static str,
    fields: &[(&'static str, Value)],
) -> String {
    let mut s = String::with_capacity(160);
    s.push_str("{\"ts\":\"");
    s.push_str(&format_time(SystemTime::now()));
    s.push_str("\",\"level\":\"");
    s.push_str(level.name());
    s.push_str("\",\"target\":\"");
    escape(&mut s, target);
    s.push_str("\",\"event\":\"");
    escape(&mut s, event);
    s.push('"');
    if !fields.is_empty() {
        s.push_str(",\"fields\":{");
        for (i, (k, v)) in fields.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            s.push('"');
            escape(&mut s, k);
            s.push_str("\":");
            match v {
                Value::Count(n) => s.push_str(&n.to_string()),
                Value::Flag(b) => s.push_str(if *b { "true" } else { "false" }),
                Value::Code(c) => {
                    s.push('"');
                    escape(&mut s, c);
                    s.push('"');
                }
            }
        }
        s.push('}');
    }
    s.push_str("}\n");
    s
}

enum Msg {
    Line(String),
    Flush(SyncSender<()>),
    Clear(SyncSender<io::Result<usize>>),
    Stop,
}

/// Bounded rotating file writer. Owned by the writer thread in production.
pub(crate) struct Rotating {
    dir: PathBuf,
    file: Option<File>,
    written: u64,
    cap: u64,
    keep: usize,
}
impl Rotating {
    pub(crate) fn open(dir: &Path, cap: u64, keep: usize) -> io::Result<Self> {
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
        let mut r = Rotating {
            dir: dir.to_owned(),
            file: None,
            written: 0,
            cap: cap.max(1),
            keep,
        };
        r.reopen()?;
        Ok(r)
    }
    fn path(&self) -> PathBuf {
        self.dir.join(FILE)
    }
    fn rotated(&self, n: usize) -> PathBuf {
        self.dir.join(format!("{ROTATED_PREFIX}{n}.log"))
    }
    fn private_options() -> OpenOptions {
        let mut options = OpenOptions::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options
    }
    fn reopen(&mut self) -> io::Result<()> {
        if fs::symlink_metadata(self.path()).is_ok_and(|m| !m.is_file()) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let file = Self::private_options().append(true).create(true).open(self.path())?;
        self.written = file.metadata().map(|m| m.len()).unwrap_or(0);
        self.file = Some(file);
        if self.written >= self.cap {
            self.rotate()?;
        }
        Ok(())
    }
    fn rotate(&mut self) -> io::Result<()> {
        self.file = None;
        if self.keep == 0 {
            let _ = fs::remove_file(self.path());
        } else {
            let _ = fs::remove_file(self.rotated(self.keep));
            for n in (1..self.keep).rev() {
                let _ = fs::rename(self.rotated(n), self.rotated(n + 1));
            }
            let _ = fs::rename(self.path(), self.rotated(1));
        }
        self.file = Some(
            Self::private_options()
                .write(true)
                .create(true)
                .truncate(true)
                .open(self.path())?,
        );
        self.written = 0;
        Ok(())
    }
    pub(crate) fn write_line(&mut self, line: &str) -> io::Result<()> {
        if self.written > 0 && self.written + line.len() as u64 > self.cap {
            self.rotate()?;
        }
        if let Some(file) = self.file.as_mut() {
            file.write_all(line.as_bytes())?;
            self.written += line.len() as u64;
        }
        Ok(())
    }
    fn clear(&mut self) -> io::Result<usize> {
        self.file = None;
        let mut removed = 0;
        let paths: Vec<PathBuf> = std::iter::once(self.path())
            .chain((1..=self.keep.max(KEEP)).map(|n| self.rotated(n)))
            .collect();
        for path in paths {
            match fs::remove_file(&path) {
                Ok(()) => removed += 1,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => {
                    let _ = self.reopen();
                    return Err(e);
                }
            }
        }
        if fs::remove_file(self.dir.join(crate::diag_bundle::crash::FILE)).is_ok() {
            removed += 1;
        }
        self.reopen()?;
        Ok(removed)
    }
}

struct Sink {
    tx: SyncSender<Msg>,
    dir: PathBuf,
}
static SINK: OnceLock<Sink> = OnceLock::new();
static DROPPED: AtomicU64 = AtomicU64::new(0);
static FAILED: AtomicU64 = AtomicU64::new(0);

/// Test-only capture of formatted records, so integration tests can assert
/// instrumentation without starting the background writer.
#[cfg(test)]
static CAPTURE: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn writer(dir: PathBuf, rx: Receiver<Msg>) {
    let mut log = Rotating::open(&dir, CAP, KEEP).ok();
    loop {
        let msg = match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(msg) => msg,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        match msg {
            Msg::Line(line) => {
                if log.is_none() {
                    log = Rotating::open(&dir, CAP, KEEP).ok();
                }
                let ok = log.as_mut().is_some_and(|l| l.write_line(&line).is_ok());
                if !ok {
                    FAILED.fetch_add(1, Ordering::Relaxed);
                    log = None;
                }
            }
            Msg::Flush(done) => {
                if let Some(f) = log.as_mut().and_then(|l| l.file.as_mut()) {
                    let _ = f.flush();
                }
                let _ = done.send(());
            }
            Msg::Clear(done) => {
                if log.is_none() {
                    log = Rotating::open(&dir, CAP, KEEP).ok();
                }
                let result = match log.as_mut() {
                    Some(l) => l.clear(),
                    None => Err(io::ErrorKind::NotFound.into()),
                };
                let _ = done.send(result);
            }
            Msg::Stop => break,
        }
    }
}

pub(crate) fn dir() -> Option<PathBuf> {
    SINK.get()
        .map(|s| s.dir.clone())
        .or_else(|| nomder_core::recent::state_dir().map(|s| s.join("logs")))
}

pub(crate) fn active() -> bool {
    SINK.get().is_some()
}

/// Start the background writer. Never fails the application.
pub(crate) fn init() {
    let Some(dir) = nomder_core::recent::state_dir().map(|s| s.join("logs")) else {
        return;
    };
    if SINK.get().is_some() {
        return;
    }
    let (tx, rx) = sync_channel(QUEUE);
    let path = dir.clone();
    if std::thread::Builder::new()
        .name("nomder-app-log".into())
        .spawn(move || writer(path, rx))
        .is_err()
    {
        return;
    }
    let _ = SINK.set(Sink { tx, dir });
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // Only the source line is recorded; the panic payload may quote user data.
        let fields = [(
            "line",
            Value::Count(info.location().map_or(0, |l| l.line() as u64)),
        )];
        if let Some(s) = SINK.get() {
            crate::diag_bundle::crash::record(&s.dir, info.location());
            let _ = s
                .tx
                .try_send(Msg::Line(format_record(Level::Error, "app", "panic", &fields)));
            flush();
        }
        previous(info);
    }));
}

pub(crate) fn log(
    level: Level,
    target: &'static str,
    event: &'static str,
    fields: &[(&'static str, Value)],
) {
    #[cfg(test)]
    CAPTURE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(format_record(level, target, event, fields));
    let Some(sink) = SINK.get() else { return };
    if sink
        .tx
        .try_send(Msg::Line(format_record(level, target, event, fields)))
        .is_err()
    {
        DROPPED.fetch_add(1, Ordering::Relaxed);
    }
}
macro_rules! app_log {
    ($level:expr, $target:expr, $event:expr $(, $k:expr => $v:expr)* $(,)?) => {
        $crate::app_log::log($level, $target, $event, &[$(($k, $v)),*])
    };
}
pub(crate) use app_log;

fn request<T>(make: impl FnOnce(SyncSender<T>) -> Msg) -> Option<T> {
    let sink = SINK.get()?;
    let (tx, rx) = sync_channel(1);
    // Bounded wait without the unstable send_timeout: retry a full queue briefly.
    let mut msg = make(tx);
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    loop {
        match sink.tx.try_send(msg) {
            Ok(()) => break,
            Err(std::sync::mpsc::TrySendError::Full(m)) if std::time::Instant::now() < deadline => {
                msg = m;
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(_) => return None,
        }
    }
    rx.recv_timeout(Duration::from_secs(3)).ok()
}
pub(crate) fn flush() {
    let _ = request(Msg::Flush);
}
pub(crate) fn clear() -> io::Result<usize> {
    if SINK.get().is_some() {
        return request(Msg::Clear).unwrap_or_else(|| Err(io::ErrorKind::TimedOut.into()));
    }
    let Some(dir) = dir() else {
        return Err(io::ErrorKind::NotFound.into());
    };
    if !dir.exists() {
        return Ok(0);
    }
    Rotating::open(&dir, CAP, KEEP)?.clear()
}
pub(crate) fn shutdown() {
    log(Level::Info, "app", "shutdown", &[]);
    flush();
    if let Some(s) = SINK.get() {
        let _ = s.tx.try_send(Msg::Stop);
    }
}

/// Read the newest limit bytes across the current and rotated files, oldest first.
pub(crate) fn tail(dir: &Path, limit: u64) -> Vec<String> {
    let mut chunks: Vec<String> = Vec::new();
    let mut budget = limit;
    let files = std::iter::once(dir.join(FILE))
        .chain((1..=KEEP).map(|n| dir.join(format!("{ROTATED_PREFIX}{n}.log"))));
    for path in files {
        if budget == 0 {
            break;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else { continue };
        let take = (budget as usize).min(bytes.len());
        let start = bytes.len() - take;
        let mut slice = &bytes[start..];
        if start > 0 {
            slice = slice
                .iter()
                .position(|&b| b == b'\n')
                .map_or(&[][..], |i| &slice[i + 1..]);
        }
        budget -= take as u64;
        chunks.push(String::from_utf8_lossy(slice).into_owned());
    }
    chunks.reverse();
    chunks
        .iter()
        .flat_map(|c| c.lines())
        .filter(|l| l.starts_with('{') && l.ends_with('}'))
        .map(str::to_owned)
        .collect()
}

/// Only accept lines this module could have written. Guards the report if a
/// foreign or hand-edited file ends up in the log folder.
fn ours(line: &str) -> bool {
    line.starts_with("{\"ts\":\"")
        && line.contains("\"level\":\"")
        && line.contains("\"target\":\"")
        && line.contains("\"event\":\"")
}

pub(crate) struct ReportInput {
    pub autosave: bool,
    pub remote_images: bool,
    pub tabs: usize,
    pub unavailable_tabs: usize,
    pub dirty_tabs: usize,
    /// Registered tracked state slots and their estimated heap bytes (#199).
    pub state_slots: usize,
    pub state_slot_bytes: usize,
}

/// Full build version computed by build.rs: the plain version for a clean release tag,
/// otherwise <version>+dev.<short-sha>[.dirty], or <version>+dev without git.
pub(crate) const BUILD_VERSION: &str = env!("NOMDER_BUILD_VERSION");

fn json_string(s: &str) -> String {
    let mut out = String::from("\"");
    escape(&mut out, s);
    out.push('"');
    out
}

pub(crate) fn report(dir: Option<&Path>, input: &ReportInput) -> String {
    let mut s = String::new();
    s.push_str("{\n  \"schema\": \"nomder-diagnostics/1\",\n");
    s.push_str(&format!(
        "  \"generated\": \"{}\",\n",
        format_time(SystemTime::now())
    ));
    s.push_str(&format!(
        "  \"app\": {{\"name\": \"Nomder\", \"version\": {}, \"build_version\": {}}},\n",
        json_string(env!("CARGO_PKG_VERSION")),
        json_string(BUILD_VERSION)
    ));
    s.push_str(&format!(
        "  \"platform\": {{\"os\": \"{}\", \"arch\": \"{}\", \"family\": \"{}\", \"debug_build\": {}}},\n",
        std::env::consts::OS,
        std::env::consts::ARCH,
        std::env::consts::FAMILY,
        cfg!(debug_assertions)
    ));
    let set = |name: &str| std::env::var_os(name).is_some();
    s.push_str(&format!(
        "  \"runtime\": {{\"state_dir_override\": {}, \"wayland\": {}, \"x11_display\": {}, \"log_writer_active\": {}}},\n",
        set("NOMDER_STATE_DIR"),
        set("WAYLAND_DISPLAY"),
        set("DISPLAY"),
        active()
    ));
    s.push_str(&format!(
        "  \"settings\": {{\"autosave\": {}, \"remote_images\": {}}},\n",
        input.autosave, input.remote_images
    ));
    s.push_str(&format!(
        "  \"session\": {{\"tabs\": {}, \"unavailable_tabs\": {}, \"unsaved_tabs\": {}}},\n",
        input.tabs, input.unavailable_tabs, input.dirty_tabs
    ));
    s.push_str(&format!(
        "  \"state_slots\": {{\"count\": {}, \"estimated_heap_bytes\": {}}},\n",
        input.state_slots, input.state_slot_bytes
    ));
    let files: Vec<String> = dir
        .map(|d| {
            std::iter::once(FILE.to_owned())
                .chain((1..=KEEP).map(|n| format!("{ROTATED_PREFIX}{n}.log")))
                .filter_map(|name| {
                    let len = fs::metadata(d.join(&name))
                        .ok()
                        .filter(|m| m.is_file())?
                        .len();
                    Some(format!("{{\"name\": \"{name}\", \"bytes\": {len}}}"))
                })
                .collect()
        })
        .unwrap_or_default();
    s.push_str(&format!("  \"log_files\": [{}],\n", files.join(", ")));
    s.push_str(&format!(
        "  \"log_health\": {{\"dropped_records\": {}, \"write_failures\": {}}},\n",
        DROPPED.load(Ordering::Relaxed),
        FAILED.load(Ordering::Relaxed)
    ));
    let lines: Vec<String> = dir
        .map(|d| tail(d, TAIL_BYTES))
        .unwrap_or_default()
        .into_iter()
        .filter(|l| ours(l))
        .collect();
    s.push_str("  \"recent_log\": [");
    for (i, l) in lines.iter().enumerate() {
        s.push_str(if i == 0 { "\n" } else { ",\n" });
        s.push_str("    ");
        s.push_str(l);
    }
    s.push_str(if lines.is_empty() {
        "]\n}\n"
    } else {
        "\n  ]\n}\n"
    });
    s
}

/// Current and rotated log file names, newest first.
pub(crate) fn file_names() -> Vec<String> {
    std::iter::once(FILE.to_owned())
        .chain((1..=KEEP).map(|n| format!("{ROTATED_PREFIX}{n}.log")))
        .collect()
}

pub(crate) fn report_name() -> String {
    let stamp = format_time(SystemTime::now()).replace([':', '.'], "-");
    format!("nomder-diagnostics-{stamp}.json")
}

/// Write a report atomically into the log directory. Returns the written file name.
/// The Settings action exports a `diag_bundle` archive instead (#204).
#[cfg(test)]
pub(crate) fn export(dir: &Path, input: &ReportInput) -> io::Result<String> {
    flush();
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)?;
    let body = report(Some(dir), input);
    let name = report_name();
    let final_path = dir.join(&name);
    let tmp = dir.join(format!(".{name}.tmp"));
    let mut file = Rotating::private_options()
        .write(true)
        .create_new(true)
        .open(&tmp)?;
    let result = file
        .write_all(body.as_bytes())
        .and_then(|()| file.sync_all());
    drop(file);
    if let Err(e) = result.and_then(|()| fs::rename(&tmp, &final_path)) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(name)
}

#[cfg(test)]
pub(crate) fn captured() -> Vec<String> {
    CAPTURE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> crate::menu_tests::Fixture {
        crate::menu_tests::Fixture::new()
    }
    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }
    fn input() -> ReportInput {
        ReportInput {
            autosave: true,
            remote_images: false,
            tabs: 2,
            unavailable_tabs: 1,
            dirty_tabs: 0,
            state_slots: 1,
            state_slot_bytes: 0,
        }
    }

    #[test]
    fn records_are_structured_json_lines_with_typed_fields() {
        let line = format_record(
            Level::Warn,
            "files",
            "save_failed",
            &[
                ("reason", Value::Code("permission")),
                ("bytes", Value::Count(12)),
                ("conflict", Value::Flag(true)),
            ],
        );
        assert!(line.ends_with('\n'));
        let v = rune_json::parse(line.trim()).unwrap();
        assert_eq!(v.root().get("level").unwrap().as_str(), Some("WARN"));
        assert_eq!(v.root().get("target").unwrap().as_str(), Some("files"));
        assert_eq!(v.root().get("event").unwrap().as_str(), Some("save_failed"));
        assert_eq!(v.root().get("fields").unwrap().get("reason").unwrap().as_str(), Some("permission"));
        assert_eq!(v.root().get("fields").unwrap().get("bytes").unwrap().as_u64(), Some(12));
        assert_eq!(v.root().get("fields").unwrap().get("conflict").unwrap().as_bool(), Some(true));
        let ts = v.root().get("ts").unwrap().as_str().unwrap();
        assert_eq!(ts.len(), 24, "{ts}");
        assert!(ts.ends_with('Z') && ts.contains('T'));
        let odd = format_record(Level::Info, "a\"b", "c\\d", &[]);
        let _ = rune_json::parse(odd.trim()).unwrap();
    }

    #[test]
    fn timestamps_are_utc_rfc3339() {
        assert_eq!(format_time(UNIX_EPOCH), "1970-01-01T00:00:00.000Z");
        assert_eq!(
            format_time(UNIX_EPOCH + Duration::from_millis(1_700_000_000_123)),
            "2023-11-14T22:13:20.123Z"
        );
        assert_eq!(
            format_time(UNIX_EPOCH + Duration::from_secs(951_782_400)),
            "2000-02-29T00:00:00.000Z"
        );
    }

    #[test]
    fn rotation_caps_each_file_and_bounds_total_size() {
        let f = fixture();
        let dir = f.0.join("logs");
        let cap = 1024;
        let mut log = Rotating::open(&dir, cap, KEEP).unwrap();
        let line = format_record(Level::Info, "app", "tick", &[]);
        for _ in 0..400 {
            log.write_line(&line).unwrap();
        }
        let files = names(&dir);
        assert_eq!(files.len(), KEEP + 1);
        for name in [FILE, "nomder-app.1.log", "nomder-app.2.log", "nomder-app.3.log"] {
            assert!(files.iter().any(|f| f == name), "{name}");
        }
        for name in &files {
            assert!(fs::metadata(dir.join(name)).unwrap().len() <= cap, "{name}");
        }
        assert!(fs::read_to_string(dir.join(FILE)).unwrap().ends_with(&line));
        drop(log);
        let mut log = Rotating::open(&dir, cap, KEEP).unwrap();
        log.write_line(&line).unwrap();
        assert!(fs::metadata(dir.join(FILE)).unwrap().len() <= cap);
    }

    #[test]
    fn clear_removes_only_our_log_files() {
        let f = fixture();
        let dir = f.0.join("logs");
        let mut log = Rotating::open(&dir, 200, KEEP).unwrap();
        for _ in 0..40 {
            log.write_line(&format_record(Level::Info, "app", "tick", &[]))
                .unwrap();
        }
        let note = dir.join("nomder-images-1-1.log");
        fs::write(&note, "image").unwrap();
        let report = dir.join("nomder-diagnostics-x.json");
        fs::write(&report, "{}").unwrap();
        assert!(log.clear().unwrap() >= 2);
        assert_eq!(fs::read_to_string(dir.join(FILE)).unwrap(), "");
        assert!(note.exists() && report.exists());
        assert!(!dir.join("nomder-app.1.log").exists());
        log.write_line("{}\n").unwrap();
        assert_eq!(fs::read_to_string(dir.join(FILE)).unwrap(), "{}\n");
    }

    #[test]
    fn bad_log_directory_is_contained() {
        let f = fixture();
        let not_dir = f.file("not-a-directory", "x");
        assert!(Rotating::open(&not_dir, CAP, KEEP).is_err());
        assert_eq!(fs::read_to_string(not_dir).unwrap(), "x");
        let f2 = fixture();
        let dir = f2.0.join("logs");
        fs::create_dir(&dir).unwrap();
        fs::create_dir(dir.join(FILE)).unwrap();
        assert!(Rotating::open(&dir, CAP, KEEP).is_err());
    }

    #[test]
    fn error_messages_map_to_content_free_categories() {
        assert_eq!(
            classify("/home/alice/SECRET.md: No such file or directory (os error 2)"),
            "not_found"
        );
        assert_eq!(classify("Permission denied"), "permission");
        assert_eq!(classify("The file changed on disk"), "conflict");
        assert_eq!(classify("stream did not contain valid UTF-8"), "encoding");
        assert_eq!(classify("SECRET SENTINEL TEXT"), "other");
    }

    #[test]
    fn report_contains_summary_and_bounded_tail_without_foreign_lines() {
        let f = fixture();
        let dir = f.0.join("logs");
        let mut log = Rotating::open(&dir, CAP, KEEP).unwrap();
        log.write_line(&format_record(Level::Info, "app", "startup", &[]))
            .unwrap();
        log.write_line("SENTINEL foreign line that is not ours\n").unwrap();
        log.write_line("{\"note\": \"SENTINEL_JSON\"}\n").unwrap();
        drop(log);
        let text = report(Some(&dir), &input());
        let v = rune_json::parse(&text).unwrap();
        assert_eq!(v.root().get("schema").unwrap().as_str(), Some("nomder-diagnostics/1"));
        assert_eq!(v.root().get("app").unwrap().get("version").unwrap().as_str(), Some(env!("CARGO_PKG_VERSION")));
        assert_eq!(v.root().get("app").unwrap().get("build_version").unwrap().as_str(), Some(BUILD_VERSION));
        assert_eq!(v.root().get("platform").unwrap().get("os").unwrap().as_str(), Some(std::env::consts::OS));
        assert_eq!(v.root().get("settings").unwrap().get("autosave").unwrap().as_bool(), Some(true));
        assert_eq!(v.root().get("settings").unwrap().get("remote_images").unwrap().as_bool(), Some(false));
        assert_eq!(v.root().get("session").unwrap().get("unavailable_tabs").unwrap().as_u64(), Some(1));
        assert_eq!(v.root().get("recent_log").unwrap().len(), 1);
        assert_eq!(v.root().get("recent_log").unwrap().index(0).unwrap().get("event").unwrap().as_str(), Some("startup"));
        assert!(!text.contains("SENTINEL"));
        assert!(!text.contains(f.0.to_string_lossy().as_ref()));
    }

    #[test]
    fn tail_is_bounded_and_spans_rotated_files() {
        let f = fixture();
        let dir = f.0.join("logs");
        let mut log = Rotating::open(&dir, 2048, KEEP).unwrap();
        for i in 0..300u64 {
            log.write_line(&format_record(
                Level::Info,
                "app",
                "tick",
                &[("i", Value::Count(i))],
            ))
            .unwrap();
        }
        drop(log);
        let all = tail(&dir, u64::MAX);
        assert!(all.iter().any(|l| l.contains("\"i\":299")));
        assert!(all.len() > 30);
        let small = tail(&dir, 1024);
        let bytes: usize = small.iter().map(|l| l.len() + 1).sum();
        assert!(bytes <= 1024);
        assert!(small.last().unwrap().contains("\"i\":299"));
    }

    #[test]
    fn export_writes_valid_report_and_reports_failures() {
        let f = fixture();
        let dir = f.0.join("logs");
        let name = export(&dir, &input()).unwrap();
        assert!(name.starts_with("nomder-diagnostics-") && name.ends_with(".json"));
        let text = fs::read_to_string(dir.join(&name)).unwrap();
        let v = rune_json::parse(&text).unwrap();
        assert_eq!(v.root().get("schema").unwrap().as_str(), Some("nomder-diagnostics/1"));
        assert!(!names(&dir).iter().any(|n| n.ends_with(".tmp")));
        let blocker = f.file("blocker", "x");
        assert!(export(&blocker.join("logs"), &input()).is_err());
        assert_eq!(fs::read_to_string(blocker).unwrap(), "x");
    }
}
