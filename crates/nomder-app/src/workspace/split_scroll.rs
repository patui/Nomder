//! Per-tab split viewport and Markdown layout state.
use rune::ScrollPos;
use rune_kit::{CodeLayoutHandle, SourceAnchor};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
};

#[derive(Default)]
pub(crate) struct ScrollSync {
    pub(crate) source: CodeLayoutHandle,
    pub(crate) editor_reflow: Option<EditorReflow>,
    pub(crate) preview: Rc<PreviewGeometry>,
    pub(crate) positions: [ScrollPos; 2],
    /// Source byte of an Outline heading the Split editor pane still has to reveal
    /// because its wrapped layout had not settled when the heading was activated.
    pub(crate) outline_reveal: Option<usize>,
}

pub(crate) struct EditorReflow {
    pub(crate) anchor: Option<SourceAnchor>,
    pub(crate) fraction: f32,
}

#[derive(Default)]
pub(crate) struct PreviewGeometry {
    pub(crate) revision: Cell<u64>,
    pub(crate) content_y: Cell<Option<f32>>,
    pub(crate) block_y: RefCell<BTreeMap<BlockId, f32>>,
}

impl PreviewGeometry {
    pub(crate) fn clear(&self) {
        self.revision.set(0);
        self.content_y.set(None);
        self.block_y.borrow_mut().clear();
    }

    /// Ensure geometry entries belong to `revision`, discarding stale block
    /// coordinates from earlier document revisions before recording new ones.
    pub(crate) fn prepare_revision(&self, revision: u64) {
        if self.revision.get() != revision {
            self.revision.set(revision);
            self.content_y.set(None);
            self.block_y.borrow_mut().clear();
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum BlockId {
    Heading(usize),
    Body(usize),
}
