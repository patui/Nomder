//! Right-edge exit from concealed inline spans.
//!
//! A collapsed caret at the visible right boundary of a concealed inline span
//! (bold, italic, strikethrough, inline code, link) maps to the source offset
//! just before the closing delimiter, so typing inherits the formatted run.
//! Whitespace typed there would land inside the span: `**text **` stops being
//! bold under CommonMark, while `[text ](url)` and `` `code ` `` silently grow
//! the label or code. Whitespace typed at that boundary is therefore inserted
//! after every closing delimiter that ends at the same visible boundary, so the
//! user leaves the span (and enclosing spans that end there) naturally.
use super::Projection;

/// True when `insert` is non-empty horizontal whitespace only.
pub(super) fn is_exit_whitespace(insert: &str) -> bool {
    !insert.is_empty()
        && insert
            .chars()
            .all(|c| c.is_whitespace() && c != '\n' && c != '\r')
}

fn exit_after_closes<'a>(
    closes: impl Iterator<Item = &'a std::ops::Range<usize>> + Clone,
    count: usize,
    at: usize,
) -> usize {
    let mut end = at;
    // Each step consumes at least one closing delimiter, so the walk is
    // bounded by the number of inline marks.
    for _ in 0..=count {
        let Some(next) = closes
            .clone()
            .filter(|c| c.start == end && c.end > end)
            .map(|c| c.end)
            .max()
        else {
            break;
        };
        end = next;
    }
    end
}

impl super::inline_map::InlineMap {
    /// Cell-local equivalent of [`Projection::inline_right_edge_exit`].
    pub(super) fn right_edge_exit(&self, at: usize) -> usize {
        exit_after_closes(self.marks.iter().map(|m| &m.close), self.marks.len(), at)
    }
}

impl Projection {
    /// Source offset just after the closing delimiters of every concealed
    /// inline span whose content ends exactly at `at`, or `at` itself when
    /// `at` is not the right content edge of such a span.
    pub(super) fn inline_right_edge_exit(&self, at: usize) -> usize {
        exit_after_closes(
            self.inline_marks.iter().map(|m| &m.close),
            self.inline_marks.len(),
            at,
        )
    }

    /// Table-cell insertion offset for `insert` typed at the collapsed
    /// absolute source caret `at` inside `lens`.
    pub(super) fn cell_inline_exit_insertion(
        &self,
        lens: &super::CellLens,
        at: usize,
        insert: &str,
    ) -> usize {
        if !is_exit_whitespace(insert) || at < lens.window.start {
            return at;
        }
        lens.window.start + lens.map.right_edge_exit(at - lens.window.start)
    }

    /// Insertion offset for `insert` at the collapsed source caret `at`.
    pub(super) fn inline_exit_insertion(&self, at: usize, insert: &str) -> usize {
        if is_exit_whitespace(insert) {
            self.inline_right_edge_exit(at)
        } else {
            at
        }
    }
}
