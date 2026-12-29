//! Disk-backed page ranges. Only a page and the buffered read window are resident.
use crate::paging::PAGE_BYTES;
use std::{fs::{File, Metadata}, io::{BufRead, BufReader, Read, Seek, SeekFrom}, path::{Path, PathBuf}, time::SystemTime};

#[derive(Clone, Copy, Debug)]
pub struct Page {
    pub start: u64,
    pub end: u64,
    pub literal: bool,
}

/// Hot paging record: keep the layout compact (#203).
const _: () = assert!(std::mem::size_of::<Page>() <= 24);

#[derive(Debug)]
pub struct Source {
    path: PathBuf,
    baseline: Metadata,
    start: u64,
}

type Result<T> = std::result::Result<T, String>;
pub const MAX_DISK_BYTES: u64 = 1024 * 1024 * 1024;
const CHANGED: &str = "File changed on disk; reload before continuing.";
const INVALID_TEXT: &str = "Only UTF-8 Markdown without NUL characters is supported.";

fn file_metadata(f: &File) -> Result<Metadata> {
    let m = f.metadata().map_err(|e| e.to_string())?;
    if !m.is_file() { return Err("Not a regular file".into()); }
    Ok(m)
}

fn same(a: &Metadata, b: &Metadata) -> bool {
    if a.len() != b.len() || a.modified().ok() != b.modified().ok() || a.created().ok() != b.created().ok() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        a.dev() == b.dev() && a.ino() == b.ino() && a.ctime() == b.ctime() && a.ctime_nsec() == b.ctime_nsec()
    }
    #[cfg(not(unix))]
    { true }
}

impl Source {
    pub fn open(path: &Path) -> Result<Self> {
        // A non-regular path must not block us before we inspect the handle.
        if !path.metadata().map_err(|e| e.to_string())?.is_file() {
            return Err("Not a regular file".into());
        }
        let mut file = File::open(path).map_err(|e| e.to_string())?;
        let baseline = file_metadata(&file)?;
        if baseline.len() > MAX_DISK_BYTES { return Err("Read-only file exceeds the 1 GiB limit.".into()); }
        let mut bom = [0; 3];
        let start = if baseline.len() >= 3 {
            file.read_exact(&mut bom).map_err(|e| e.to_string())?;
            if bom == [0xef, 0xbb, 0xbf] { 3 } else { 0 }
        } else { 0 };
        let source = Self { path: path.to_owned(), baseline, start };
        source.validate(&file)?;
        Ok(source)
    }
    pub fn len(&self) -> u64 { self.baseline.len() }
    pub fn is_empty(&self) -> bool { self.start == self.len() }
    pub fn same_snapshot(&self, other: &Self) -> bool {
        self.path == other.path && same(&self.baseline, &other.baseline)
    }
    pub fn modified(&self) -> Option<SystemTime> { self.baseline.modified().ok() }
    pub fn bom(&self) -> bool { self.start == 3 }
    pub fn content_start(&self) -> u64 { self.start }

    /// Read up to `max_len` bytes starting at `offset` (capped at 256 bytes)
    /// for in-memory fingerprint verification during live reload.
    pub fn read_sample(&self, offset: u64, max_len: usize) -> Option<Vec<u8>> {
        if offset < self.start || offset >= self.len() {
            return None;
        }
        let len = (max_len.min(256) as u64).min(self.len() - offset) as usize;
        if len == 0 {
            return None;
        }
        let mut reader = self.reader(offset).ok()?;
        let mut bytes = vec![0; len];
        reader.read_exact(&mut bytes).ok()?;
        self.validate(reader.get_ref()).ok()?;
        Some(bytes)
    }

    /// Durable Linux/Unix opening witness, not a process generation or hashed
    /// guess. No other platform silently treats len + mtime as stable identity.
    /// A reopened source is validated normally and its semantic read rechecks
    /// that same snapshot before an anchor can be used.
    pub fn bookmark_revision(&self) -> Option<crate::continuous_bookmark::Revision> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            use std::time::UNIX_EPOCH;
            let stat = &self.baseline;
            Some(crate::continuous_bookmark::Revision {
                file_len: stat.len(),
                modified_ns: u64::try_from(stat.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_nanos()).ok()?,
                device: stat.dev(),
                inode: stat.ino(),
                change_seconds: stat.ctime(),
                change_nanos: u32::try_from(stat.ctime_nsec()).ok()?,
            })
        }
        #[cfg(not(unix))]
        { None }
    }


    fn validate(&self, file: &File) -> Result<()> {
        let observed = file_metadata(file)?;
        let named = self.path.metadata().map_err(|_| CHANGED.to_owned())?;
        if same(&self.baseline, &observed) && same(&observed, &named) { Ok(()) }
        else { Err(CHANGED.into()) }
    }

    fn reader(&self, start: u64) -> Result<BufReader<File>> {
        let mut file = File::open(&self.path).map_err(|e| e.to_string())?;
        self.validate(&file)?;
        file.seek(SeekFrom::Start(start)).map_err(|e| e.to_string())?;
        Ok(BufReader::with_capacity(PAGE_BYTES * 2, file))
    }

    pub fn first(&self) -> Result<(Page, String)> {
        let mut scan = self.scan()?;
        let first = scan.next_page()?.ok_or("Empty file")?;
        self.validate(scan.reader.get_ref())?;
        Ok(first)
    }

    pub fn scan(&self) -> Result<Scan<'_>> {
        Ok(Scan { source: self, reader: self.reader(self.start)?, offset: self.start,
            fence: None, line_boundary: true, after_paragraph: true })
    }

    pub fn read_page(&self, page: Page) -> Result<String> {
        if page.start < self.start || page.end > self.len() || page.end < page.start
            || page.end - page.start > PAGE_BYTES as u64 {
            return Err("Invalid page range".into());
        }
        self.read_text(page.start, page.end)
    }

    /// Fetch one complete planned semantic unit, which may cross physical
    /// page boundaries. Ordinary pages retain their own smaller size limit.
    pub fn read_semantic_unit(&self, unit: &crate::semantic_windows::Unit) -> Result<String> {
        let range = &unit.range;
        if range.start < self.start || range.end > self.len() || range.end <= range.start
            || range.end - range.start > crate::semantic_windows::MAX_UNIT_BYTES as u64 {
            return Err("Invalid semantic unit range".into());
        }
        self.read_text(range.start, range.end)
    }

    fn read_text(&self, start: u64, end: u64) -> Result<String> {
        let mut reader = self.reader(start)?;
        let mut bytes = vec![0; (end - start) as usize];
        reader.read_exact(&mut bytes).map_err(|e| e.to_string())?;
        self.validate(reader.get_ref())?;
        if bytes.contains(&0) { return Err(INVALID_TEXT.into()); }
        String::from_utf8(bytes).map_err(|_| INVALID_TEXT.into())
    }
}

pub struct Scan<'a> {
    source: &'a Source,
    reader: BufReader<File>,
    offset: u64,
    fence: Option<(u8, usize)>,
    line_boundary: bool,
    after_paragraph: bool,
}

impl Scan<'_> {
    pub fn next_page(&mut self) -> Result<Option<(Page, String)>> {
        if self.offset == self.source.len() {
            self.source.validate(self.reader.get_ref())?;
            return Ok(None);
        }
        let desired = (self.source.len() - self.offset).min(PAGE_BYTES as u64 + 1) as usize;
        // BufReader does not refill until drained. Use positioned seek only
        // when the existing window does not cover the next full page.
        if self.reader.buffer().len() < desired {
            self.reader.seek(SeekFrom::Start(self.offset)).map_err(|e| e.to_string())?;
        }
        let data = self.reader.fill_buf().map_err(|e| e.to_string())?;
        if data.len() < desired { return Err(CHANGED.into()); }
        let data = &data[..desired];
        let slice = &data[..desired.min(PAGE_BYTES)];
        let valid = match std::str::from_utf8(slice) {
            Ok(s) => s,
            Err(e) if e.error_len().is_none() && desired > PAGE_BYTES =>
                std::str::from_utf8(&slice[..e.valid_up_to()]).map_err(|_| INVALID_TEXT.to_owned())?,
            Err(_) => return Err(INVALID_TEXT.into()),
        };
        let at_eof = self.offset + valid.len() as u64 == self.source.len();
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
        if text.as_bytes().contains(&0) { return Err(INVALID_TEXT.into()); }
        let line_end = at_eof || text.ends_with('\n');
        let was_in_fence = self.fence.is_some();
        for (i,line) in text.split_inclusive('\n').enumerate() {
            if i == 0 && !self.line_boundary { continue; }
            self.fence = crate::paging::next_fence(self.fence, line);
        }
        let paragraph = at_eof || paragraph_end == Some(end);
        let page = Page { start: self.offset, end: self.offset + end as u64,
            literal: !self.after_paragraph || !paragraph || was_in_fence || self.fence.is_some() };
        self.line_boundary = line_end;
        self.after_paragraph = paragraph;
        let text = text.to_owned();
        self.offset = page.end;
        self.reader.consume(end);
        Ok(Some((page,text)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn semantic_unit_reads_cross_page_utf8_bytes_and_rejects_stale_or_invalid_ranges() {
        use crate::semantic_windows::{Kind, MAX_UNIT_BYTES, Unit};
        let path = std::env::temp_dir().join(format!(
            "nomder-semantic-unit-test-{}",
            std::process::id()
        ));
        let mut raw = format!("\u{feff}中\n\n```text\n{}```\n", "line body\r\n".repeat(7_000));
        let end = raw.len() as u64;
        raw.push_str(&"Tail beyond the unit.\n\n".repeat(6_000));
        // The leading Unicode scalar is useful for deliberately asking for
        // an invalid UTF-8 boundary; the fence itself spans several pages.
        std::fs::write(&path, &raw).unwrap();
        let src = Source::open(&path).unwrap();
        let start = raw.find("```text").unwrap() as u64;
        let unit = Unit { range: start..end, kind: Kind::FencedCode };
        assert!(unit.range.end - unit.range.start > PAGE_BYTES as u64);
        assert_eq!(src.read_semantic_unit(&unit).unwrap(), &raw[start as usize..end as usize]);
        assert!(src.read_page(Page { start, end, literal: true }).is_err());
        assert!(start + MAX_UNIT_BYTES as u64 + 1 < src.len());
        for range in [0..3, 3..3, 4..6, start..src.len() + 1, start..start + MAX_UNIT_BYTES as u64 + 1] {
            assert!(src.read_semantic_unit(&Unit { range, kind: Kind::FencedCode }).is_err());
        }

        // Replace the source object while retaining the exact file length.
        let replacement = path.with_extension("replacement");
        std::fs::write(&replacement, raw.replace("line body", "next body")).unwrap();
        if let Some(modified) = src.modified() {
            std::fs::OpenOptions::new().write(true).open(&replacement).unwrap().set_times(std::fs::FileTimes::new()
                .set_modified(modified + std::time::Duration::from_secs(30))).unwrap();
        }
        #[cfg(windows)]
        std::fs::remove_file(&path).unwrap();
        std::fs::rename(replacement, &path).unwrap();
        assert!(src.read_semantic_unit(&unit).is_err());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn oversized_sparse_file_fails_without_reading_contents() {
        let path = std::env::temp_dir().join(format!("nomder-disk-cap-{}", std::process::id()));
        let file = File::create(&path).unwrap();
        file.set_len(MAX_DISK_BYTES + 1).unwrap();
        drop(file);
        assert!(Source::open(&path).unwrap_err().contains("1 GiB"));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn bounded_lossless_spans_and_fences() {
        let path = std::env::temp_dir().join(format!("nomder-disk-page-test-{}", std::process::id()));
        let text = format!("# Header\r\n\r\n{}\r\n\r\n~~~rust\r\n{}~~~\r\n\r\nTail.", "字幕🌱".repeat(PAGE_BYTES / 3), "test\r\n".repeat(PAGE_BYTES));
        std::fs::write(&path, format!("\u{feff}{text}")).unwrap();
        let source = Source::open(&path).unwrap();
        let mut scan = source.scan().unwrap();
        let mut roundtrip = String::new();
        let mut literal = 0;
        while let Some((page, chunk)) = scan.next_page().unwrap() {
            assert!(chunk.len() <= PAGE_BYTES);
            assert_eq!(source.read_page(page).unwrap(), chunk);
            assert!(!chunk.ends_with('\r'));
            literal += usize::from(page.literal);
            roundtrip.push_str(&chunk);
        }
        assert!(literal >= 3);
        assert_eq!(roundtrip, text);
        let (page, _) = source.first().unwrap();
        std::fs::write(&path, b"replacement").unwrap();
        assert!(source.read_page(page).is_err());
        std::fs::remove_file(path).unwrap();
    }
}

/// Match original UTF-8 bytes, ASCII-case-insensitively. KMP carries state
/// across page boundaries, with no all-file string or all-hit allocation.
impl Source {
    pub fn find(&self, query: &str, anchor: Option<u64>, forward: bool,
        cancelled: &std::sync::atomic::AtomicBool) -> Result<Option<(usize,u64)>> {
        self.find_with_options(query, anchor, forward, cancelled, crate::find_options::FindOptions::default())
    }

    /// Decode the character that ends just before absolute byte at, if any.
    fn char_before(&self, at: u64) -> Result<Option<char>> {
        if at <= self.start { return Ok(None); }
        let from = at.saturating_sub(4).max(self.start);
        let mut reader = self.reader(from)?;
        let mut bytes = vec![0; (at - from) as usize];
        reader.read_exact(&mut bytes).map_err(|e| e.to_string())?;
        // Walk back over UTF-8 continuation bytes.
        let mut i = bytes.len();
        while i > 0 && bytes[i - 1] & 0b1100_0000 == 0b1000_0000 { i -= 1; }
        if i == 0 { return Ok(None); }
        Ok(std::str::from_utf8(&bytes[i - 1..]).ok().and_then(|s| s.chars().next()))
    }

    /// Decode the character that starts at absolute byte at, if any.
    fn char_at(&self, at: u64) -> Result<Option<char>> {
        if at >= self.len() { return Ok(None); }
        let end = (at + 4).min(self.len());
        let mut reader = self.reader(at)?;
        let mut bytes = vec![0; (end - at) as usize];
        reader.read_exact(&mut bytes).map_err(|e| e.to_string())?;
        for n in 1..=bytes.len() {
            if let Ok(s) = std::str::from_utf8(&bytes[..n]) {
                return Ok(s.chars().next());
            }
        }
        Ok(None)
    }

    /// Source Find with Match Case and Whole Word options.
    ///
    /// Without Match Case, matching stays ASCII-case-insensitive as before. With
    /// Whole Word, a hit must be bounded by non-word characters (checked on the
    /// original bytes, including across page boundaries).
    pub fn find_with_options(&self, query: &str, anchor: Option<u64>, forward: bool,
        cancelled: &std::sync::atomic::AtomicBool,
        options: crate::find_options::FindOptions) -> Result<Option<(usize,u64)>> {
        use std::sync::atomic::Ordering;
        if query.is_empty() { return Ok(None); }
        if query.len() > PAGE_BYTES { return Err("Search query is longer than one page".into()); }
        let needle = if options.match_case { query.as_bytes().to_vec() } else { query.as_bytes().to_ascii_lowercase() };
        let mut prefix = vec![0; needle.len()];
        let mut k = 0;
        for i in 1..needle.len() {
            while k > 0 && needle[k] != needle[i] { k = prefix[k - 1]; }
            if needle[k] == needle[i] { k += 1; }
            prefix[i] = k;
        }
        let mut scan = self.scan()?;
        let mut n = 0;
        let mut matched = 0;
        let mut first = None;
        let mut last = None;
        let mut suitable = None;
        // Query input is capped at one page. With normal pages, a match
        // cannot start before this tiny moving range list.
        let mut ranges = std::collections::VecDeque::new();
        while !cancelled.load(Ordering::Relaxed) {
            let Some((page, text)) = scan.next_page()? else {
                return Ok(if forward { first } else { suitable.or(last) });
            };
            ranges.push_back((n, page));
            while ranges.front().is_some_and(|(_, p)| p.end.saturating_add(needle.len() as u64) <= page.start) {
                ranges.pop_front();
            }
            for (i,raw) in text.bytes().enumerate() {
                let b = if options.match_case { raw } else { raw.to_ascii_lowercase() };
                while matched > 0 && b != needle[matched] { matched = prefix[matched-1]; }
                if b == needle[matched] { matched += 1; }
                if matched == needle.len() {
                    let pos = page.start + i as u64 + 1 - needle.len() as u64;
                    let owner = ranges.iter().find(|(_, p)| p.start <= pos && pos < p.end).map(|&(idx, _)| idx);
                    let mut accepted = owner.is_some();
                    if accepted && options.whole_word {
                        let before = self.char_before(pos)?;
                        let after = self.char_at(pos + needle.len() as u64)?;
                        accepted = crate::find_options::whole_word_bounded(query, before, after);
                    }
                    if accepted {
                        let idx = owner.unwrap_or(0);
                        let hit = (idx,pos);
                        if forward && anchor.is_none_or(|a| pos > a) {
                            self.validate(scan.reader.get_ref())?;
                            return Ok(Some(hit));
                        }
                        first.get_or_insert(hit);
                        last = Some(hit);
                        if !forward && anchor.is_none_or(|a| pos < a) { suitable = Some(hit); }
                    }
                    matched = prefix[matched-1];
                }
            }
            n += 1;
        }
        Ok(None)
    }
}
