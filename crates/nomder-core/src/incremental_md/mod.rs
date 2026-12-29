//! Revision-bound incremental Markdown line/block index and visible-first scheduler (#223).
//!
//! Pure Rust with zero GUI dependencies. Tracks UTF-8 byte line offsets,
//! Markdown block-entry/exit states (fenced code blocks, YAML frontmatter,
//! blockquotes, lists, tables), dirty-line invalidation, semantic boundary
//! propagation fallback, and `(doc_id, revision, generation)` stale guards.
//!
//! Never modifies canonical source bytes, undo history, or modified state.

mod line_index;
mod scheduler;
mod tokenize;
#[cfg(test)]
mod tests;

pub use line_index::{
    DEFAULT_VIEWPORT_MARGIN,
    DocumentSpan, EditDelta, IncrementalMdIndex, LineEntry, StepBudget, UpdateReport,
    VisibleWindow,
};
pub use scheduler::{IncrementalScheduler, RevisionStamp, SchedulerStats};
pub use tokenize::{BlockState, FenceChar, LineBlockKind, LineSpan, LineTokenKind};

/// Scope of invalidation performed by an incremental update.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvalidationScope {
    /// Revision unchanged and no lines needed recomputation (scroll/resize cache hit).
    None,
    /// Localized edit whose exit block state matched the untouched suffix immediately.
    Local,
    /// Edit changed a semantic boundary (e.g. opening/closing a fence or frontmatter)
    /// and propagated downstream until convergence or EOF.
    Propagated,
    /// Full cold build or unhinted full-document reset.
    Full,
}

impl InvalidationScope {
    pub const fn code(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Local => "local",
            Self::Propagated => "propagated",
            Self::Full => "full",
        }
    }
}
