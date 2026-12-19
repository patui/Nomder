use super::{INTRO, Mode};
use nomder_core::outline::{Heading, headings};
use rune::TextEdit;
use std::{path::PathBuf, time::SystemTime};

pub(crate) struct Document {
    pub(crate) id: u64,
    pub(crate) path: Option<PathBuf>,
    pub(crate) edit: TextEdit,
    pub(crate) saved: String,
    pub(crate) mode: Mode,
    pub(crate) split: f32,
    pub(crate) bom: bool,
    pub(crate) disk_changed: bool,
    pub(crate) outline: Vec<Heading>,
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
        let mut edit = TextEdit::new(&source);
        edit.set_caret(0);
        Self {
            id,
            path,
            edit,
            saved: source,
            mode: Mode::Preview,
            split: 0.5,
            bom: false,
            disk_changed: false,
            outline,
            modified,
            len,
        }
    }
    pub(crate) fn dirty(&self) -> bool {
        self.edit.text != self.saved
    }
    pub(crate) fn title(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| {
                if self.saved == INTRO {
                    "Welcome.md".into()
                } else {
                    "Untitled.md".into()
                }
            })
    }
    pub(crate) fn key(&self) -> String {
        format!("document-{}", self.id)
    }
}
