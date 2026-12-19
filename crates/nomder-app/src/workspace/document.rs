use super::split_scroll::ScrollSync;
use super::{INTRO, Mode};
use nomder_core::{
    files::{Disk, MAX_BYTES},
    outline::{Heading, block_starts, headings},
    paging::Pages,
};
use rune::TextEdit;
use std::{
    path::PathBuf,
    time::{Instant, SystemTime},
};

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
        let outline = headings(&source);
        let blocks = block_starts(&source);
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
            scroll_sync: ScrollSync::default(),
            session_caret: None,
            modified,
            len,
        }
    }
    pub(crate) fn refresh_markdown(&mut self) {
        self.outline = headings(&self.edit.text);
        self.blocks = block_starts(&self.edit.text);
        self.scroll_sync
            .retain_blocks(self.outline.len(), &self.blocks);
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

    pub(crate) fn disk_source(&self) -> &str {
        self.large
            .as_ref()
            .map_or(self.saved.as_str(), |r| r.pages.source())
    }

    pub(crate) fn preview_source(&self) -> &str {
        self.large
            .as_ref()
            .map_or(self.edit.text.as_str(), |r| r.pages.page(r.current).0)
    }

    pub(crate) fn literal_page(&self) -> bool {
        self.large
            .as_ref()
            .is_some_and(|r| r.pages.page(r.current).1)
    }

    pub(crate) fn refresh_page_outline(&mut self) {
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
