//! Per-tab split viewport and Markdown layout state.
use rune::ScrollPos;
use rune_kit::CodeLayoutHandle;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
};

#[derive(Default)]
pub(crate) struct ScrollSync {
    pub(crate) source: CodeLayoutHandle,
    pub(crate) preview: Rc<PreviewGeometry>,
    pub(crate) positions: [ScrollPos; 2],
}

#[derive(Default)]
pub(crate) struct PreviewGeometry {
    pub(crate) content_y: Cell<Option<f32>>,
    pub(crate) block_y: RefCell<BTreeMap<BlockId, f32>>,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum BlockId {
    Heading(usize),
    Body(usize),
}

impl ScrollSync {
    pub(crate) fn retain_blocks(&self, headings: usize, blocks: &[usize]) {
        self.preview.block_y.borrow_mut().retain(|id, _| match *id {
            BlockId::Heading(index) => index < headings,
            BlockId::Body(byte) => blocks.binary_search(&byte).is_ok(),
        });
    }
}
