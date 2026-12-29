//! Differential tests: the window/indexed Find and the borrowed page scan must
//! give exactly the answers of the previous byte-KMP Find and page planner,
//! which are kept here verbatim (over in-memory bytes) as the oracle (#222).
use super::*;
use crate::{disk_pages::Page, find_options::FindOptions, paging::{PAGE_BYTES, next_fence}};
use std::sync::atomic::AtomicBool;

const OPTIONS: [FindOptions; 4] = [
    FindOptions { match_case: false, whole_word: false },
    FindOptions { match_case: true, whole_word: false },
    FindOptions { match_case: false, whole_word: true },
    FindOptions { match_case: true, whole_word: true },
];

/// The previous Scan::next_page planner, over the whole file in memory.
fn legacy_pages(bytes: &[u8], start: usize) -> Vec<(Page, String)> {
    let (mut offset, mut fence, mut line_boundary, mut after_paragraph) = (start, None, true, true);
    let mut out = Vec::new();
    while offset < bytes.len() {
        let desired = (bytes.len() - offset).min(PAGE_BYTES + 1);
        let data = &bytes[offset..offset + desired];
        let slice = &data[..desired.min(PAGE_BYTES)];
        let valid = match std::str::from_utf8(slice) {
            Ok(s) => s,
            Err(e) if e.error_len().is_none() && desired > PAGE_BYTES => std::str::from_utf8(&slice[..e.valid_up_to()]).unwrap(),
            Err(_) => panic!("fixture must be valid UTF-8"),
        };
        let at_eof = offset + valid.len() == bytes.len();
        let hard = if valid.as_bytes().last() == Some(&b'\r') && data.get(valid.len()) == Some(&b'\n') {
            valid.len() - 1
        } else { valid.len() };
        let tail = &valid.as_bytes()[hard / 2..hard];
        let paragraph_end = tail.windows(2).rposition(|p| p == b"\n\n")
            .map(|i| hard / 2 + i + 2)
            .max(tail.windows(3).rposition(|p| p == b"\n\r\n").map(|i| hard / 2 + i + 3));
        let end = if at_eof { hard } else {
            paragraph_end.or_else(|| tail.iter().rposition(|&c| c == b'\n').map(|i| hard / 2 + i + 1)).unwrap_or(hard)
        };
        let text = &valid[..end];
        let line_end = at_eof || text.ends_with('\n');
        let was_in_fence = fence.is_some();
        for (i, line) in text.split_inclusive('\n').enumerate() {
            if i == 0 && !line_boundary { continue; }
            fence = next_fence(fence, line);
        }
        let paragraph = at_eof || paragraph_end == Some(end);
        let page = Page { start: offset as u64, end: (offset + end) as u64,
            literal: !after_paragraph || !paragraph || was_in_fence || fence.is_some() };
        line_boundary = line_end;
        after_paragraph = paragraph;
        offset += end;
        out.push((page, text.to_owned()));
    }
    out
}

/// The previous byte-KMP find_with_options, over the same pages.
fn legacy_find(bytes: &[u8], start: usize, pages: &[(Page, String)], query: &str, anchor: Option<u64>,
    forward: bool, options: FindOptions) -> Option<(usize, u64)> {
    if query.is_empty() { return None; }
    let char_before = |at: u64| -> Option<char> {
        if at as usize <= start { return None; }
        let from = (at as usize).saturating_sub(4).max(start);
        decode_before(&bytes[from..at as usize])
    };
    let char_at = |at: u64| -> Option<char> {
        if at as usize >= bytes.len() { return None; }
        decode_at(&bytes[at as usize..(at as usize + 4).min(bytes.len())])
    };
    let needle = if options.match_case { query.as_bytes().to_vec() } else { query.as_bytes().to_ascii_lowercase() };
    let mut prefix = vec![0; needle.len()];
    let mut k = 0;
    for i in 1..needle.len() {
        while k > 0 && needle[k] != needle[i] { k = prefix[k - 1]; }
        if needle[k] == needle[i] { k += 1; }
        prefix[i] = k;
    }
    let (mut matched, mut first, mut last, mut suitable) = (0, None, None, None);
    let mut ranges = std::collections::VecDeque::new();
    for (n, (page, text)) in pages.iter().enumerate() {
        ranges.push_back((n, *page));
        while ranges.front().is_some_and(|(_, p): &(usize, Page)| p.end.saturating_add(needle.len() as u64) <= page.start) {
            ranges.pop_front();
        }
        for (i, raw) in text.bytes().enumerate() {
            let b = if options.match_case { raw } else { raw.to_ascii_lowercase() };
            while matched > 0 && b != needle[matched] { matched = prefix[matched - 1]; }
            if b == needle[matched] { matched += 1; }
            if matched == needle.len() {
                let pos = page.start + i as u64 + 1 - needle.len() as u64;
                let owner = ranges.iter().find(|(_, p)| p.start <= pos && pos < p.end).map(|&(idx, _)| idx);
                let mut accepted = owner.is_some();
                if accepted && options.whole_word {
                    accepted = crate::find_options::whole_word_bounded(query, char_before(pos), char_at(pos + needle.len() as u64));
                }
                if accepted {
                    let hit = (owner.unwrap_or(0), pos);
                    if forward && anchor.is_none_or(|a| pos > a) { return Some(hit); }
                    first.get_or_insert(hit);
                    last = Some(hit);
                    if !forward && anchor.is_none_or(|a| pos < a) { suitable = Some(hit); }
                }
                matched = prefix[matched - 1];
            }
        }
    }
    if forward { first } else { suitable.or(last) }
}

struct Temp(std::path::PathBuf);
impl Temp {
    fn new(name: &str, bytes: &[u8]) -> Self {
        let path = std::env::temp_dir().join(format!("nomder-disk-find-{}-{name}", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) { let _ = std::fs::remove_file(&self.0); }
}

/// Deterministic Markdown-ish fixture mixing CRLF/LF, fences, CJK, case
/// variants, overlapping runs and long unbroken lines (hard page splits).
fn fixture(seed: u64, len: usize, bom: bool) -> Vec<u8> {
    const PIECES: &[&str] = &[
        "Hello World ", "普通 content. ", "\r\n", "\n", "\n\n", "\r\n\r\n", "\x60\x60\x60rust\n", "   ~~~~\r\n",
        "    \x60\x60\x60\n", "\x60inline\x60 ", "needle ", "NEEDLE", "Needle_x ", "aaaa", "é", "Straße ", "# Heading\n\n",
        "cat catalog cat_ Cat. ", "\x60\x60\x60\r\n", "~~~\n", "> quote\r\n", "- item\n",
    ];
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut next = || { state ^= state << 13; state ^= state >> 7; state ^= state << 17; state };
    let mut out = if bom { vec![0xef, 0xbb, 0xbf] } else { Vec::new() };
    while out.len() < len {
        let r = next();
        if r % 97 == 0 {
            // A long line with no newline, mostly 3-byte characters.
            for _ in 0..(12_000 + (r >> 8) % 30_000) { out.extend_from_slice("普".as_bytes()); }
            out.extend_from_slice(b"needle");
        } else if r % 89 == 0 {
            for _ in 0..(1_000 + (r >> 8) % 4_000) { out.extend_from_slice(b"line\r\n"); }
        } else {
            out.extend_from_slice(PIECES[(r >> 16) as usize % PIECES.len()].as_bytes());
        }
    }
    out
}

fn scan_pages(source: &Source) -> Vec<(Page, String)> {
    let mut scan = source.scan().unwrap();
    let mut out = Vec::new();
    while let Some((page, text)) = scan.next_page_ref().unwrap() { out.push((page, text.to_owned())); }
    out
}

fn same_page(a: &Page, b: &Page) -> bool { a.start == b.start && a.end == b.end && a.literal == b.literal }

/// Returns the number of pages, so callers can assert boundaries were crossed.
fn check_file(name: &str, bytes: &[u8], extra_queries: &[String]) -> usize {
    let file = Temp::new(name, bytes);
    let source = Source::open(&file.0).unwrap();
    let start = source.content_start() as usize;
    let legacy = legacy_pages(bytes, start);
    let pages = scan_pages(&source);
    assert_eq!(pages.len(), legacy.len(), "{name}: page count");
    for (i, (a, b)) in pages.iter().zip(&legacy).enumerate() {
        assert!(same_page(&a.0, &b.0) && a.1 == b.1, "{name}: page {i} differs: {:?} vs {:?}", a.0, b.0);
    }
    let index: Vec<Page> = pages.iter().map(|(p, _)| *p).collect();
    let mut queries: Vec<String> = ["needle", "NEEDLE", "aaa", "通 c", "\r\n\r\n", "d\r\nH", "é", "ß", "cat", "普普",
        "line\r\nline", "absent-token"]
        .iter().map(|s| s.to_string()).collect();
    queries.extend_from_slice(extra_queries);
    // Queries cut across real page boundaries, short and long.
    for page in index.iter().take(3).skip(1) {
        for (back, ahead) in [(1, 1), (40, 60), (2_000, 3_000)] {
            let (s, e) = ((page.start as usize).saturating_sub(back).max(start), (page.start as usize + ahead).min(bytes.len()));
            let continuation = |i: usize| bytes.get(i).is_some_and(|b| b & 0b1100_0000 == 0b1000_0000);
            let (mut s, mut e) = (s, e);
            while continuation(s) { s -= 1; }
            while continuation(e) { e += 1; }
            queries.push(String::from_utf8(bytes[s..e].to_vec()).unwrap());
        }
    }
    let stop = AtomicBool::new(false);
    for query in &queries {
        for options in OPTIONS {
            // No anchor, past the end, on a hit (overlap/next), and a page start.
            let mut anchors = vec![None, Some(bytes.len() as u64)];
            anchors.extend(legacy_find(bytes, start, &legacy, query, None, true, options).map(|hit| Some(hit.1)));
            anchors.extend(index.get(1).map(|p| Some(p.start)));
            for anchor in anchors {
                for forward in [true, false] {
                    let want = legacy_find(bytes, start, &legacy, query, anchor, forward, options);
                    let got = source.find_with_options(query, anchor, forward, &stop, options).unwrap();
                    let indexed = source.find_indexed(&index, query, anchor, forward, &stop, options).unwrap();
                    assert_eq!(got, want, "{name}: scan {query:?} {anchor:?} forward={forward} {options:?}");
                    assert_eq!(indexed, want, "{name}: indexed {query:?} {anchor:?} forward={forward} {options:?}");
                }
            }
        }
    }
    index.len()
}

/// Fast default: a few pages of the mixed fixture (CRLF, fences, CJK, case
/// variants, hard splits inside long lines), with queries cut across real
/// page boundaries, every option, anchor and direction.
#[test]
fn window_and_indexed_find_match_the_previous_kmp_find_exactly() {
    for (seed, len, bom) in [(1, 70_000, false), (2, 40_000, true)] {
        let pages = check_file(&format!("seed{seed}"), &fixture(seed, len, bom), &[]);
        assert!(pages >= 3, "seed{seed}: fixture must cross page boundaries ({pages} pages)");
    }
}

/// The same differential check over larger fixtures. Slow in a debug build;
/// run manually with `cargo test -p nomder-core --release --lib -- --ignored heavy_`.
#[test]
#[ignore = "heavy differential run; minutes in a debug build"]
fn heavy_window_and_indexed_find_match_the_previous_kmp_find_exactly() {
    for (seed, len, bom) in [(1, 150_000, false), (2, 110_000, true), (3, 400_000, false)] {
        check_file(&format!("heavy-seed{seed}"), &fixture(seed, len, bom), &[]);
    }
}

#[test]
fn small_files_crlf_and_boundary_offsets() {
    check_file("tiny", b"a", &[]);
    check_file("crlf", b"needle\r\nNeedle\r\n\r\nneedle", &[]);
    check_file("bom", "\u{feff}needle é needle".as_bytes(), &["\u{feff}".into()]);
    check_file("overlap", b"aaaaaaaaaa", &["aaaaa".into()]);
    // Periodic queries: overlapping candidates are chained by the query period.
    check_file("periodic", b"abababababcababababXabaabaabaab", &["abab".into(), "ababc".into(), "aba".into(),
        "abaabaab".into(), "baba".into()]);
    // A word broken only by a page boundary is still one word.
    let mut text = "x ".repeat(PAGE_BYTES / 2 - 3).into_bytes();
    text.extend_from_slice(b"\n\ncatalog cat ");
    check_file("word-boundary", &text, &[]);
}

#[test]
fn page_borrowing_scan_reports_external_changes() {
    let bytes = fixture(7, 3 * READ_PROBE, false);
    // Truncated while scanning.
    let file = Temp::new("shrink", &bytes);
    let source = Source::open(&file.0).unwrap();
    let mut scan = source.scan().unwrap();
    scan.next_page_ref().unwrap();
    std::fs::OpenOptions::new().write(true).open(&file.0).unwrap().set_len(1_000).unwrap();
    let mut result = Ok(());
    while result.is_ok() {
        result = scan.next_page_ref().map(|page| assert!(page.is_some(), "a changed file never ends cleanly"));
    }
    assert!(result.unwrap_err().contains("changed"));
    // Grown while scanning: the opening length is never read past.
    let file = Temp::new("grow", &bytes);
    let source = Source::open(&file.0).unwrap();
    let mut scan = source.scan().unwrap();
    scan.next_page_ref().unwrap();
    std::fs::OpenOptions::new().append(true).open(&file.0).unwrap().write_all(b"needle").unwrap();
    let mut end = None;
    while end.is_none() {
        match scan.next_page_ref() {
            Ok(Some((page, _))) => assert!(page.end <= bytes.len() as u64),
            Ok(None) => panic!("a grown file must not end cleanly"),
            Err(error) => end = Some(error),
        }
    }
    assert!(end.unwrap().contains("changed"));
}

const READ_PROBE: usize = 600 * 1024;
use std::io::Write;

#[test]
fn find_never_answers_for_a_changed_file_and_honours_cancel() {
    let bytes = fixture(9, 200_000, false);
    let file = Temp::new("changed", &bytes);
    let source = Source::open(&file.0).unwrap();
    let index: Vec<Page> = scan_pages(&source).iter().map(|(p, _)| *p).collect();
    let stop = AtomicBool::new(false);
    let options = FindOptions::default();
    assert!(source.find_indexed(&index, "needle", None, true, &stop, options).unwrap().is_some());
    let mut changed = bytes.clone();
    changed[10] = b'#';
    changed.extend_from_slice(b"x");
    std::fs::write(&file.0, &changed).unwrap();
    for forward in [true, false] {
        assert!(source.find_with_options("needle", None, forward, &stop, options).is_err());
        assert!(source.find_indexed(&index, "needle", None, forward, &stop, options).is_err());
    }
    let cancelled = AtomicBool::new(true);
    let file = Temp::new("cancel", &bytes);
    let source = Source::open(&file.0).unwrap();
    assert_eq!(source.find_with_options("needle", None, true, &cancelled, options).unwrap(), None);
    assert_eq!(source.find_indexed(&index, "needle", None, true, &cancelled, options).unwrap(), None);
}

#[test]
fn indexed_find_falls_back_when_the_index_does_not_tile_the_file() {
    let bytes = fixture(11, 150_000, false);
    let file = Temp::new("partial", &bytes);
    let source = Source::open(&file.0).unwrap();
    let index: Vec<Page> = scan_pages(&source).iter().map(|(p, _)| *p).collect();
    let stop = AtomicBool::new(false);
    for query in ["needle", "普通", "absent-token"] {
        for forward in [true, false] {
            let want = source.find_with_options(query, None, forward, &stop, FindOptions::default()).unwrap();
            for partial in [&index[..1], &index[1..], &[][..]] {
                assert_eq!(source.find_indexed(partial, query, None, forward, &stop, FindOptions::default()).unwrap(), want);
            }
        }
    }
    let long = "x".repeat(PAGE_BYTES + 1);
    assert!(source.find_indexed(&index, &long, None, true, &stop, FindOptions::default()).is_err());
    assert!(source.find_with_options(&long, None, true, &stop, FindOptions::default()).is_err());
    assert_eq!(source.find_indexed(&index, "", None, true, &stop, FindOptions::default()).unwrap(), None);
}
