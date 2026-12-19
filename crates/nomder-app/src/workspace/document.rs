use super::split_scroll::ScrollSync;
use super::{INTRO, Mode};
use nomder_core::{
    files::{Disk, MAX_BYTES},
    outline::{Heading, headings, markdown_index},
    paging::Pages,
};
use rune::TextEdit;
use std::{
    path::PathBuf,
    time::{Duration, Instant, SystemTime},
};

pub(crate) const WINDOWED_PREVIEW_BYTES: usize = 64 * 1024;
const PREVIEW_IDLE: Duration = Duration::from_millis(90);
const PREVIEW_MAX_WAIT: Duration = Duration::from_millis(275);

pub(crate) struct LargeReader {
    pub(crate) pages: Pages,
    pub(crate) current: usize,
    pub(crate) jump: TextEdit,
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
    pub(crate) blocks: Vec<usize>,
    // Only long split documents need a separate snapshot. Autosave always
    // uses edit.text; all preview offsets refer to this snapshot's revision.
    preview_text: Option<String>,
    pub(crate) preview_revision: u64,
    preview_pending: Option<(Instant, Instant)>,
    index_dirty: bool,
    pub(crate) scroll_sync: ScrollSync,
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
        let (outline, blocks) = markdown_index(&source);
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
            blocks,
            preview_text: None,
            preview_revision: 0,
            preview_pending: None,
            index_dirty: false,
            scroll_sync: ScrollSync::default(),
            session_caret: None,
            modified,
            len,
        }
    }
    pub(crate) fn refresh_markdown(&mut self) {
        self.preview_revision = self.preview_revision.wrapping_add(1);
        (self.outline, self.blocks) = markdown_index(&self.edit.text);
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
        let page = self.large.as_ref().map_or(0, |r| r.current);
        self.modified = disk.modified;
        self.len = disk.len;
        self.bom = disk.bom;
        self.disk_changed = false;
        self.preview_text = None;
        self.preview_pending = None;
        self.index_dirty = false;
        if disk.len > MAX_BYTES {
            let pages = Pages::new(disk.text);
            let current = page.min(pages.count() - 1);
            self.large = Some(LargeReader {
                pages,
                current,
                jump: TextEdit::new((current + 1).to_string()),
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
        self.large
            .as_ref()
            .map_or(self.saved.as_str(), |r| r.pages.source())
    }

    pub(crate) fn preview_source(&self) -> &str {
        self.large.as_ref().map_or(
            self.preview_text
                .as_deref()
                .unwrap_or(self.edit.text.as_str()),
            |r| r.pages.page(r.current).0,
        )
    }

    pub(crate) fn literal_page(&self) -> bool {
        self.large
            .as_ref()
            .is_some_and(|r| r.pages.page(r.current).1)
    }

    pub(crate) fn refresh_page_outline(&mut self) {
        self.preview_revision = self.preview_revision.wrapping_add(1);
        self.outline = if self.literal_page() {
            Vec::new()
        } else {
            headings(self.preview_source())
        };
    }

    pub(crate) fn dirty(&self) -> bool {
        self.large.is_none() && (self.edit.text != self.saved || self.recovered_title.is_some())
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
