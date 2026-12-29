//! Bounded, redacted diagnostics for the disk-backed large-file reader (#222).
//!
//! Records only a coarse size tier, page counts, elapsed milliseconds, flags and a
//! classified failure reason. Never document text, queries, names or paths.
use crate::app_log::{Level, Value as V, classify, log};
use nomder_core::{disk_pages::{Page, Source}, find_options::FindOptions};
use std::{sync::atomic::AtomicBool, time::Instant};

const MIB: u64 = 1024 * 1024;

/// Coarse size bucket; the exact length is never logged.
pub(super) fn size_tier(len: u64) -> &'static str {
    match len {
        l if l <= 64 * MIB => "le_64m",
        l if l <= 128 * MIB => "le_128m",
        l if l <= 256 * MIB => "le_256m",
        l if l <= 512 * MIB => "le_512m",
        _ => "le_1g",
    }
}

fn elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

fn outcome<T>(result: &Result<T, String>, cancelled: bool) -> (&'static str, Option<&'static str>) {
    match result {
        _ if cancelled => ("cancelled", None),
        Ok(_) => ("complete", None),
        Err(error) => ("failed", Some(classify(error))),
    }
}

/// One record per background page-index scan (complete, failed or cancelled).
pub(super) fn index_finished(len: u64, started: Instant, pages: usize, result: &Result<(), String>,
    cancelled: bool, continuous: bool) {
    let (outcome, reason) = outcome(result, cancelled);
    let mut fields = vec![
        ("size_tier", V::Code(size_tier(len))),
        ("outcome", V::Code(outcome)),
        ("pages", V::Count(pages as u64)),
        ("elapsed_ms", V::Count(elapsed_ms(started))),
        ("continuous", V::Flag(continuous)),
    ];
    if let Some(reason) = reason { fields.push(("reason", V::Code(reason))); }
    log(if reason.is_some() { Level::Warn } else { Level::Info }, "large_file", "index_finished", &fields);
}

/// Run one original-source Find on the find lane and record its latency. With
/// a complete page index the indexed scan is used (same answers, #222).
pub(super) fn timed_find(source: &Source, index: Option<&[Page]>, query: &str, anchor: Option<u64>, forward: bool,
    cancelled: &AtomicBool, options: FindOptions) -> Result<Option<(usize, u64)>, String> {
    let started = Instant::now();
    let result = match index {
        Some(pages) => source.find_indexed(pages, query, anchor, forward, cancelled, options),
        None => source.find_with_options(query, anchor, forward, cancelled, options),
    };
    let stopped = cancelled.load(std::sync::atomic::Ordering::Relaxed);
    let (status, reason) = outcome(&result, stopped);
    let status = match &result { Ok(None) if status == "complete" => "miss", Ok(Some(_)) if status == "complete" => "hit", _ => status };
    let mut fields = vec![
        ("size_tier", V::Code(size_tier(source.len()))),
        ("outcome", V::Code(status)),
        ("elapsed_ms", V::Count(elapsed_ms(started))),
        ("forward", V::Flag(forward)),
        ("anchored", V::Flag(anchor.is_some())),
        ("match_case", V::Flag(options.match_case)),
        ("whole_word", V::Flag(options.whole_word)),
        ("indexed", V::Flag(index.is_some())),
    ];
    if let Some(reason) = reason { fields.push(("reason", V::Code(reason))); }
    log(if reason.is_some() { Level::Warn } else { Level::Info }, "large_file", "find_finished", &fields);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_tiers_are_coarse_and_cover_the_disk_limit() {
        assert_eq!(size_tier(17 * MIB), "le_64m");
        assert_eq!(size_tier(64 * MIB), "le_64m");
        assert_eq!(size_tier(64 * MIB + 1), "le_128m");
        assert_eq!(size_tier(200 * MIB), "le_256m");
        assert_eq!(size_tier(300 * MIB), "le_512m");
        assert_eq!(size_tier(nomder_core::disk_pages::MAX_DISK_BYTES), "le_1g");
    }

    #[test]
    fn outcomes_never_carry_message_text() {
        let err: Result<(), String> = Err("File changed on disk; reload before continuing.".into());
        assert_eq!(outcome(&err, false), ("failed", Some("conflict")));
        assert_eq!(outcome(&err, true), ("cancelled", None));
        assert_eq!(outcome(&Ok::<(), String>(()), false), ("complete", None));
    }

    #[test]
    fn over_limit_refusal_is_classified_as_too_large_not_permission() {
        let fixture = crate::menu_tests::Fixture::new();
        let path = fixture.file("over.md", "# over\n");
        std::fs::OpenOptions::new().write(true).open(&path).unwrap()
            .set_len(nomder_core::disk_pages::MAX_DISK_BYTES + 1).unwrap();
        let error = Source::open(&path).unwrap_err();
        assert_eq!(classify(&error), "too_large", "{error}");
        assert_eq!(classify("Permission denied (os error 13)"), "permission");
        assert_eq!(classify("Read-only file system (os error 30)"), "permission");
    }

    #[test]
    fn timed_find_returns_the_same_hit_as_the_source() {
        let fixture = crate::menu_tests::Fixture::new();
        let path = fixture.file("find.md", "# a\n\nneedle here\n");
        let source = Source::open(&path).unwrap();
        let stop = AtomicBool::new(false);
        let plain = source.find_with_options("needle", None, true, &stop, FindOptions::default()).unwrap();
        let timed = timed_find(&source, None, "needle", None, true, &stop, FindOptions::default()).unwrap();
        assert_eq!(plain, timed);
        assert!(plain.is_some());
        assert_eq!(timed_find(&source, None, "absent", None, true, &stop, FindOptions::default()).unwrap(), None);
        let mut scan = source.scan().unwrap();
        let mut pages = Vec::new();
        while let Some((page, _)) = scan.next_page_ref().unwrap() { pages.push(page); }
        assert_eq!(timed_find(&source, Some(&pages), "needle", None, true, &stop, FindOptions::default()).unwrap(), plain);
    }
}
