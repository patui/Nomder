//! Bounded, redacted diagnostic archive export (#204).
//!
//! Packs the content-free diagnostics report, the current and rotated structured log files and
//! the last crash summary into one stored `.zip` next to the logs. Every log record is re-parsed
//! and rebuilt from an allowlist (timestamp, level, short static codes and typed numbers or
//! flags); anything else is dropped or replaced with `[redacted]`. Every entry then passes the
//! pattern scrubber in [`redact`], so a hand-edited, foreign or corrupted log file cannot carry
//! document text, paths, URLs, the account name or credentials into the archive. Nothing is
//! uploaded, the export runs off the UI thread ([`job`]), the archive is written atomically and
//! an existing file is never replaced.
pub(crate) mod crash;
pub(crate) mod job;
pub(crate) mod redact;
pub(crate) mod zip;

use crate::app_log::{self, ReportInput};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
    time::Instant,
};

pub(crate) const SCHEMA: &str = "nomder-diagnostic-bundle/1";
/// Hard cap of a finished archive.
pub(crate) const MAX_BYTES: usize = 3 * 1024 * 1024;
/// Newest bytes read from one log file: the rotation cap, so a file that grew past it is cut.
pub(crate) const PER_LOG_BYTES: u64 = app_log::CAP;
/// Longest record kept; `app_log` never writes lines this long.
const MAX_LINE: usize = 4096;
/// Longest string value kept in a record.
const MAX_CODE: usize = 64;
/// Room kept for the manifest written last.
const MANIFEST_RESERVE: usize = 8 * 1024;
const REDACTED: &str = "[redacted]";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Stats {
    pub bytes: usize,
    pub entries: usize,
    pub kept_lines: u64,
    pub dropped_lines: u64,
    pub redactions: u64,
    pub truncated_files: u64,
    pub omitted_files: u64,
    pub crash_summary: bool,
}

#[derive(Debug)]
pub(crate) struct Outcome {
    pub name: String,
    pub stats: Stats,
    pub duration_ms: u64,
}

pub(super) fn private_options() -> OpenOptions {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
}

fn json_str(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Short static code such as an event name, reason or character class (`delim:#`): printable
/// ASCII without spaces, quotes, `@` or path separators.
pub(crate) fn is_code(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_CODE
        && s.bytes().all(|b| b.is_ascii_graphic() && !matches!(b, b'/' | b'\\' | b'"' | b'\'' | b'`' | b'@'))
}

fn is_key(s: &str) -> bool {
    !s.is_empty() && s.len() <= 40 && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn is_timestamp(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 24
        && b.iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            10 => *c == b'T',
            13 | 16 => *c == b':',
            19 => *c == b'.',
            23 => *c == b'Z',
            _ => c.is_ascii_digit(),
        })
}

/// A code that passed the allowlist and the scrubber, or `[redacted]`.
fn code(value: &str, red: &redact::Redactor, stats: &mut Stats) -> String {
    if is_code(value) && red.classify(value).is_none() {
        value.to_owned()
    } else {
        stats.redactions += 1;
        REDACTED.to_owned()
    }
}

/// Rebuild one log record from the allowlisted schema, or drop it.
pub(crate) fn sanitize_record(line: &str, red: &redact::Redactor, stats: &mut Stats) -> Option<String> {
    let rebuilt = rebuild(line, red, stats);
    if rebuilt.is_some() {
        stats.kept_lines += 1;
    } else {
        stats.dropped_lines += 1;
    }
    rebuilt
}

fn rebuild(line: &str, red: &redact::Redactor, stats: &mut Stats) -> Option<String> {
    if line.len() > MAX_LINE {
        return None;
    }
    let doc = rune::rune_json::parse(line).ok()?;
    let root = doc.root();
    let ts = root.get("ts")?.as_str().filter(|t| is_timestamp(t))?;
    let level = root.get("level")?.as_str().filter(|l| matches!(*l, "INFO" | "WARN" | "ERROR"))?;
    let target = root.get("target")?.as_str()?;
    let event = root.get("event")?.as_str()?;
    let mut out = String::with_capacity(line.len());
    out.push_str("{\"ts\":");
    json_str(&mut out, ts);
    out.push_str(",\"level\":");
    json_str(&mut out, level);
    out.push_str(",\"target\":");
    json_str(&mut out, &code(target, red, stats));
    out.push_str(",\"event\":");
    json_str(&mut out, &code(event, red, stats));
    if let Some(fields) = root.get("fields") {
        let iter = fields.iter_object()?;
        out.push_str(",\"fields\":{");
        let mut first = true;
        for (key, value) in iter {
            if !is_key(key) || red.classify(key).is_some() {
                stats.redactions += 1;
                continue;
            }
            if !first {
                out.push(',');
            }
            first = false;
            json_str(&mut out, key);
            out.push(':');
            if let Some(b) = value.as_bool() {
                out.push_str(if b { "true" } else { "false" });
            } else if let Some(n) = value.as_u64() {
                out.push_str(&n.to_string());
            } else if let Some(n) = value.as_i64() {
                out.push_str(&n.to_string());
            } else if let Some(s) = value.as_str() {
                json_str(&mut out, &code(s, red, stats));
            } else {
                stats.redactions += 1;
                json_str(&mut out, REDACTED);
            }
        }
        out.push('}');
    }
    out.push('}');
    Some(out)
}

/// Read at most `limit` newest bytes of a regular file (symlinks are not followed).
/// Returns the bytes and whether the file was longer.
fn read_tail(path: &Path, limit: u64) -> Option<(Vec<u8>, bool)> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let truncated = len > limit;
    if truncated {
        file.seek(SeekFrom::Start(len - limit)).ok()?;
    }
    let mut bytes = Vec::with_capacity(len.min(limit) as usize);
    file.take(limit).read_to_end(&mut bytes).ok()?;
    Some((bytes, truncated))
}

/// Sanitize one log file's bytes into whole, allowlisted records.
fn sanitize_log(bytes: &[u8], truncated: bool, red: &redact::Redactor, stats: &mut Stats) -> String {
    let mut slice = bytes;
    if truncated {
        // The cut start is a partial record.
        match slice.iter().position(|&b| b == b'\n') {
            Some(i) => slice = &slice[i + 1..],
            None => slice = &[],
        }
    }
    let complete = slice.ends_with(b"\n");
    let text = String::from_utf8_lossy(slice);
    let mut lines: Vec<&str> = text.split('\n').collect();
    // The last piece is empty for a complete file, or a partially written record.
    if let Some(last) = lines.pop()
        && !complete
        && !last.is_empty()
    {
        stats.dropped_lines += 1;
    }
    let mut out = String::with_capacity(slice.len());
    for line in lines {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        if let Some(record) = sanitize_record(line, red, stats) {
            out.push_str(&record);
            out.push('\n');
        }
    }
    out
}

/// Validate a crash summary and rebuild it from its allowlisted fields.
fn sanitize_crash(text: &str, red: &redact::Redactor, stats: &mut Stats) -> Option<String> {
    let doc = rune::rune_json::parse(text.trim()).ok()?;
    let root = doc.root();
    if root.get("schema")?.as_str()? != crash::SCHEMA {
        return None;
    }
    let mut out = String::from("{\"schema\":");
    json_str(&mut out, crash::SCHEMA);
    out.push_str(",\"ts\":");
    json_str(&mut out, root.get("ts")?.as_str().filter(|t| is_timestamp(t))?);
    for key in ["build_version", "os", "arch"] {
        out.push_str(&format!(",\"{key}\":"));
        let value = root.get(key).and_then(|v| v.as_str()).unwrap_or("");
        json_str(&mut out, &code(value, red, stats));
    }
    out.push_str(",\"file\":");
    let file = root.get("file").and_then(|v| v.as_str()).map(crash::file_label).unwrap_or_else(|| "other".into());
    json_str(&mut out, &code(&file, red, stats));
    out.push_str(&format!(
        ",\"line\":{},\"main_thread\":{}}}\n",
        root.get("line").and_then(|v| v.as_u64()).unwrap_or(0),
        root.get("main_thread").and_then(|v| v.as_bool()).unwrap_or(false)
    ));
    Some(out)
}

/// Build the archive bytes from a log folder (or none) and the session summary.
pub(crate) fn build(dir: Option<&Path>, input: &ReportInput, red: &redact::Redactor) -> (Vec<u8>, Stats) {
    let mut stats = Stats::default();
    let mut zip = zip::ZipWriter::new();
    let mut listed: Vec<(String, usize)> = Vec::new();
    let mut add = |zip: &mut zip::ZipWriter, stats: &mut Stats, name: &str, text: &str| -> bool {
        let (text, n) = red.scrub(text);
        if zip.projected(name, text.len()) + MANIFEST_RESERVE > MAX_BYTES {
            stats.omitted_files += 1;
            return false;
        }
        stats.redactions += n;
        zip.add(name, text.as_bytes());
        listed.push((name.to_owned(), text.len()));
        true
    };
    // The report's summary fields only; log records are exported per file below.
    add(&mut zip, &mut stats, "report.json", &app_log::report(None, input));
    if let Some(dir) = dir {
        if let Some((bytes, _)) = read_tail(&dir.join(crash::FILE), crash::MAX_BYTES)
            && let Some(summary) = sanitize_crash(&String::from_utf8_lossy(&bytes), red, &mut stats)
        {
            stats.crash_summary = add(&mut zip, &mut stats, "crash.json", &summary);
        }
        // Newest first, so the cap drops the oldest rotation.
        for name in app_log::file_names() {
            let Some((bytes, truncated)) = read_tail(&dir.join(&name), PER_LOG_BYTES) else {
                continue;
            };
            if truncated {
                stats.truncated_files += 1;
            }
            let text = sanitize_log(&bytes, truncated, red, &mut stats);
            add(&mut zip, &mut stats, &format!("logs/{name}"), &text);
        }
    }
    drop(add);
    stats.entries = listed.len() + 1;
    let mut manifest = String::from("{\n  \"schema\": ");
    json_str(&mut manifest, SCHEMA);
    manifest.push_str(&format!(
        ",\n  \"caps\": {{\"archive_bytes\": {MAX_BYTES}, \"log_file_bytes\": {PER_LOG_BYTES}, \"record_bytes\": {MAX_LINE}}},\n"
    ));
    manifest.push_str(&format!(
        "  \"records\": {{\"kept\": {}, \"dropped\": {}, \"redactions\": {}}},\n  \"files\": {{\"truncated\": {}, \"omitted_for_size\": {}}},\n  \"crash_summary\": {},\n  \"entries\": [",
        stats.kept_lines, stats.dropped_lines, stats.redactions, stats.truncated_files, stats.omitted_files, stats.crash_summary
    ));
    for (i, (name, bytes)) in listed.iter().enumerate() {
        manifest.push_str(if i == 0 { "\n    " } else { ",\n    " });
        manifest.push_str("{\"name\": ");
        json_str(&mut manifest, name);
        manifest.push_str(&format!(", \"bytes\": {bytes}}}"));
    }
    manifest.push_str("\n  ]\n}\n");
    zip.add("manifest.json", manifest.as_bytes());
    let bytes = zip.finish();
    stats.bytes = bytes.len();
    (bytes, stats)
}

pub(crate) fn bundle_name() -> String {
    app_log::report_name().replace(".json", ".zip")
}

/// Write `bytes` as a new file in `dir` through a private temporary file. Never replaces an
/// existing file: a taken name gets a numeric suffix.
pub(crate) fn write_new(
    dir: &Path,
    name: &str,
    bytes: &[u8],
    write: impl FnOnce(&mut File, &[u8]) -> io::Result<()>,
) -> io::Result<String> {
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
    let stem = name.trim_end_matches(".zip");
    let final_name = (0..100)
        .map(|n| if n == 0 { name.to_owned() } else { format!("{stem}-{n}.zip") })
        .find(|candidate| fs::symlink_metadata(dir.join(candidate)).is_err())
        .ok_or(io::ErrorKind::AlreadyExists)?;
    let tmp = dir.join(format!(".{final_name}.tmp"));
    let mut file = private_options().write(true).create_new(true).open(&tmp)?;
    let result = write(&mut file, bytes).and_then(|()| file.sync_all());
    drop(file);
    let result = result.and_then(|()| {
        if fs::symlink_metadata(dir.join(&final_name)).is_ok() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        fs::rename(&tmp, dir.join(&final_name))
    });
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(final_name)
}

/// Export a bundle into the log folder `dir`.
pub(crate) fn export(dir: &Path, input: &ReportInput, red: &redact::Redactor) -> io::Result<Outcome> {
    let started = Instant::now();
    app_log::flush();
    let (bytes, stats) = build(Some(dir), input, red);
    let name = write_new(dir, &bundle_name(), &bytes, |f, b| f.write_all(b))?;
    Ok(Outcome { name, stats, duration_ms: started.elapsed().as_millis() as u64 })
}
