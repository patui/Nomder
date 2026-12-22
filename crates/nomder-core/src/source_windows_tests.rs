use super::*;
use crate::paging::PAGE_BYTES;
use std::{
    fs::{self, File},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "nomder-source-window-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.path(name);
        fs::write(&path, bytes).unwrap();
        path
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn build(path: &Path) -> Ranges {
    Ranges::build(Source::open(path).unwrap(), &AtomicBool::new(false)).unwrap()
}
fn positional_source(bom: bool) -> Vec<u8> {
    let mut body = if bom { vec![0xef, 0xbb, 0xbf] } else { vec![] };
    let start = body.len();
    // An emoji and CRLF straddle hard range boundaries with no recent paragraph.
    body.extend(vec![b'a'; PAGE_BYTES - 2]);
    body.extend_from_slice("🦀中文".as_bytes());
    body.resize(start + 2 * PAGE_BYTES - 3, b'b');
    body.extend_from_slice(b"\r\n\r\n");
    body.extend_from_slice("## Near the end\r\n结尾\n".as_bytes());
    body
}

#[test]
fn real_source_offsets_survive_bom_utf8_crlf_and_eof() {
    let tmp = Fixture::new();
    let no = AtomicBool::new(false);
    for bom in [false, true] {
        let original = positional_source(bom);
        let path = tmp.write(if bom { "bom.md" } else { "plain.md" }, &original);
        let index = build(&path);
        let spans: Vec<_> = index.ranges().collect();
        let start = if bom { 3 } else { 0 };
        assert_eq!(spans[0].start, start);
        assert_eq!(spans.last().unwrap().end, original.len() as u64);
        let source = std::str::from_utf8(&original).unwrap();
        let mut recovered = Vec::new();
        for (i, range) in spans.iter().enumerate() {
            assert!(range.start < range.end && range.end - range.start <= PAGE_BYTES as u64);
            assert!(
                source.is_char_boundary(range.start as usize)
                    && source.is_char_boundary(range.end as usize)
            );
            if range.start > start {
                assert_eq!(spans[i - 1].end, range.start);
                assert_eq!(index.locate(range.start, Bias::Before).unwrap(), i - 1);
                assert_ne!(
                    &original[(range.start - 1) as usize..=(range.start) as usize],
                    b"\r\n"
                );
            }
            assert_eq!(index.locate(range.start, Bias::After).unwrap(), i);
            let mut read = index
                .accept(index.read(range.start, Bias::After, 0, 0, &no).unwrap())
                .unwrap();
            let (found, part) = read.pop().unwrap();
            assert!(read.is_empty());
            assert_eq!(&found, range);
            recovered.extend_from_slice(part.as_bytes());
        }
        let inside = start + PAGE_BYTES as u64;
        let owner = index.locate(inside, Bias::After).unwrap();
        assert!(spans[owner].contains(&inside));
        for bias in [Bias::Before, Bias::After] {
            assert_eq!(
                index.locate(spans.last().unwrap().end, bias).unwrap(),
                spans.len() - 1
            );
        }
        assert_eq!(index.locate(u64::MAX, Bias::Before), Err(Error::OutOfRange));
        if bom {
            assert_eq!(index.locate(1, Bias::After), Err(Error::OutOfRange));
        }
        assert_eq!(recovered, &original[start as usize..]);
        assert_eq!(fs::read(path).unwrap(), original);
    }
}

#[test]
fn window_has_an_explicit_total_byte_and_request_budget() {
    let tmp = Fixture::new();
    let path = tmp.path("large.md");
    // A real, non-sparse 17 MiB valid UTF-8 file, not a zero-filled seek/truncate trick.
    let size = 17 * 1024 * 1024;
    let page = (b"### Document section\n\nA bounded line for the result\n\n").repeat(800);
    let mut f = BufWriter::new(File::create(&path).unwrap());
    let mut remain = size;
    while remain > 0 {
        let len = remain.min(page.len());
        f.write_all(&page[..len]).unwrap();
        remain -= len;
    }
    f.flush().unwrap();
    drop(f);
    let index = build(&path);
    let no = AtomicBool::new(false);
    let yes = AtomicBool::new(true);
    assert!(index.ranges().len() > 100);
    for byte in [0, (size / 2) as u64, size as u64] {
        let window = index
            .accept(index.read(byte, Bias::After, 1, 2, &no).unwrap())
            .unwrap();
        assert!(!window.is_empty() && window.len() <= MAX_WINDOW_PAGES);
        assert!(window.iter().map(|(_, s)| s.len()).sum::<usize>() <= 4 * PAGE_BYTES);
        assert!(window.windows(2).all(|x| x[0].0.end == x[1].0.start));
        assert!(
            window
                .iter()
                .all(|(r, s)| r.end - r.start == s.len() as u64)
        );
        assert!(
            window
                .iter()
                .any(|(r, _)| r.contains(&byte) || byte == size as u64 && r.end == byte)
        );
    }
    assert!(matches!(
        index.read(0, Bias::After, 0, MAX_WINDOW_PAGES, &no),
        Err(Error::WindowBudget)
    ));
    assert!(matches!(
        index.read(0, Bias::After, usize::MAX, 1, &no),
        Err(Error::WindowBudget)
    ));
    assert!(matches!(
        index.read(0, Bias::After, 0, 0, &yes),
        Err(Error::Cancelled)
    ));
    assert!(matches!(
        Ranges::build(Source::open(&path).unwrap(), &yes),
        Err(Error::Cancelled)
    ));
    assert_eq!(fs::metadata(&path).unwrap().len(), size as u64);
}

#[test]
fn recreated_index_rejects_an_older_worker_result_before_publish() {
    let tmp = Fixture::new();
    let path = tmp.write("note.md", b"### Old source\n\n");
    let no = AtomicBool::new(false);
    let first = build(&path);
    // A late result exists before reload; no thread sleeps or timing thresholds.
    let pending = first.read(0, Bias::After, 0, 0, &no).unwrap();
    let reloaded_same_bytes = build(&path);
    assert!(matches!(
        reloaded_same_bytes.accept(pending),
        Err(Error::StaleGeneration)
    ));
    let pending = first.read(0, Bias::After, 0, 0, &no).unwrap();
    let new = tmp.write("replacement.md", b"### New source\n\n");
    // Replacement keeps a same-size file at the same path. Existing Source
    // validation must also reject future I/O on the old index before publication.
    assert_eq!(
        fs::metadata(&new).unwrap().len(),
        fs::metadata(&path).unwrap().len()
    );
    fs::rename(new, &path).unwrap();
    assert!(matches!(
        first.read(0, Bias::After, 0, 0, &no),
        Err(Error::Source(_))
    ));
    let reloaded = build(&path);
    assert!(matches!(
        reloaded.accept(pending),
        Err(Error::StaleGeneration)
    ));
    let window = reloaded
        .accept(reloaded.read(0, Bias::After, 0, 0, &no).unwrap())
        .unwrap();
    assert_eq!(window[0].1, "### New source\n\n");
    assert_eq!(fs::read(path).unwrap(), b"### New source\n\n");
}

#[test]
fn empty_bom_only_and_invalid_documents_are_not_faked_as_text() {
    let tmp = Fixture::new();
    let no = AtomicBool::new(false);
    for bytes in [&b""[..], &[0xef, 0xbb, 0xbf][..]] {
        let path = tmp.write("empty.md", bytes);
        let index = build(&path);
        assert_eq!(index.ranges().len(), 0);
        assert!(matches!(
            index.read(bytes.len() as u64, Bias::After, 0, 0, &no),
            Err(Error::Empty)
        ));
    }
    for bytes in [&[0xff, 0x0a][..], &b"data\0here"[..]] {
        let path = tmp.write("invalid.md", bytes);
        assert!(matches!(
            Ranges::build(Source::open(&path).unwrap(), &no),
            Err(Error::Source(_))
        ));
    }
}
