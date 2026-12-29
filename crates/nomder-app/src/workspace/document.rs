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
    pub(crate) worker: Option<std::sync::mpsc::Receiver<IndexUpdate>>,
    pub(crate) cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub(crate) current: usize,
    pub(crate) jump: TextEdit,
    pub(crate) find: Option<DiskFind>,
    pub(crate) hit: Option<(String, u64)>,
    // Source Find's cursor is independent of the view used to show it.
    pub(super) continuous_find_cursor: Option<(String, u64)>,
    pub(super) find_request: u64,
    pub(crate) reveal_hit: bool,
    pub(crate) continuous: Option<super::continuous::Reading>,
}

pub(crate) enum IndexUpdate {
    Pages(Vec<Page>),
    Finished,
    Failed(String),
}

const INDEX_BATCH: usize = 64;
const MAX_INDEXED_PAGES: usize = 70_000;

type FindResponse = Result<Option<(usize, u64)>, String>;
pub(crate) struct DiskFind {
    pub(crate) query: String,
    inbox: std::sync::mpsc::Receiver<FindResponse>,
    waiting_for_page: Option<(usize, u64)>,
    pub(crate) stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
}
impl Drop for DiskFind {
    fn drop(&mut self) { self.stop.store(true, std::sync::atomic::Ordering::Relaxed); }
}
impl LargeReader {
    pub(crate) fn start_find(
        &mut self,
        query: &str,
        forward: bool,
        options: nomder_core::find_options::FindOptions,
    ) -> Result<(), String> {
        use std::sync::{Arc, atomic::AtomicBool, mpsc};
        if query.len() > nomder_core::paging::PAGE_BYTES {
            return Err("Search query is longer than one page".into());
        }
        if let Some(error) = &self.index_error { return Err(error.clone()); }
        let anchor = self.continuous_find_cursor.as_ref()
            .or(self.hit.as_ref())
            .filter(|(q, _)| q == query)
            .map(|(_, offset)| *offset);
        self.find_request = self.find_request.wrapping_add(1);
        self.find = None;
        let (sender, inbox) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let token = Arc::clone(&stop);
        let source = Arc::clone(&self.source);
        let input = query.to_owned();
        // A complete index of this snapshot lets Find skip page planning (#222).
        let index = (self.worker.is_none() && self.index_error.is_none()).then(|| self.pages.clone());
        super::large_jobs::enqueue_find(move || {
            if !token.load(std::sync::atomic::Ordering::Relaxed) {
                let _ = sender.send(super::large_diag::timed_find(&source, index.as_deref(), &input, anchor, forward, &token, options));
            }
        })?;
        self.find = Some(DiskFind { query: query.to_owned(), inbox, stop, waiting_for_page: None });
        Ok(())
    }

    pub(crate) fn invalidate_disk_find(&mut self) {
        self.find_request = self.find_request.wrapping_add(1);
        self.find = None;
        self.continuous_find_cursor = None;
    }

    pub(crate) fn is_continuous_find_cursor(&self, query: &str, byte: u64) -> bool {
        self.continuous_find_cursor.as_ref()
            .is_some_and(|(current, offset)| current == query && *offset == byte)
    }

    pub(crate) fn clear_inactive_continuous_find_cursor(&mut self, query: Option<&str>) -> bool {
        if self.continuous_find_cursor.as_ref()
            .is_some_and(|(current, _)| query != Some(current.as_str()))
        {
            self.continuous_find_cursor = None;
            true
        } else {
            false
        }
    }

    /// Extend the known page prefix without waiting for the entire file.
    pub(crate) fn poll_index(&mut self) -> Result<bool, String> {
        use std::sync::mpsc::TryRecvError;
        let Some(inbox) = &self.worker else { return Ok(false) };
        let old_count = self.pages.len();
        let completion = loop {
            match inbox.try_recv() {
                Ok(IndexUpdate::Pages(batch)) => self.pages.extend(batch),
                Ok(IndexUpdate::Finished) => break Ok(()),
                Ok(IndexUpdate::Failed(error)) => break Err(error),
                Err(TryRecvError::Disconnected) => break Err("Page indexing interrupted".into()),
                // Only the navigation controls at the end of the known prefix
                // change while the counter still reads "Indexing…".
                Err(TryRecvError::Empty) => {
                    return Ok(old_count < self.pages.len() && self.current + 1 == old_count);
                }
            }
        };
        self.worker = None;
        self.index_error = completion.as_ref().err().cloned();
        completion.map(|()| true)
    }

    /// Page reads verify the file’s snapshot; also check the actual visible
    /// portion before highlighting it. Matches may span a page boundary.
    pub(crate) fn page_has_hit_prefix(
        &self,
        offset: u64,
        query: &str,
        options: nomder_core::find_options::FindOptions,
    ) -> bool {
        let Some(start) = self.pages.get(self.current)
            .and_then(|page| offset.checked_sub(page.start))
            .and_then(|relative| usize::try_from(relative).ok()) else { return false };
        let Some(tail) = self.text.get(start..) else { return false };
        let visible = tail.len().min(query.len());
        if visible == 0 {
            return false;
        }
        let (tail, query) = (&tail.as_bytes()[..visible], &query.as_bytes()[..visible]);
        if options.match_case { tail == query } else { tail.eq_ignore_ascii_case(query) }
    }

    /// An uncovered hit waits for its page metadata, not for the whole index.
    /// Confirm independently derived coordinates before navigation.
    pub(crate) fn poll_find(&mut self) -> Option<FindResponse> {
        use std::sync::mpsc::TryRecvError;
        let f = self.find.as_mut()?;
        let hit = if let Some(hit) = f.waiting_for_page.take() {
            hit
        } else {
            match f.inbox.try_recv() {
                Ok(Ok(Some(hit))) => hit,
                Ok(result) => return Some(result),
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => return Some(Err("Search interrupted".into())),
            }
        };
        match self.pages.get(hit.0) {
            Some(page) if page.start <= hit.1 && hit.1 < page.end => Some(Ok(Some(hit))),
            None if self.worker.is_some() => {
                f.waiting_for_page = Some(hit);
                None
            }
            _ => Some(Err(self.index_error.clone().unwrap_or_else(|| "Search result no longer matches this file. Reload and retry.".into()))),
        }
    }
}
impl Drop for LargeReader {
    fn drop(&mut self) { self.cancel.store(true, std::sync::atomic::Ordering::Relaxed); }
}

#[derive(Default)]
pub(crate) struct ReadingPosition {
    // Whole logical points for the mounted preview, indexed by full/split.
    pub(crate) body_widths: [Option<u32>; 2],
    pub(crate) snapshot: Option<ReadingSnapshot>,
    pub(crate) needs_restore: bool,
    pub(crate) session: Option<nomder_core::session::Reading>,
    pub(crate) continuous: Option<nomder_core::continuous_bookmark::Bookmark>,
    pub(crate) resume_continuous: bool,
    // The outline marker is bound to the same document revision and optional continuous epoch.
    pub(crate) outline_heading: Option<(u64,Option<u64>,usize)>,
    pub(crate) outline_follow: bool,
    pub(crate) pending_reload: Option<super::reload_anchor::PendingReloadRestore>,
    pub(crate) pre_error_anchor: Option<super::reload_anchor::CapturedReloadAnchor>,
    /// Outline panel enhancements (#102): per-document filter text (memory only),
    /// cached match list, and panel-follow suspension state.
    pub(crate) outline_ui: OutlineUi,
}

/// In-memory Outline panel state for one document (#102). Never persisted.
#[derive(Default)]
pub(crate) struct OutlineUi {
    pub(crate) filter: rune::TextEdit,
    /// Matches for `(preview_revision, epoch, query)`; recomputed only when that key changes.
    pub(crate) matches: std::cell::RefCell<Option<(u64, Option<u64>, String, Vec<usize>)>>,
    /// Bumped whenever the visible row set changes, so virtual rows rebuild.
    pub(crate) filter_generation: u64,
    /// The user scrolled the Outline panel directly; cleared by the next reading scroll.
    pub(crate) user_scrolled: bool,
    /// Last panel scroll offset and viewport height, for visibility checks.
    pub(crate) panel: Option<(f32, f32)>,
    /// Displayed row the panel last followed.
    pub(crate) followed: Option<(u64, Option<u64>, usize)>,
    /// A reading scroll happened; the panel layout decides whether to follow.
    pub(crate) follow_request: Option<&'static str>,
    /// Last logged active heading `(revision, epoch, index)`.
    pub(crate) logged_active: Option<(u64, Option<u64>, usize)>,
    /// Jump awaiting observed placement: `(revision, epoch, index, input, filtered)`.
    pub(crate) pending_jump: Option<(u64, Option<u64>, usize, &'static str, bool)>,
}

impl ReadingPosition {
    pub(crate) fn cancel_continuous(&mut self) {
        self.continuous = None;
        self.resume_continuous = false;
    }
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
    pub(crate) typography: u64,
    pub(crate) body_width: Option<u32>,
    pub(crate) anchor: Option<rune::ScrollAnchor>,
}

pub(crate) struct Document {
    pub(crate) id: u64,
    pub(crate) pinned: bool,
    pub(crate) path: Option<PathBuf>,
    /// A lexical session path has not been probed or resolved into a disk file.
    pub(super) resolve_on_activate: bool,
    pub(crate) live: Option<super::live_edit::Surface>,
    edit: Option<Box<TextEdit>>,
    dormant_caret: u32,
    pub(super) residency: super::residency::DocumentResidency,
    pub(crate) saved: String,
    pub(crate) large: Option<LargeReader>,
    pub(crate) mode: Mode,
    /// Live Edit fell back to Source because its projection was unavailable (#82 safety escape).
    pub(crate) live_source_fallback: bool,
    pub(crate) split: f32,
    pub(crate) bom: bool,
    pub(crate) disk_changed: bool,
    pub(super) continuous_requested: bool,
    pub(crate) draft_key: Option<nomder_core::drafts::Key>,
    pub(crate) recovered_title: Option<String>,
    pub(crate) untitled: Option<nomder_core::session::Untitled>,
    pub(crate) autosave_due: Option<Instant>,
    pub(crate) autosave_note: Option<String>,
    pub(crate) outline: Vec<Heading>,
    pub(crate) code_copy: CopyIndex,
    pub(crate) code_blocks: crate::ui::code_fold::BlockState,
    pub(crate) blocks: Vec<usize>,
    // Only long split documents need a separate snapshot. Autosave always
    // uses edit.text; all preview offsets refer to this snapshot's revision.
    pub(super) preview_text: Option<String>,
    pub(crate) preview_revision: u64,
    preview_identity: u64,
    pub(super) preview_pending: Option<(Instant, Instant)>,
    pub(super) index_dirty: bool,
    pub(crate) scroll_sync: ScrollSync,
    pub(crate) reading_position: ReadingPosition,
    pub(crate) view_anchor: super::view_anchor::ViewAnchorState,
    pub(crate) session_caret: Option<usize>,
    pub(crate) modified: Option<SystemTime>,
    pub(crate) len: u64,
    pub(super) last_refresh_failure: Option<(&'static str, bool)>,
}
#[cfg(test)]
std::thread_local! { pub(crate) static DISK_HYDRATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

impl Document {
    pub(crate) fn new(
        id: u64,
        path: Option<PathBuf>,
        source: String,
        modified: Option<SystemTime>,
        len: u64,
    ) -> Self {
        let mut edit = TextEdit::new(&source);
        edit.set_caret(0);
        Self::with_editor(id, path, source, Some(Box::new(edit)), modified, len)
    }

    pub(super) fn dormant(id: u64, path: PathBuf) -> Self {
        Self::with_editor(id, Some(path), String::new(), None, None, 0)
    }

    pub(super) fn deferred_path(id: u64, path: PathBuf) -> Self {
        let mut doc = Self::dormant(id, path);
        doc.resolve_on_activate = true;
        doc
    }

    fn with_editor(
        id: u64,
        path: Option<PathBuf>,
        source: String,
        edit: Option<Box<TextEdit>>,
        modified: Option<SystemTime>,
        len: u64,
    ) -> Self {
        let (outline, blocks, code_copy) = if edit.is_some() {
            markdown_index(&source)
        } else {
            (Vec::new(), Vec::new(), CopyIndex::default())
        };
        Self {
            id,
            pinned: false,
            path,
            resolve_on_activate: false,
            edit,
            live: None,
            dormant_caret: 0,
            residency: Default::default(),
            saved: source,
            large: None,
            mode: Mode::Preview,
            live_source_fallback: false,
            split: 0.5,
            bom: false,
            disk_changed: false,
            continuous_requested: false,
            draft_key: None,
            recovered_title: None,
            untitled: None,
            autosave_due: None,
            autosave_note: None,
            outline,
            code_copy,
            code_blocks: Default::default(),
            blocks,
            preview_text: None,
            preview_revision: 0,
            preview_identity: NEXT_PREVIEW_ID.fetch_add(1, Ordering::Relaxed),
            preview_pending: None,
            index_dirty: false,
            scroll_sync: ScrollSync::default(),
            reading_position: ReadingPosition::default(),
            view_anchor: super::view_anchor::ViewAnchorState::default(),
            session_caret: None,
            modified,
            len,
            last_refresh_failure: None,
        }
    }
    pub(crate) fn resident(&self) -> bool {
        self.edit.is_some()
    }
    pub(crate) fn editor(&self) -> &TextEdit {
        self.edit.as_deref().expect("an editor requires a resident document")
    }
    pub(crate) fn editor_mut(&mut self) -> &mut TextEdit {
        self.loaded_editor_mut().expect("an editor requires a resident document")
    }
    pub(crate) fn loaded_editor_mut(&mut self) -> Option<&mut TextEdit> {
        self.edit.as_deref_mut()
    }

    pub(super) fn mark_editor_saved(&mut self) {
        let edit = self.edit.as_deref().expect("saving requires a resident document");
        self.saved.clone_from(&edit.text);
    }

    pub(crate) fn replace_editor(&mut self, edit: TextEdit) {
        self.edit = Some(Box::new(edit));
    }

    pub(super) fn saved_caret(&self) -> u32 {
        self.edit.as_deref().map_or(self.dormant_caret, |e| e.focus as u32)
    }

    pub(super) fn set_saved_caret(&mut self, caret: u32) {
        if let Some(edit) = self.edit.as_deref_mut() {
            edit.set_caret(caret as usize);
            self.session_caret = (edit.focus > 0).then_some(edit.focus);
        } else {
            self.dormant_caret = caret;
        }
    }

    pub(super) fn hydrate(&mut self, disk: Disk) {
        debug_assert!(!self.resident() && self.path.is_some());
        #[cfg(test)]
        DISK_HYDRATIONS.with(|count| count.set(count.get() + 1));
        let caret = self.dormant_caret;
        self.replace_disk(disk);
        if self.editable() {
            self.set_saved_caret(caret);
        }
        self.dormant_caret = 0;
    }

    pub(super) fn estimated_body_bytes(&self) -> usize {
        self.editor().text.capacity()
            + self.saved.capacity()
            + self.preview_text.as_ref().map_or(0, String::capacity)
            + self.blocks.capacity() * std::mem::size_of::<usize>()
            + self.outline.capacity() * std::mem::size_of::<Heading>()
            + self.outline.iter().map(|h| h.title.capacity()).sum::<usize>()
            + std::mem::size_of::<TextEdit>()
    }

    pub(super) fn sleep_preview(&mut self, reading: Option<nomder_core::session::Reading>) -> bool {
        debug_assert!(self.editable() && !self.dirty() && !self.editor().has_history());
        self.dormant_caret = self.saved_caret();
        self.edit = None;
        let retired = (std::mem::take(&mut self.saved), self.preview_text.take(), std::mem::take(&mut self.outline), std::mem::take(&mut self.blocks), std::mem::take(&mut self.code_copy));
        self.preview_pending = None;
        self.index_dirty = false;
        self.code_blocks.clear();
        self.scroll_sync = ScrollSync::default();
        self.reading_position = ReadingPosition { session: reading, ..Default::default() };
        self.view_anchor.reset_for_reload();
        self.session_caret = None;
        super::large_jobs::enqueue_dispose(move || drop(retired))
    }

    pub(crate) fn refresh_markdown(&mut self) {
        self.code_blocks.clear();
        self.preview_revision = self.preview_revision.wrapping_add(1);
        (self.outline, self.blocks, self.code_copy) = markdown_index(&self.editor().text);
        self.scroll_sync.preview = Default::default();
        self.index_dirty = false;
        self.preview_pending = None;
        self.preview_text = (self.mode == Mode::Split
            && self.editor().text.len() >= WINDOWED_PREVIEW_BYTES)
            .then(|| self.editor().text.clone());
    }

    pub(crate) fn sync_mode(&mut self, mode: Mode) {
        let from = self.mode;
        let changed = from != mode;
        if changed {
            super::view_anchor::prepare_mode_switch(self, from, mode);
        }
        self.residency.was_editor |= from.editor() || mode.editor();
        self.mode = mode;
        self.sync_live();
        // Sleeping tab: record the mode only; hydration rebuilds the index (#82).
        if !self.resident() { self.preview_pending = None; return; }
        if !mode.preview() {
            self.preview_pending = None;
            self.preview_text = None;
            if mode == Mode::Live && self.large.is_none() && (changed || self.index_dirty) {
                self.refresh_markdown();
            }
        } else if self.large.is_none() && (changed || self.index_dirty) {
            // Switching layout can advance the preview revision without an edit.
            // Do not let a changed source inherit old block ordinals.
            let same_source_blocks = (!self.index_dirty)
                .then(|| (self.preview_revision, std::mem::take(&mut self.code_blocks)));
            self.refresh_markdown();
            if let Some((revision, mut blocks)) = same_source_blocks {
                blocks.retag_same_source(revision, self.preview_revision);
                self.code_blocks = blocks;
                // Block keys are source bytes/heading ordinals, unchanged by a layout-only
                // revision bump. Keep the saved reading anchor valid for the new layout.
                if let Some(snapshot) = &mut self.reading_position.snapshot
                    && snapshot.revision == revision
                {
                    snapshot.revision = self.preview_revision;
                }
            }
        }
    }

    pub(crate) fn edit_preview(&mut self, now: Instant) -> Option<Duration> {
        self.index_dirty = true;
        match self.mode {
            Mode::Live => {
                if self.large.is_none() {
                    self.refresh_markdown();
                }
                None
            }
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
        Self::from_disk_with_continuous(id, path, disk, false)
    }

    pub(super) fn from_disk_with_continuous(id: u64, path: PathBuf, disk: Disk, enabled: bool) -> Self {
        #[cfg(test)]
        DISK_HYDRATIONS.with(|count| count.set(count.get() + 1));
        let mut d = Self::new(id, Some(path), String::new(), disk.modified, disk.len);
        d.continuous_requested = enabled;
        d.replace_disk(disk);
        d
    }

    pub(crate) fn replace_disk(&mut self, disk: Disk) {
        // Reload always starts a new reader generation. Initial hydration can
        // keep a bookmark only when the newly opened source matches exactly.
        if self.resident()
            || self.reading_position.continuous.is_some_and(|saved| {
                !saved.matches(disk.source.as_ref().and_then(|source| source.bookmark_revision()))
            })
        {
            self.reading_position.cancel_continuous();
        }
        self.modified = disk.modified;
        self.len = disk.len;
        self.bom = disk.bom;
        self.disk_changed = false;
        self.last_refresh_failure = None;
        self.reading_position.pending_reload = None;
        self.reading_position.pre_error_anchor = None;
        self.view_anchor.reset_for_reload();
        self.scroll_sync.preview.clear();
        self.preview_text = None;
        self.preview_pending = None;
        self.index_dirty = false;
        if let (Some(source), Some(first)) = (disk.source, disk.first_page) {
            use std::sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc};
            let source = Arc::new(source);
            let background = Arc::clone(&source);
            let (continuous, mut semantic) = if self.continuous_requested {
                let (reading, collector) = super::continuous::Reading::for_source(&source);
                (Some(reading), Some(collector))
            } else {
                (None, None)
            };
            let (size, semantic_on) = (source.len(), semantic.is_some());
            let (send, worker) = mpsc::channel();
            let cancel = Arc::new(AtomicBool::new(false));
            let stop = Arc::clone(&cancel);
            let queued = super::large_jobs::enqueue_index(move || {
                if stop.load(Ordering::Relaxed) { return; }
                let (started, mut count) = (std::time::Instant::now(), 1);
                let result = (|| {
                    let mut scan = background.scan()?;
                    // The first page is already available on the UI thread.
                    let Some((first, text)) = scan.next_page_ref()? else { return Ok(()) };
                    if let Some(plan) = &mut semantic {
                        plan.feed(first, text);
                    }
                    let mut pages = Vec::with_capacity(INDEX_BATCH);
                    while !stop.load(Ordering::Relaxed) {
                        let Some((page, text)) = scan.next_page_ref()? else {
                            if !pages.is_empty() { let _ = send.send(IndexUpdate::Pages(pages)); }
                            return Ok(());
                        };
                        count += 1;
                        if count >= MAX_INDEXED_PAGES {
                            return Err("Large-file page index exceeded its limit.".into());
                        }
                        if let Some(plan) = &mut semantic {
                            plan.feed(page, text);
                        }
                        pages.push(page);
                        if pages.len() == INDEX_BATCH {
                            let batch = std::mem::replace(&mut pages, Vec::with_capacity(INDEX_BATCH));
                            if send.send(IndexUpdate::Pages(batch)).is_err() { return Ok(()); }
                        }
                    }
                    Ok(())
                })();
                super::large_diag::index_finished(size, started, count, &result, stop.load(Ordering::Relaxed), semantic_on);
                if !stop.load(Ordering::Relaxed) {
                    let complete = result.is_ok();
                    let update = match result {
                        Ok(()) => IndexUpdate::Finished,
                        Err(error) => IndexUpdate::Failed(error),
                    };
                    // Notify the existing paging lane first. Optional semantics
                    // cannot hold the page counter or source Find hostage.
                    if send.send(update).is_ok()
                        && let Some(plan) = semantic.take()
                    {
                        plan.finish(complete);
                    }
                }
            });
            let (worker, index_error) = match queued {
                Ok(()) => (Some(worker), None),
                Err(error) => (None, Some(error)),
            };
            self.large = Some(LargeReader {
                pages: vec![first], source, text: disk.text,
                index_error, worker, cancel,
                current: 0, jump: TextEdit::new("1"), find: None, hit: None, reveal_hit: false,
                continuous_find_cursor: None, find_request: 0, continuous,
            });
            self.saved = String::new();
            self.replace_editor(TextEdit::new(""));
            self.blocks = Vec::new();
            self.scroll_sync = ScrollSync::default();
            self.mode = Mode::Preview;
            self.refresh_page_outline();
        } else {
            self.large = None;
            self.saved = disk.text;
            self.replace_editor(TextEdit::new(&self.saved));
            self.editor_mut().set_caret(0);
            self.refresh_markdown();
        }
    }

    /// Mount one validated disk page without changing tab selection.
    pub(crate) fn load_reader_page(&mut self, page: usize) -> Result<(), String> {
        let reader = self.large.as_mut().ok_or("Not a paged document")?;
        let range = *reader.pages.get(page).ok_or("Page does not exist")?;
        reader.text = reader.source.read_page(range)?;
        if let Some(continuous) = &mut reader.continuous {
            continuous.engine.clear();
        }
        reader.hit = None;
        reader.reveal_hit = false;
        reader.invalidate_disk_find();
        reader.current = page;
        reader.jump = TextEdit::new((page + 1).to_string());
        self.scroll_sync.preview.clear();
        self.refresh_page_outline();
        if !self.reading_position.pending_reload.as_ref().is_some_and(|p| p.target_page_pending)
            && let Some(pending) = self.reading_position.pending_reload.take()
        {
            super::reload_anchor::log_preview_reload_anchor(
                pending.captured.kind,
                pending.method,
                super::reload_anchor::RestoreOutcome::NotObserved,
                super::reload_anchor::preview_tier(self),
                pending.active_at_reload,
                pending.captured.old_byte,
                pending.target_byte,
                pending.reload_started_at.elapsed().as_millis() as u64,
            );
        }
        Ok(())
    }

    pub(crate) fn replace_disk_preserving_position(&mut self, disk: Disk) {
        self.replace_disk_preserving_position_for(disk, true);
    }

    pub(crate) fn replace_disk_preserving_position_for(&mut self, disk: Disk, active: bool) {
        use super::reload_anchor::{self, CaptureKind, PendingReloadRestore, RelocationMethod, RestoreOutcome};

        let reload_started_at = Instant::now();
        let caret = if self.mode.editor() && disk.len <= MAX_BYTES {
            let before = self.editor().text.get(..self.editor().focus).unwrap_or_default();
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

        let old_source = self.large.is_none().then(|| self.preview_source().to_owned());
        let old_len = self.large.as_ref().map_or(
            old_source.as_ref().map_or(0, |s| s.len() as u64),
            |r| r.source.len(),
        );
        let old_continuous = self.reading_position.continuous;
        // Coalesce burst reloads and recover anchors captured before a transient
        // delete/unreadable error rather than overwriting with an unsettled state.
        let captured = self
            .reading_position
            .pending_reload
            .take()
            .map(|p| p.captured)
            .or_else(|| self.reading_position.pre_error_anchor.take())
            .unwrap_or_else(|| reload_anchor::capture(self));

        self.replace_disk(disk);
        if let Some(caret) = caret {
            // set_caret also clamps to a valid UTF-8 boundary.
            self.editor_mut().set_caret(caret);
        }

        if !self.mode.preview() && self.large.is_none() {
            return;
        }

        if captured.kind == CaptureKind::None {
            reload_anchor::log_preview_reload_anchor(
                CaptureKind::None,
                RelocationMethod::SameBytes,
                RestoreOutcome::Restored,
                reload_anchor::preview_tier(self),
                active,
                0,
                0,
                reload_started_at.elapsed().as_millis() as u64,
            );
            return;
        }

        if let Some(reader) = &self.large {
            let (target_byte, method) =
                reload_anchor::relocate_large(old_len, &reader.source, &captured);
            if let Some(bm) = old_continuous
                && let Some(rev) = reader.source.bookmark_revision()
                && let Some(remapped) = nomder_core::continuous_bookmark::Bookmark::new(
                    rev,
                    target_byte,
                    bm.local_offset(),
                )
            {
                self.reading_position.continuous = Some(remapped);
                self.reading_position.resume_continuous = true;
            }
            let first = reader.pages[0];
            let target_page_pending = !(first.start <= target_byte && target_byte < first.end);
            self.reading_position.pending_reload = Some(PendingReloadRestore {
                fallback_scroll_y: captured.scroll_offset,
                scroll_x: captured.scroll_x,
                local_offset: captured.local_offset,
                captured,
                target_revision: self.preview_revision,
                target_byte,
                method,
                target_page_pending,
                issued: false,
                expected_scroll_y: None,
                reload_started_at,
                active_at_reload: active,
                attempts: 0,
            });
            self.reading_position.needs_restore = false;
        } else {
            let (target_byte, local_offset, method) = reload_anchor::relocate_editable(
                old_source.as_deref(),
                self.preview_source(),
                &self.blocks,
                &self.outline,
                &captured,
            );
            self.reading_position.pending_reload = Some(PendingReloadRestore {
                fallback_scroll_y: captured.scroll_offset,
                scroll_x: captured.scroll_x,
                captured,
                target_revision: self.preview_revision,
                target_byte,
                local_offset,
                method,
                target_page_pending: false,
                issued: false,
                expected_scroll_y: None,
                reload_started_at,
                active_at_reload: active,
                attempts: 0,
            });
            self.reading_position.needs_restore = false;
        }
    }

    pub(crate) fn disk_source(&self) -> &str {
        self.saved.as_str()
    }

    pub(crate) fn preview_source(&self) -> &str {
        self.large.as_ref().map_or(
            self.preview_text
                .as_deref()
                .unwrap_or(self.editor().text.as_str()),
            |r| r.text.as_str(),
        )
    }

    /// This same proof is needed by both the windowed view and Find.
    pub(crate) fn preview_identity(&self) -> u64 { self.preview_identity }

    pub(crate) fn preview_key(&self) -> Option<StreamSourceKey> {
        let len = nomder_core::frontmatter::split(self.preview_source()).body.len();
        (self.large.is_none() && len >= WINDOWED_PREVIEW_BYTES && self.blocks.len() > 32)
            .then(|| StreamSourceKey::new(self.preview_identity, self.preview_revision, len))
    }

    pub(crate) fn literal_page(&self) -> bool {
        self.large
            .as_ref()
            .is_some_and(|r| r.pages[r.current].literal)
    }

    pub(crate) fn refresh_page_outline(&mut self) {
        self.code_blocks.clear();
        self.preview_revision = self.preview_revision.wrapping_add(1);
        (self.outline, _, self.code_copy) = if self.literal_page() {
            (Vec::new(), Vec::new(), CopyIndex::default())
        } else {
            markdown_index(self.preview_source())
        };
    }

    pub(crate) fn has_disk_conflict(&self) -> bool {
        self.disk_changed && self.path.is_some() && self.dirty()
    }

    pub(crate) fn dirty(&self) -> bool {
        self.editable() && (self.editor().text != self.saved || self.recovered_title.is_some())
    }

    pub(crate) fn editable(&self) -> bool {
        self.resident() && self.large.is_none()
    }

    /// Flip a GFM task marker at `offset` (`[` of `[ ]` / `[x]` / `[~]`).
    pub(crate) fn toggle_task(&mut self, offset: usize, checked: bool) -> bool {
        if !self.editable() {
            return false;
        }
        let bytes = self.editor().text.as_bytes();
        if offset + 2 >= bytes.len() || bytes[offset] != b'[' || bytes[offset + 2] != b']' {
            return false;
        }
        if !matches!(bytes[offset + 1], b' ' | b'x' | b'X' | b'~') {
            return false;
        }
        let next = if checked { "x" } else { " " };
        if self.editor().text.get(offset + 1..offset + 2) == Some(next) {
            return false;
        }
        self.editor_mut().set_selection(offset + 1, offset + 2);
        self.editor_mut().insert(next);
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
    fn large_find_defers_uncovered_hit_then_validates_exact_page_range() {
        use std::sync::{Arc, atomic::AtomicBool, mpsc};
        let fixture = crate::menu_tests::Fixture::new();
        let prefix = "# Section\n\nParagraph.\n\n".repeat(4096);
        let path = fixture.file("indexed-prefix.md", &prefix);
        let source = Arc::new(Source::open(&path).unwrap());
        let first = source.first().unwrap();
        let mut scan = source.scan().unwrap();
        scan.next_page().unwrap();
        let (second, _) = scan.next_page().unwrap().unwrap();
        drop(scan);
        let (index_tx, index_rx) = mpsc::channel();
        let mut reader = LargeReader {
            pages: vec![first.0], source, text: first.1, index_error: None,
            worker: Some(index_rx), cancel: Arc::new(AtomicBool::new(false)),
            current: 0, jump: TextEdit::new("1"), find: None, hit: None, reveal_hit: false,
            continuous_find_cursor: None, find_request: 0, continuous: None,
        };
        let request = |reader: &mut LargeReader, position| {
            let (tx, inbox) = mpsc::channel();
            tx.send(Ok(Some((1, position)))).unwrap();
            reader.find = Some(DiskFind {
                query: "marker".into(), inbox, waiting_for_page: None,
                stop: Arc::new(AtomicBool::new(false)),
            });
        };
        request(&mut reader, second.start);
        assert!(reader.poll_find().is_none(), "uncovered hit must not navigate");
        index_tx.send(IndexUpdate::Pages(vec![second])).unwrap_or_else(|_| panic!("index receiver went away"));
        reader.poll_index().unwrap();
        assert_eq!(reader.poll_find().unwrap().unwrap(), Some((1, second.start)));
        assert!(reader.worker.is_some(), "matching an indexed page must not wait for EOF");

        request(&mut reader, second.end);
        assert!(reader.poll_find().unwrap().unwrap_err().contains("no longer matches"));
    }

    #[test]
    fn long_split_preview_coalesces_while_live_editor_and_saved_text_are_independent() {
        let text = "A full paragraph with line breaks.\n\n".repeat(4_000);
        let mut d = Document::new(3, None, text.clone(), None, text.len() as u64);
        d.sync_mode(Mode::Split);
        let t = Instant::now();
        for i in 0..8 {
            d.editor_mut().text.push_str(&format!("## New {i}\n\n"));
            d.edit_preview(t + Duration::from_millis(i * 40));
        }
        assert!(d.stale_preview());
        assert_eq!(d.preview_source(), text);
        assert!(d.outline.is_empty());
        assert!(d.dirty());
        assert_eq!(d.saved, text);
        d.sync_mode(Mode::Preview);
        assert!(!d.stale_preview());
        assert_eq!(d.preview_source(), d.editor().text);
        assert_eq!(d.outline.last().unwrap().title, "New 7");
    }

    #[test]
    fn editor_only_does_not_refresh_preview_metadata_until_preview_is_requested() {
        let mut d = Document::new(3, None, "# Before\n".into(), None, 9);
        d.sync_mode(Mode::Editor);
        d.editor_mut().text = "# After\n".into();
        assert!(d.edit_preview(Instant::now()).is_none());
        assert_eq!(d.outline[0].title, "Before");
        d.sync_mode(Mode::Split);
        assert_eq!(d.outline[0].title, "After");
    }
}
