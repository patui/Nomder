//! Disk-backed page ranges. Only a page and the buffered read window are resident.
use crate::paging::PAGE_BYTES;
use std::{fs::{File, Metadata}, io::{BufReader, Read, Seek, SeekFrom}, path::{Path, PathBuf}, time::SystemTime};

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
    pub(crate) fn path(&self) -> &Path { &self.path }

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


    pub(crate) fn validate(&self, file: &File) -> Result<()> {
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
        scan.validate_open()?;
        Ok(first)
    }

    pub fn scan(&self) -> Result<Scan<'_>> {
        let mut file = File::open(&self.path).map_err(|e| e.to_string())?;
        self.validate(&file)?;
        file.seek(SeekFrom::Start(self.start)).map_err(|e| e.to_string())?;
        Ok(Scan { source: self, file, window: Vec::new(), head: 0, tail: 0, offset: self.start,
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

    /// Raw bytes of [start, end), with the open handle checked first.
    pub(crate) fn read_raw(&self, start: u64, end: u64) -> Result<Vec<u8>> {
        let mut reader = self.reader(start)?;
        let mut bytes = vec![0; (end - start) as usize];
        reader.read_exact(&mut bytes).map_err(|e| e.to_string())?;
        Ok(bytes)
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

/// One sequential read feeds many pages (#222). Only this bounded window is
/// resident; the opening length is never read past, so a grown file stays
/// detectable by validation instead of being silently scanned.
const READ_BYTES: usize = 512 * 1024;

/// Same state as calling paging::next_fence on every line of text (skipping
/// the first line when it continues a previous page), visiting only lines that
/// contain a fence character: no other line can change the state.
pub(crate) fn advance_fences(mut fence: Option<(u8, usize)>, text: &str, skip_first: bool) -> Option<(u8, usize)> {
    let bytes = text.as_bytes();
    let mut at = if skip_first { memchr::memchr(b'\n', bytes).map_or(bytes.len(), |i| i + 1) } else { 0 };
    while let Some(i) = memchr::memchr2(b'\x60', b'~', &bytes[at..]) {
        let hit = at + i;
        let line_start = memchr::memrchr(b'\n', &bytes[at..hit]).map_or(at, |j| at + j + 1);
        let line_end = memchr::memchr(b'\n', &bytes[hit..]).map_or(bytes.len(), |j| hit + j + 1);
        fence = crate::paging::next_fence(fence, &text[line_start..line_end]);
        at = line_end;
    }
    fence
}

pub struct Scan<'a> {
    source: &'a Source,
    file: File,
    window: Vec<u8>,
    head: usize,
    tail: usize,
    offset: u64,
    fence: Option<(u8, usize)>,
    line_boundary: bool,
    after_paragraph: bool,
}

impl Scan<'_> {
    /// Recheck the open handle and the named path against the opening snapshot.
    pub fn validate_open(&self) -> Result<()> { self.source.validate(&self.file) }

    /// Make at least desired unconsumed bytes resident, or report a change.
    fn fill(&mut self, desired: usize) -> Result<()> {
        if self.tail - self.head >= desired { return Ok(()); }
        if self.head > 0 {
            self.window.copy_within(self.head..self.tail, 0);
            self.tail -= self.head;
            self.head = 0;
        }
        let size = READ_BYTES.max(desired);
        if self.window.len() < size { self.window.resize(size, 0); }
        let remaining = (self.source.len() - self.offset) as usize;
        let want = remaining.min(self.window.len());
        while self.tail < want {
            match self.file.read(&mut self.window[self.tail..want]) {
                Ok(0) => break,
                Ok(n) => self.tail += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        if self.tail - self.head < desired { Err(CHANGED.into()) } else { Ok(()) }
    }

    pub fn next_page(&mut self) -> Result<Option<(Page, String)>> {
        Ok(self.next_page_ref()?.map(|(page, text)| (page, text.to_owned())))
    }

    /// Like next_page, but borrows the page text from the read window.
    pub fn next_page_ref(&mut self) -> Result<Option<(Page, &str)>> {
        if self.offset == self.source.len() {
            self.source.validate(&self.file)?;
            return Ok(None);
        }
        let desired = (self.source.len() - self.offset).min(PAGE_BYTES as u64 + 1) as usize;
        self.fill(desired)?;
        let data = &self.window[self.head..self.head + desired];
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
        // The last "\n\n" or "\n\r\n" in tail, by its end (both end on '\n').
        let paragraph_end = memchr::memrchr_iter(b'\n', tail)
            .find(|&j| j >= 1 && (tail[j - 1] == b'\n' || (j >= 2 && tail[j - 1] == b'\r' && tail[j - 2] == b'\n')))
            .map(|j| hard / 2 + j + 1);
        let end = if at_eof { hard } else {
            paragraph_end.or_else(|| memchr::memrchr(b'\n', tail).map(|i| hard / 2 + i + 1)).unwrap_or(hard)
        };
        let text = &valid[..end];
        if memchr::memchr(0, text.as_bytes()).is_some() { return Err(INVALID_TEXT.into()); }
        let line_end = at_eof || text.ends_with('\n');
        let was_in_fence = self.fence.is_some();
        self.fence = advance_fences(self.fence, text, !self.line_boundary);
        let paragraph = at_eof || paragraph_end == Some(end);
        let page = Page { start: self.offset, end: self.offset + end as u64,
            literal: !self.after_paragraph || !paragraph || was_in_fence || self.fence.is_some() };
        self.line_boundary = line_end;
        self.after_paragraph = paragraph;
        self.offset = page.end;
        self.head += end;
        Ok(Some((page, text)))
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
