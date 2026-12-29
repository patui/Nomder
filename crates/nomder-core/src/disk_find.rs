//! Original-source Find over the disk page scan (#222 Phase B).
//!
//! The page scan stays the single source of page boundaries, so a hit's page
//! index matches the background index. Each page is appended to one reused
//! search window after the last `needle - 1` bytes of the previous window, so
//! matches across page boundaries are found exactly once, in byte order, with
//! overlapping candidates still considered (as the previous KMP scan did).
//!
//! With a complete page index of the same snapshot, the page structure and
//! text validity are already known: Find then reads large raw chunks and maps
//! a hit to its page by binary search, revalidating the snapshot before any
//! answer is returned.
use crate::{disk_pages::{Page, Source}, find_options::FindOptions, paging::PAGE_BYTES};
use std::{io::{Read, Seek, SeekFrom}, sync::atomic::{AtomicBool, Ordering}};

type Result<T> = std::result::Result<T, String>;

/// Decode the character that ends at the end of bytes, if any.
pub(crate) fn decode_before(bytes: &[u8]) -> Option<char> {
    let mut i = bytes.len();
    while i > 0 && bytes[i - 1] & 0b1100_0000 == 0b1000_0000 { i -= 1; }
    if i == 0 { return None; }
    std::str::from_utf8(&bytes[i - 1..]).ok().and_then(|s| s.chars().next())
}

/// Decode the character that starts at the beginning of bytes, if any.
pub(crate) fn decode_at(bytes: &[u8]) -> Option<char> {
    (1..=bytes.len()).find_map(|n| std::str::from_utf8(&bytes[..n]).ok()).and_then(|s| s.chars().next())
}

/// Bytes per raw read when a complete page index is available.
const INDEXED_READ_BYTES: usize = 1024 * 1024;
const CHANGED: &str = "File changed on disk; reload before continuing.";

/// Smallest period of needle (KMP failure function), so that after a match at
/// i no match can start in (i, i + period).
fn period(needle: &[u8]) -> usize {
    let mut prefix = vec![0; needle.len()];
    let mut k = 0;
    for i in 1..needle.len() {
        while k > 0 && needle[k] != needle[i] { k = prefix[k - 1]; }
        if needle[k] == needle[i] { k += 1; }
        prefix[i] = k;
    }
    needle.len() - prefix.last().copied().unwrap_or(0)
}

/// Reused search window: the carried `needle - 1` tail of the previous window,
/// then the next raw bytes (ASCII-lowercased without Match Case).
struct Window<'q> {
    finder: memchr::memmem::Finder<'q>,
    needle: &'q [u8],
    period: usize,
    keep: usize,
    match_case: bool,
    bytes: Vec<u8>,
    start: u64,
}

impl<'q> Window<'q> {
    fn new(needle: &'q [u8], match_case: bool, start: u64, capacity: usize) -> Self {
        Self { finder: memchr::memmem::Finder::new(needle), needle, period: period(needle), keep: needle.len() - 1, match_case,
            bytes: Vec::with_capacity(capacity + needle.len()), start }
    }
    /// Append raw bytes that start exactly where the window ends.
    fn push(&mut self, raw: &[u8]) {
        let carried = self.bytes.len().saturating_sub(self.keep);
        self.bytes.drain(..carried);
        self.start += carried as u64;
        if self.match_case { self.bytes.extend_from_slice(raw); }
        else { self.bytes.extend(raw.iter().map(u8::to_ascii_lowercase)); }
    }
    /// Next candidate after the one at window index prev (or the first one),
    /// as (index, absolute byte). Every overlapping candidate is reported.
    ///
    /// Restarting the substring search one byte after each candidate would
    /// cost O(needle) per overlapping candidate on periodic text (a long
    /// repeated query over repeated text). Instead, the next candidate after a
    /// match at i can only start at i + period, and the overlap already matches,
    /// so only the last period bytes are compared; the search restarts after
    /// that. Total work stays linear like the previous KMP scan.
    fn next(&self, prev: Option<usize>) -> Option<(usize, u64)> {
        let from = match prev {
            None => 0,
            Some(i) => {
                let (m, p) = (self.needle.len(), self.period);
                let j = i + p;
                let tail = self.bytes.get(i + m..j + m)?;
                if tail == &self.needle[m - p..] { return Some((j, self.start + j as u64)); }
                j + 1
            }
        };
        let i = from + self.finder.find(self.bytes.get(from..)?)?;
        Some((i, self.start + i as u64))
    }
}

/// Hit bookkeeping shared by both scans; Some on the forward answer.
struct Hits { anchor: Option<u64>, forward: bool, first: Option<(usize, u64)>,
    last: Option<(usize, u64)>, suitable: Option<(usize, u64)> }

impl Hits {
    fn offer(&mut self, hit: (usize, u64)) -> Option<(usize, u64)> {
        let pos = hit.1;
        if self.forward && self.anchor.is_none_or(|a| pos > a) { return Some(hit); }
        self.first.get_or_insert(hit);
        self.last = Some(hit);
        if !self.forward && self.anchor.is_none_or(|a| pos < a) { self.suitable = Some(hit); }
        None
    }
    fn finish(self) -> Option<(usize, u64)> {
        if self.forward { self.first } else { self.suitable.or(self.last) }
    }
}

fn needle(query: &str, options: FindOptions) -> Result<Option<Vec<u8>>> {
    if query.is_empty() { return Ok(None); }
    if query.len() > PAGE_BYTES { return Err("Search query is longer than one page".into()); }
    Ok(Some(if options.match_case { query.as_bytes().to_vec() } else { query.as_bytes().to_ascii_lowercase() }))
}

impl Source {
    pub fn find(&self, query: &str, anchor: Option<u64>, forward: bool,
        cancelled: &AtomicBool) -> Result<Option<(usize,u64)>> {
        self.find_with_options(query, anchor, forward, cancelled, FindOptions::default())
    }

    /// Decode the character that ends just before absolute byte at, if any.
    fn char_before(&self, at: u64) -> Result<Option<char>> {
        if at <= self.content_start() { return Ok(None); }
        let from = at.saturating_sub(4).max(self.content_start());
        Ok(decode_before(&self.read_raw(from, at)?))
    }

    /// Decode the character that starts at absolute byte at, if any.
    fn char_at(&self, at: u64) -> Result<Option<char>> {
        if at >= self.len() { return Ok(None); }
        Ok(decode_at(&self.read_raw(at, (at + 4).min(self.len()))?))
    }

    /// Whole Word check. Same answers as char_before/char_at, taken from the
    /// resident window bytes (starting at absolute raw_start) when they cover the
    /// whole byte window those would read from disk. Window bytes may be ASCII-
    /// lowercased; that never changes whether a character is a word character,
    /// which is all whole_word_bounded looks at.
    fn whole_word(&self, query: &str, raw_start: u64, raw: &[u8], pos: u64, len: u64) -> Result<bool> {
        let raw_end = raw_start + raw.len() as u64;
        let slice = |from: u64, to: u64| (from >= raw_start && to <= raw_end)
            .then(|| &raw[(from - raw_start) as usize..(to - raw_start) as usize]);
        let before = if pos <= self.content_start() { None } else {
            match slice(pos.saturating_sub(4).max(self.content_start()), pos) {
                Some(bytes) => decode_before(bytes),
                None => self.char_before(pos)?,
            }
        };
        let after_at = pos + len;
        let after = if after_at >= self.len() { None } else {
            match slice(after_at, (after_at + 4).min(self.len())) {
                Some(bytes) => decode_at(bytes),
                None => self.char_at(after_at)?,
            }
        };
        Ok(crate::find_options::whole_word_bounded(query, before, after))
    }

    /// Source Find with Match Case and Whole Word options.
    ///
    /// Without Match Case, matching stays ASCII-case-insensitive as before. With
    /// Whole Word, a hit must be bounded by non-word characters (checked on the
    /// original bytes, including across page boundaries).
    pub fn find_with_options(&self, query: &str, anchor: Option<u64>, forward: bool,
        cancelled: &AtomicBool, options: FindOptions) -> Result<Option<(usize,u64)>> {
        let Some(needle) = needle(query, options)? else { return Ok(None) };
        let width = needle.len() as u64;
        let mut scan = self.scan()?;
        let mut window = Window::new(&needle, options.match_case, self.content_start(), PAGE_BYTES);
        let mut hits = Hits { anchor, forward, first: None, last: None, suitable: None };
        let mut n = 0;
        // Query input is capped at one page. With normal pages, a match
        // cannot start before this tiny moving range list.
        let mut ranges = std::collections::VecDeque::new();
        while !cancelled.load(Ordering::Relaxed) {
            let Some((page, text)) = scan.next_page_ref()? else { return Ok(hits.finish()) };
            ranges.push_back((n, page));
            while ranges.front().is_some_and(|(_, p): &(usize, Page)| p.end.saturating_add(width) <= page.start) {
                ranges.pop_front();
            }
            window.push(text.as_bytes());
            let (mut prev, mut early) = (None, None);
            while let Some((i, pos)) = window.next(prev) {
                prev = Some(i);
                let Some(owner) = ranges.iter().find(|(_, p)| p.start <= pos && pos < p.end).map(|&(idx, _)| idx) else { continue };
                if options.whole_word && !self.whole_word(query, window.start, &window.bytes, pos, width)? { continue; }
                if let Some(hit) = hits.offer((owner, pos)) { early = Some(hit); break; }
            }
            if let Some(hit) = early {
                scan.validate_open()?;
                return Ok(Some(hit));
            }
            n += 1;
        }
        Ok(None)
    }

    /// find_with_options over a complete page index of this same snapshot (as
    /// produced by scan()). Answers are identical; an index that does not tile
    /// the whole content falls back to the page scan.
    pub fn find_indexed(&self, pages: &[Page], query: &str, anchor: Option<u64>, forward: bool,
        cancelled: &AtomicBool, options: FindOptions) -> Result<Option<(usize,u64)>> {
        let tiles = pages.first().is_some_and(|p| p.start == self.content_start())
            && pages.last().is_some_and(|p| p.end == self.len())
            && pages.iter().all(|p| p.start < p.end)
            && pages.windows(2).all(|w| w[0].end == w[1].start);
        if !tiles { return self.find_with_options(query, anchor, forward, cancelled, options); }
        let Some(needle) = needle(query, options)? else { return Ok(None) };
        let width = needle.len() as u64;
        let mut file = std::fs::File::open(self.path()).map_err(|e| e.to_string())?;
        self.validate(&file)?;
        file.seek(SeekFrom::Start(self.content_start())).map_err(|e| e.to_string())?;
        let mut window = Window::new(&needle, options.match_case, self.content_start(), INDEXED_READ_BYTES);
        let mut hits = Hits { anchor, forward, first: None, last: None, suitable: None };
        let mut raw = vec![0; INDEXED_READ_BYTES];
        let mut offset = self.content_start();
        while offset < self.len() {
            if cancelled.load(Ordering::Relaxed) { return Ok(None); }
            let n = (self.len() - offset).min(INDEXED_READ_BYTES as u64) as usize;
            file.read_exact(&mut raw[..n]).map_err(|e| match e.kind() {
                std::io::ErrorKind::UnexpectedEof => CHANGED.to_owned(),
                _ => e.to_string(),
            })?;
            let chunk = &raw[..n];
            window.push(chunk);
            let mut prev = None;
            while let Some((i, pos)) = window.next(prev) {
                prev = Some(i);
                let owner = pages.partition_point(|p| p.end <= pos);
                if options.whole_word && !self.whole_word(query, window.start, &window.bytes, pos, width)? { continue; }
                if let Some(hit) = hits.offer((owner, pos)) {
                    self.validate(&file)?;
                    return Ok(Some(hit));
                }
            }
            offset += n as u64;
        }
        self.validate(&file)?;
        Ok(hits.finish())
    }
}

#[cfg(test)]
#[path = "disk_find_tests.rs"]
mod tests;
