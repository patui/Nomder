use super::split_scroll::ScrollSync;
use super::{INTRO, Mode};
use nomder_core::{
    files::{Disk, MAX_BYTES},
    outline::{Heading, markdown_index},
    code_copy::CopyIndex,
    disk_pages::{Page, Source},
};
use rune::TextEdit;
use rune_kit::markdown::StreamSourceKey;
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant, SystemTime},
};

pub(crate) const WINDOWED_PREVIEW_BYTES: usize = 64 * 1024;
const PREVIEW_IDLE: Duration = Duration::from_millis(90);
const PREVIEW_MAX_WAIT: Duration = Duration::from_millis(275);
// The Rune cache is thread-local but can serve several app states on that
// thread. A tab ID is only unique within one State, not across that cache.
static NEXT_PREVIEW_ID: AtomicU64 = AtomicU64::new(1 << 63);

pub(crate) struct LargeReader {
    pub(crate) pages: Vec<Page>,
    pub(crate) source: std::sync::Arc<Source>,
    pub(crate) text: String,
    pub(crate) index_error: Option<String>,
    pub(crate) worker: Option<std::sync::mpsc::Receiver<Result<Vec<Page>, String>>>,
    pub(crate) cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub(crate) current: usize,
    pub(crate) jump: TextEdit,
    pub(crate) find: Option<DiskFind>,
    pub(crate) hit: Option<(String, u64)>,
    pub(crate) reveal_hit: bool,
}

type FindResponse = Result<Option<(usize, u64)>, String>;
pub(crate) struct DiskFind {
    pub(crate) query: String,
    pub(crate) inbox: std::sync::mpsc::Receiver<FindResponse>,
    pub(crate) stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
}
impl Drop for DiskFind {
    fn drop(&mut self) { self.stop.store(true, std::sync::atomic::Ordering::Relaxed); }
}
impl LargeReader {
    pub(crate) fn start_find(&mut self, query: &str, forward: bool) -> Result<(), String> {
        use std::sync::{Arc, atomic::AtomicBool, mpsc};
        if query.len() > nomder_core::paging::PAGE_BYTES {
            return Err("Search query is longer than one page".into());
        }
        if let Some(error) = &self.index_error { return Err(error.clone()); }
        let anchor = self.hit.as_ref().filter(|(q, _)| q == query).map(|(_, offset)| *offset);
        self.find = None;
        let (sender, inbox) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let token = Arc::clone(&stop);
        let source = Arc::clone(&self.source);
        let input = query.to_owned();
        super::large_jobs::enqueue(move || {
            if !token.load(std::sync::atomic::Ordering::Relaxed) {
                let _ = sender.send(source.find(&input, anchor, forward, &token));
            }
        })?;
        self.find = Some(DiskFind { query: query.to_owned(), inbox, stop });
        Ok(())
    }
}
impl Drop for LargeReader {
    fn drop(&mut self) { self.cancel.store(true, std::sync::atomic::Ordering::Relaxed); }
}

#[derive(Default)]
pub(crate) struct ReadingPosition {
    pub(crate) snapshot: Option<ReadingSnapshot>,
    pub(crate) needs_restore: bool,
    pub(crate) session: Option<nomder_core::session::Reading>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PreviewLayout {
    Markdown { github: bool, split: bool },
    Literal,
    DiskMatch,
}

pub(crate) struct ReadingSnapshot {
    pub(crate) position: rune::ScrollPos,
    pub(crate) revision: u64,
    pub(crate) page: Option<usize>,
    pub(crate) layout: PreviewLayout,
    pub(crate) anchor: Option<rune::ScrollAnchor>,
}

pub(crate) struct Document {
    pub(crate) id: u64,
    pub(crate) pinned: bool,
    pub(crate) path: Option<PathBuf>,
    pub(crate) edit: TextEdit,
    pub(crate) saved: String,
    pub(crate) large: Option<LargeReader>,
    pub(crate) mode: Mode,
    pub(crate) split: f32,
    pub(crate) bom: bool,
    pub(crate) disk_changed: bool,
    pub(crate) draft_key: Option<nomder_core::drafts::Key>,
    pub(crate) recovered_title: Option<String>,
    pub(crate) untitled: Option<nomder_core::session::Untitled>,
    pub(crate) autosave_due: Option<Instant>,
    pub(crate) autosave_note: Option<String>,
    pub(crate) outline: Vec<Heading>,
    pub(crate) code_copy: CopyIndex,
    pub(crate) wrapped_code: HashSet<usize>,
    pub(crate) blocks: Vec<usize>,
    // Only long split documents need a separate snapshot. Autosave always
    // uses edit.text; all preview offsets refer to this snapshot's revision.
    preview_text: Option<String>,
    pub(crate) preview_revision: u64,
    preview_identity: u64,
    preview_pending: Option<(Instant, Instant)>,
    index_dirty: bool,
    pub(crate) scroll_sync: ScrollSync,
    pub(crate) reading_position: ReadingPosition,
    pub(crate) session_caret: Option<usize>,
    pub(crate) modified: Option<SystemTime>,
    pub(crate) len: u64,
}
impl Document {
    pub(crate) fn new(
        id: u64,
        path: Option<PathBuf>,
        source: String,
        modified: Option<SystemTime>,
        len: u64,
    ) -> Self {
        let (outline, blocks, code_copy) = markdown_index(&source);
        let mut edit = TextEdit::new(&source);
        edit.set_caret(0);
        Self {
            id,
            pinned: false,
            path,
            edit,
            saved: source,
            large: None,
            mode: Mode::Preview,
            split: 0.5,
            bom: false,
            disk_changed: false,
            draft_key: None,
            recovered_title: None,
            untitled: None,
            autosave_due: None,
            autosave_note: None,
            outline,
            code_copy,
            wrapped_code: HashSet::new(),
            blocks,
            preview_text: None,
            preview_revision: 0,
            preview_identity: NEXT_PREVIEW_ID.fetch_add(1, Ordering::Relaxed),
            preview_pending: None,
            index_dirty: false,
            scroll_sync: ScrollSync::default(),
            reading_position: ReadingPosition::default(),
            session_caret: None,
            modified,
            len,
        }
    }
    pub(crate) fn refresh_markdown(&mut self) {
        self.preview_revision = self.preview_revision.wrapping_add(1);
        (self.outline, self.blocks, self.code_copy) = markdown_index(&self.edit.text);
        self.wrapped_code.clear();
        self.scroll_sync.preview = Default::default();
        self.index_dirty = false;
        self.preview_pending = None;
        self.preview_text = (self.mode == Mode::Split
            && self.edit.text.len() >= WINDOWED_PREVIEW_BYTES)
            .then(|| self.edit.text.clone());
    }

    pub(crate) fn sync_mode(&mut self, mode: Mode) {
        let changed = self.mode != mode;
        self.mode = mode;
        if !mode.preview() {
            self.preview_pending = None;
            self.preview_text = None;
        } else if self.large.is_none() && (changed || self.index_dirty) {
            self.refresh_markdown();
        }
    }

    pub(crate) fn edit_preview(&mut self, now: Instant) -> Option<Duration> {
        self.index_dirty = true;
        match self.mode {
            Mode::Editor => None,
            Mode::Split if self.preview_text.is_some() => {
                let began = self.preview_pending.map_or(now, |(began, _)| began);
                let due = (now + PREVIEW_IDLE).min(began + PREVIEW_MAX_WAIT);
                self.preview_pending = Some((began, due));
                Some(due.saturating_duration_since(now))
            }
            _ => {
                self.refresh_markdown();
                None
            }
        }
    }

    pub(crate) fn stale_preview(&self) -> bool {
        self.preview_pending.is_some()
    }

    pub(crate) fn poll_preview(&mut self, now: Instant, tx: &mut rune::Tx) -> bool {
        let Some((_, due)) = self.preview_pending else {
            return false;
        };
        if now < due {
            tx.wake_after(due - now);
            return false;
        }
        self.refresh_markdown();
        true
    }

    pub(crate) fn from_disk(id: u64, path: PathBuf, disk: Disk) -> Self {
        let mut d = Self::new(id, Some(path), String::new(), disk.modified, disk.len);
        d.replace_disk(disk);
        d
    }

    pub(crate) fn replace_disk(&mut self, disk: Disk) {
        self.modified = disk.modified;
        self.len = disk.len;
        self.bom = disk.bom;
        self.disk_changed = false;
        self.preview_text = None;
        self.preview_pending = None;
        self.index_dirty = false;
        if let (Some(source), Some(first)) = (disk.source, disk.first_page) {
            use std::sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc};
            let source = Arc::new(source);
            let background = Arc::clone(&source);
            let (send, worker) = mpsc::channel();
            let cancel = Arc::new(AtomicBool::new(false));
            let stop = Arc::clone(&cancel);
            let queued = super::large_jobs::enqueue(move || {
                if stop.load(Ordering::Relaxed) { return; }
                let result = (|| {
                    let mut scan = background.scan()?;
                    let mut index = Vec::new();
                    while !stop.load(Ordering::Relaxed) {
                        let Some((page, _)) = scan.next_page()? else {
                            index.shrink_to_fit();
                            return Ok(index);
                        };
                        index.push(page);
                        if index.len() >= 70_000 {
                            return Err("Large-file page index exceeded its limit.".into());
                        }
                    }
                    Err("Index cancelled".into())
                })();
                let _ = send.send(result);
            });
            let (worker, index_error) = match queued {
                Ok(()) => (Some(worker), None),
                Err(error) => (None, Some(error)),
            };
            self.large = Some(LargeReader {
                pages: vec![first], source, text: disk.text,
                index_error, worker, cancel,
                current: 0, jump: TextEdit::new("1"), find: None, hit: None, reveal_hit: false,
            });
            self.saved = String::new();
            self.edit = TextEdit::new("");
            self.blocks = Vec::new();
            self.scroll_sync = ScrollSync::default();
            self.mode = Mode::Preview;
            self.refresh_page_outline();
        } else {
            self.large = None;
            self.saved = disk.text;
            self.edit = TextEdit::new(&self.saved);
            self.edit.set_caret(0);
            self.refresh_markdown();
        }
    }

    /// Mount one validated disk page without changing tab selection.
    pub(crate) fn load_reader_page(&mut self, page: usize) -> Result<(), String> {
        let reader = self.large.as_mut().ok_or("Not a paged document")?;
        let range = *reader.pages.get(page).ok_or("Page does not exist")?;
        reader.text = reader.source.read_page(range)?;
        reader.hit = None;
        reader.reveal_hit = false;
        reader.find = None;
        reader.current = page;
        reader.jump = TextEdit::new((page + 1).to_string());
        self.refresh_page_outline();
        Ok(())
    }

    pub(crate) fn replace_disk_preserving_position(&mut self, disk: Disk) {
        let caret = if self.mode.editor() && disk.len <= MAX_BYTES {
            let before = self.edit.text.get(..self.edit.focus).unwrap_or_default();
            let line = before.bytes().filter(|&b| b == b'\n').count();
            let column = before
                .rsplit_once('\n')
                .map_or(before.len(), |(_, tail)| tail.len());
            let mut start = 0;
            let mut size = 0;
            for (i, part) in disk.text.split_inclusive('\n').enumerate() {
                // Keep cursor out of LF and the CR in a CRLF line ending.
                size = part.trim_end_matches(['\r', '\n']).len();
                if i == line {
                    break;
                }
                start += part.len();
                if start == disk.text.len() {
                    size = 0;
                    break;
                }
            }
            Some(start + size.min(column))
        } else {
            None
        };
        self.replace_disk(disk);
        if let Some(caret) = caret {
            // set_caret also clamps to a valid UTF-8 boundary.
            self.edit.set_caret(caret);
        }
        // The scroll containers retain their document-id keys, so Rune can
        // preserve their existing viewport offsets, bounded by the new length.
    }

    pub(crate) fn disk_source(&self) -> &str {
        self.saved.as_str()
    }

    pub(crate) fn preview_source(&self) -> &str {
        self.large.as_ref().map_or(
            self.preview_text
                .as_deref()
                .unwrap_or(self.edit.text.as_str()),
            |r| r.text.as_str(),
        )
    }

    /// This same proof is needed by both the windowed view and Find.
    pub(crate) fn preview_identity(&self) -> u64 { self.preview_identity }

    pub(crate) fn preview_key(&self) -> Option<StreamSourceKey> {
        let len = self.preview_source().len();
        (self.large.is_none() && len >= WINDOWED_PREVIEW_BYTES && self.blocks.len() > 32)
            .then(|| StreamSourceKey::new(self.preview_identity, self.preview_revision, len))
    }

    pub(crate) fn literal_page(&self) -> bool {
        self.large
            .as_ref()
            .is_some_and(|r| r.pages[r.current].literal)
    }

    pub(crate) fn refresh_page_outline(&mut self) {
        self.preview_revision = self.preview_revision.wrapping_add(1);
        (self.outline, _, self.code_copy) = if self.literal_page() {
            (Vec::new(), Vec::new(), CopyIndex::default())
        } else {
            markdown_index(self.preview_source())
        };
        self.wrapped_code.clear();
    }

    pub(crate) fn dirty(&self) -> bool {
        self.large.is_none() && (self.edit.text != self.saved || self.recovered_title.is_some())
    }

    pub(crate) fn editable(&self) -> bool {
        self.large.is_none()
    }

    /// Flip a GFM task marker at `offset` (`[` of `[ ]` / `[x]` / `[~]`).
    pub(crate) fn toggle_task(&mut self, offset: usize, checked: bool) -> bool {
        if !self.editable() {
            return false;
        }
        let bytes = self.edit.text.as_bytes();
        if offset + 2 >= bytes.len() || bytes[offset] != b'[' || bytes[offset + 2] != b']' {
            return false;
        }
        if !matches!(bytes[offset + 1], b' ' | b'x' | b'X' | b'~') {
            return false;
        }
        let next = if checked { "x" } else { " " };
        if self.edit.text.get(offset + 1..offset + 2) == Some(next) {
            return false;
        }
        self.edit.set_selection(offset + 1, offset + 2);
        self.edit.insert(next);
        true
    }
    pub(crate) fn title(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| {
                if let Some(title) = &self.recovered_title {
                    return format!("Recovered – {title}");
                }
                if let Some(tab) = self.untitled {
                    return super::untitled::name(tab);
                }
                if self.saved == INTRO {
                    "Welcome.md".into()
                } else {
                    "Untitled.md".into()
                }
            })
    }
    pub(crate) fn key(&self) -> String {
        if let Some(r) = &self.large {
            format!("document-{}-page-{}", self.id, r.current)
        } else {
            format!("document-{}", self.id)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_split_preview_coalesces_while_live_editor_and_saved_text_are_independent() {
        let text = "A full paragraph with line breaks.\n\n".repeat(4_000);
        let mut d = Document::new(3, None, text.clone(), None, text.len() as u64);
        d.sync_mode(Mode::Split);
        let t = Instant::now();
        for i in 0..8 {
            d.edit.text.push_str(&format!("## New {i}\n\n"));
            d.edit_preview(t + Duration::from_millis(i * 40));
        }
        assert!(d.stale_preview());
        assert_eq!(d.preview_source(), text);
        assert!(d.outline.is_empty());
        assert!(d.dirty());
        assert_eq!(d.saved, text);
        d.sync_mode(Mode::Preview);
        assert!(!d.stale_preview());
        assert_eq!(d.preview_source(), d.edit.text);
        assert_eq!(d.outline.last().unwrap().title, "New 7");
    }

    #[test]
    fn editor_only_does_not_refresh_preview_metadata_until_preview_is_requested() {
        let mut d = Document::new(3, None, "# Before\n".into(), None, 9);
        d.sync_mode(Mode::Editor);
        d.edit.text = "# After\n".into();
        assert!(d.edit_preview(Instant::now()).is_none());
        assert_eq!(d.outline[0].title, "Before");
        d.sync_mode(Mode::Split);
        assert_eq!(d.outline[0].title, "After");
    }
}
