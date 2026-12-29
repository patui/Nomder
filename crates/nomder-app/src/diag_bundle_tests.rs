//! Diagnostic bundle export (#204): archive format, allowlist and canary redaction, caps,
//! rotated/truncated logs, crash summary and failure handling.
use crate::{
    app_log::ReportInput,
    diag_bundle::{self, Stats, crash, redact::Redactor, zip},
};
use std::{fs, io};

const CANARIES: &[&str] = &[
    "canaryuser",
    "CANARY DOCUMENT",
    "SecretNotes",
    "example.com",
    "ghp_CANARY",
    "AKIACANARY",
    "eyJhbGciOiJIUzI1NiJ9",
    "hunter2canary",
    "canary@example",
    "Users",
    "home",
    "q=private",
    "CANARY_FOREIGN",
    "CANARY_PARTIAL",
    "CANARY_PANIC_PAYLOAD",
];

fn input() -> ReportInput {
    ReportInput { autosave: true, remote_images: false, tabs: 2, unavailable_tabs: 0, dirty_tabs: 1, state_slots: 11, state_slot_bytes: 64 }
}

fn red() -> Redactor {
    Redactor::with_names(&["canaryuser"])
}

fn record(event: &str, fields: &str) -> String {
    format!("{{\"ts\":\"2026-12-29T11:00:00.000Z\",\"level\":\"INFO\",\"target\":\"app\",\"event\":\"{event}\",\"fields\":{{{fields}}}}}\n")
}

/// Records shaped like `app_log` output but carrying synthetic secrets in every position.
fn poisoned() -> String {
    [
        record("startup", "\"tabs\":2,\"restored\":true,\"mode\":\"preview\""),
        record("open", "\"path\":\"/home/canaryuser/SecretNotes.md\""),
        record("open", "\"path\":\"C:\\\\Users\\\\canaryuser\\\\SecretNotes.md\""),
        record("fetch", "\"url\":\"https://example.com/a?q=private&token=hunter2canary\""),
        record("text", "\"doc\":\"CANARY DOCUMENT line with words\""),
        record("token", "\"auth\":\"ghp_CANARY0123456789abcdefABCDEF0123456789\",\"aws\":\"AKIACANARY0123456789\""),
        record("jwt", "\"t\":\"eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.c2lnbmF0dXJl\""),
        record("mail", "\"to\":\"canary@example.org\""),
        record("user", "\"who\":\"canaryuser\",\"nested\":{\"x\":\"SecretNotes\"},\"list\":[\"SecretNotes\"]"),
        record("canaryuser_event", "\"/home/canaryuser\":1"),
        "CANARY_FOREIGN plain text line from another program\n".into(),
        "{\"ts\":\"not a time\",\"level\":\"INFO\",\"target\":\"app\",\"event\":\"CANARY_FOREIGN\"}\n".into(),
        record("shutdown", ""),
    ]
    .concat()
}

/// Minimal reader for the stored archives this module writes; checks CRCs and the directory.
fn unzip(bytes: &[u8]) -> Vec<(String, String)> {
    let u16at = |i: usize| u16::from_le_bytes([bytes[i], bytes[i + 1]]) as usize;
    let u32at = |i: usize| u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
    let end = bytes.len() - 22;
    assert_eq!(u32at(end), 0x0605_4b50, "end of central directory");
    let count = u16at(end + 10);
    let mut at = u32at(end + 16) as usize;
    let mut out = Vec::new();
    for _ in 0..count {
        assert_eq!(u32at(at), 0x0201_4b50, "central header");
        assert_eq!(u16at(at + 10), 0, "stored");
        let crc = u32at(at + 16);
        let size = u32at(at + 20) as usize;
        let name_len = u16at(at + 28);
        let local = u32at(at + 42) as usize;
        let name = String::from_utf8(bytes[at + 46..at + 46 + name_len].to_vec()).unwrap();
        assert_eq!(u32at(local), 0x0403_4b50, "local header");
        let data_at = local + 30 + u16at(local + 26) + u16at(local + 28);
        let data = &bytes[data_at..data_at + size];
        assert_eq!(zip::crc32(data), crc, "{name} crc");
        out.push((name, String::from_utf8(data.to_vec()).unwrap()));
        at += 46 + name_len;
    }
    out
}

fn assert_clean(entries: &[(String, String)]) {
    for (name, text) in entries {
        for canary in CANARIES {
            assert!(!text.contains(canary), "{name} leaks {canary}:\n{text}");
        }
    }
}

fn logs_dir(f: &crate::menu_tests::Fixture) -> std::path::PathBuf {
    let dir = f.0.join("logs");
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn crc32_matches_the_reference_value() {
    assert_eq!(zip::crc32(b"123456789"), 0xCBF4_3926);
    assert_eq!(zip::crc32(b""), 0);
}

#[test]
fn archive_round_trips_and_lists_every_entry() {
    let mut z = zip::ZipWriter::new();
    z.add("a.txt", b"alpha");
    z.add("logs/b.log", "β\n".as_bytes());
    let projected = z.finished_len();
    let bytes = z.finish();
    assert_eq!(bytes.len(), projected);
    let entries = unzip(&bytes);
    assert_eq!(entries, vec![("a.txt".into(), "alpha".into()), ("logs/b.log".into(), "β\n".into())]);
}

#[test]
fn redactor_flags_paths_urls_emails_accounts_and_credentials() {
    let r = red();
    for word in [
        "/home/x/a.md", "C:\\Users\\x", "c:/x", "~/notes", "\\\\server\\share", "https://a.b/c", "www.a.org",
        "a@b.co", "CanaryUser", "ghp_abcdefghijklmnop", "github_pat_11ABCDEFG", "sk-proj-abcdefghij", "token=abc",
        "password:x", "AKIAABCDEFGHIJKLMNOP", "0123456789abcdef0123456789abcdef",
    ] {
        assert!(r.classify(word).is_some(), "{word}");
    }
    for word in ["startup", "2026-12-29T11:00:00.000Z", "nomder-diagnostic-bundle/1", "0.3.0+dev.98098a7", "bundle_export_ok", "INFO", "/", "x86_64"] {
        assert_eq!(r.classify(word), None, "{word}");
    }
    let (text, n) = r.scrub("Authorization: Bearer abcdefgh123 at /tmp/x/y and \"https://e.com\"");
    assert_eq!(text, "Authorization: Bearer [secret] at [path] and \"[url]\"");
    assert_eq!(n, 3);
}

#[test]
fn record_allowlist_keeps_typed_fields_and_redacts_everything_else() {
    let r = red();
    let mut stats = Stats::default();
    let kept = diag_bundle::sanitize_record(record("startup", "\"tabs\":2,\"ok\":true,\"mode\":\"preview\"").trim(), &r, &mut stats).unwrap();
    assert_eq!(kept, record("startup", "\"tabs\":2,\"ok\":true,\"mode\":\"preview\"").trim());
    let doc = diag_bundle::sanitize_record(record("text", "\"doc\":\"CANARY DOCUMENT line\"").trim(), &r, &mut stats).unwrap();
    assert!(doc.contains("\"doc\":\"[redacted]\""), "{doc}");
    assert!(diag_bundle::sanitize_record("CANARY_FOREIGN", &r, &mut stats).is_none());
    assert!(diag_bundle::sanitize_record(&"x".repeat(5000), &r, &mut stats).is_none());
    let class = diag_bundle::sanitize_record(record("editor_command", "\"next_char_class\":\"delim:#\",\"prev\":\"delim:_\"").trim(), &r, &mut stats).unwrap();
    assert!(class.contains("\"delim:#\"") && class.contains("\"delim:_\""), "{class}");
    for bad in ["a b", "a/b", "C:\\x", "x@y", "it's"] {
        assert!(!diag_bundle::is_code(bad), "{bad}");
    }
    assert_eq!((stats.kept_lines, stats.dropped_lines, stats.redactions), (3, 2, 1));
}

#[test]
fn normal_bundle_contains_report_logs_and_manifest_without_canaries() {
    let f = crate::menu_tests::Fixture::new();
    let dir = logs_dir(&f);
    fs::write(dir.join(crate::app_log::FILE), poisoned()).unwrap();
    let (bytes, stats) = diag_bundle::build(Some(&dir), &input(), &red());
    let entries = unzip(&bytes);
    let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["report.json", "logs/nomder-app.log", "manifest.json"]);
    assert_clean(&entries);
    let log = &entries[1].1;
    assert!(log.contains("\"event\":\"startup\",\"fields\":{\"tabs\":2,\"restored\":true,\"mode\":\"preview\"}"), "{log}");
    assert!(log.contains("\"event\":\"shutdown\""));
    for line in log.lines() {
        assert!(rune_json::parse(line).is_ok(), "{line}");
    }
    let report = rune_json::parse(&entries[0].1).unwrap();
    assert_eq!(report.root().get("schema").unwrap().as_str(), Some("nomder-diagnostics/1"));
    let manifest = rune_json::parse(&entries[2].1).unwrap();
    let root = manifest.root();
    assert_eq!(root.get("schema").unwrap().as_str(), Some(diag_bundle::SCHEMA));
    assert_eq!(root.get("records").unwrap().get("dropped").unwrap().as_u64(), Some(2));
    assert!(stats.redactions >= 10, "{stats:?}");
    assert_eq!(stats.entries, 3);
    assert_eq!(stats.bytes, bytes.len());
    assert!(!stats.crash_summary);
}

#[test]
fn rotated_logs_are_exported_newest_first_and_scrubbed() {
    let f = crate::menu_tests::Fixture::new();
    let dir = logs_dir(&f);
    fs::write(dir.join("nomder-app.log"), record("current", "")).unwrap();
    for n in 1..=3 {
        fs::write(dir.join(format!("nomder-app.{n}.log")), format!("{}{}", record(&format!("rotated{n}"), ""), poisoned())).unwrap();
    }
    fs::write(dir.join("nomder-app.9.log"), "CANARY_FOREIGN").unwrap();
    fs::write(dir.join("notes.txt"), "CANARY_FOREIGN").unwrap();
    let (bytes, _) = diag_bundle::build(Some(&dir), &input(), &red());
    let entries = unzip(&bytes);
    let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["report.json", "logs/nomder-app.log", "logs/nomder-app.1.log", "logs/nomder-app.2.log", "logs/nomder-app.3.log", "manifest.json"]);
    assert!(entries[2].1.contains("rotated1") && entries[4].1.contains("rotated3"));
    assert_clean(&entries);
}

#[test]
fn oversized_and_partially_written_logs_are_cut_to_whole_records_under_the_cap() {
    let f = crate::menu_tests::Fixture::new();
    let dir = logs_dir(&f);
    let mut big = String::new();
    while big.len() < 3 * crate::app_log::CAP as usize {
        big.push_str(&record("filler", "\"n\":123456789,\"mode\":\"preview\""));
        big.push_str(&poisoned());
    }
    // A crash mid-write leaves a partial record at the end.
    big.push_str("{\"ts\":\"2026-12-29T11:00:00.000Z\",\"level\":\"INFO\",\"target\":\"CANARY_PARTIAL");
    for name in crate::app_log::file_names() {
        fs::write(dir.join(name), &big).unwrap();
    }
    let (bytes, stats) = diag_bundle::build(Some(&dir), &input(), &red());
    assert!(bytes.len() <= diag_bundle::MAX_BYTES, "{}", bytes.len());
    assert_eq!(stats.truncated_files, 4, "{stats:?}");
    let entries = unzip(&bytes);
    assert_clean(&entries);
    for (name, text) in &entries {
        if name.starts_with("logs/") {
            assert!(text.len() as u64 <= diag_bundle::PER_LOG_BYTES, "{name}");
            assert!(text.contains("filler"), "{name}");
            for line in text.lines() {
                assert!(rune_json::parse(line).is_ok(), "{name}: {line}");
            }
        }
    }
    assert!(stats.kept_lines > 1000 && stats.dropped_lines > 0, "{stats:?}");
}

#[test]
fn crash_summary_is_content_free_and_validated_before_export() {
    let f = crate::menu_tests::Fixture::new();
    let dir = logs_dir(&f);
    crash::record(&dir, Some(std::panic::Location::caller()));
    let written = fs::read_to_string(dir.join(crash::FILE)).unwrap();
    assert!(written.contains("\"file\":\"diag_bundle_tests.rs\""), "{written}");
    assert!(!written.contains('/') || !written.contains("src/"), "{written}");
    assert!(!dir.join(format!(".{}.tmp", crash::FILE)).exists());
    let (bytes, stats) = diag_bundle::build(Some(&dir), &input(), &red());
    let entries = unzip(&bytes);
    let crash_entry = entries.iter().find(|(n, _)| n == "crash.json").expect("crash.json");
    assert!(crash_entry.1.contains("\"schema\":\"nomder-crash/1\"") && crash_entry.1.contains("diag_bundle_tests.rs"));
    assert!(stats.crash_summary);
    // A tampered summary keeps only allowlisted fields.
    fs::write(
        dir.join(crash::FILE),
        "{\"schema\":\"nomder-crash/1\",\"ts\":\"2026-12-29T11:00:00.000Z\",\"build_version\":\"/home/canaryuser/x\",\"os\":\"linux\",\"arch\":\"x86_64\",\"file\":\"/home/canaryuser/SecretNotes.md\",\"line\":7,\"main_thread\":true,\"message\":\"CANARY_PANIC_PAYLOAD\"}",
    )
    .unwrap();
    let entries = unzip(&diag_bundle::build(Some(&dir), &input(), &red()).0);
    assert_clean(&entries);
    let crash_entry = entries.iter().find(|(n, _)| n == "crash.json").unwrap();
    assert!(crash_entry.1.contains("\"file\":\"other\"") && crash_entry.1.contains("\"line\":7"), "{}", crash_entry.1);
    // Garbage is skipped rather than exported.
    fs::write(dir.join(crash::FILE), "CANARY_PANIC_PAYLOAD").unwrap();
    let (bytes, stats) = diag_bundle::build(Some(&dir), &input(), &red());
    assert!(!stats.crash_summary);
    assert_clean(&unzip(&bytes));
}

#[test]
fn export_writes_atomically_without_replacing_existing_files() {
    let f = crate::menu_tests::Fixture::new();
    let dir = logs_dir(&f);
    fs::write(dir.join(crate::app_log::FILE), poisoned()).unwrap();
    let first = diag_bundle::export(&dir, &input(), &red()).unwrap();
    assert!(first.name.starts_with("nomder-diagnostics-") && first.name.ends_with(".zip"), "{}", first.name);
    assert_clean(&unzip(&fs::read(dir.join(&first.name)).unwrap()));
    let taken = "taken.zip";
    fs::write(dir.join(taken), "keep me").unwrap();
    let second = diag_bundle::write_new(&dir, taken, b"new", |f, b| io::Write::write_all(f, b)).unwrap();
    assert_eq!(second, "taken-1.zip");
    assert_eq!(fs::read_to_string(dir.join(taken)).unwrap(), "keep me");
    assert!(fs::read_dir(&dir).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".tmp")));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(dir.join(&first.name)).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "bundle is private to the user");
    }
}

#[test]
fn unwritable_or_full_targets_fail_cleanly() {
    let f = crate::menu_tests::Fixture::new();
    // The log location is a regular file.
    let not_dir = f.0.join("logs");
    fs::write(&not_dir, "not a dir").unwrap();
    assert!(diag_bundle::export(&not_dir, &input(), &red()).is_err());
    assert_eq!(fs::read_to_string(&not_dir).unwrap(), "not a dir");
    // The disk fills up mid-write.
    let dir = f.0.join("full");
    let err = diag_bundle::write_new(&dir, "b.zip", b"data", |_, _| Err(io::Error::other("No space left on device"))).unwrap_err();
    assert_eq!(crate::app_log::classify(&err.to_string()), "no_space");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0, "no partial or temporary file is left");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let ro = f.0.join("ro");
        fs::create_dir(&ro).unwrap();
        fs::set_permissions(&ro, fs::Permissions::from_mode(0o500)).unwrap();
        let denied = fs::write(ro.join("probe"), b"x").is_err();
        let _ = fs::remove_file(ro.join("probe"));
        if denied {
            assert!(diag_bundle::export(&ro, &input(), &red()).is_err());
            assert_eq!(fs::read_dir(&ro).unwrap().count(), 0);
        }
        fs::set_permissions(&ro, fs::Permissions::from_mode(0o700)).unwrap();
    }
}

#[test]
fn missing_log_folder_still_exports_a_summary() {
    let (bytes, stats) = diag_bundle::build(None, &input(), &red());
    let names: Vec<String> = unzip(&bytes).into_iter().map(|(n, _)| n).collect();
    assert_eq!(names, ["report.json", "manifest.json"]);
    assert_eq!(stats.entries, 2);
}

#[test]
fn export_outcome_is_logged_as_typed_counts_without_names_or_paths() {
    let f = crate::menu_tests::Fixture::new();
    let dir = logs_dir(&f);
    let outcome = diag_bundle::export(&dir, &input(), &red()).unwrap();
    let name = outcome.name.clone();
    let notice = diag_bundle::job::finish(Ok(outcome), 5);
    assert!(notice.contains(&name));
    let notice = diag_bundle::job::finish(Err(io::Error::other("permission denied: /home/canaryuser/x")), 3);
    assert_eq!(notice, diag_bundle::job::FAILED);
    let records: Vec<String> = crate::app_log::captured()
        .into_iter()
        .filter(|r| r.contains("bundle_export_"))
        .collect();
    let ok = records.iter().rev().find(|r| r.contains("bundle_export_ok")).expect("ok record");
    for key in ["\"bytes\":", "\"redactions\":", "\"duration_ms\":", "\"crash_summary\":false"] {
        assert!(ok.contains(key), "{ok}");
    }
    let failed = records.iter().rev().find(|r| r.contains("bundle_export_failed")).expect("failed record");
    assert!(failed.contains("\"reason\":\"permission\""), "{failed}");
    for r in &records {
        assert!(!r.contains("nomder-diagnostics-") && !r.contains("canaryuser") && !r.contains(&*f.0.to_string_lossy()), "{r}");
    }
}
