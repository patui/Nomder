//! Revision-bound incremental Markdown line/block index with visible-first tokenization.

use std::ops::Range;
use std::time::Instant;

use super::InvalidationScope;
use super::tokenize::{BlockState, LineBlockKind, LineSpan, LineTokenKind, scan_line_state, tokenize_line};

/// Default margin (in logical lines) highlighted above and below the visible viewport.
pub const DEFAULT_VIEWPORT_MARGIN: usize = 64;

/// Bounded step budget so cold loads or large fence propagations never stall a UI frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StepBudget {
    pub max_lines: usize,
}

impl Default for StepBudget {
    fn default() -> Self {
        Self { max_lines: 512 }
    }
}

impl StepBudget {
    pub const fn new(max_lines: usize) -> Self {
        Self { max_lines }
    }

    pub const fn unlimited() -> Self {
        Self {
            max_lines: usize::MAX,
        }
    }
}

/// Visible logical line window plus bounded overscan margin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VisibleWindow {
    pub start_line: usize,
    pub end_line: usize,
    pub margin: usize,
}

impl VisibleWindow {
    pub const fn new(start_line: usize, end_line: usize, margin: usize) -> Self {
        Self {
            start_line,
            end_line,
            margin,
        }
    }

    pub const fn around(line: usize, half_window: usize) -> Self {
        Self {
            start_line: line.saturating_sub(half_window),
            end_line: line.saturating_add(half_window),
            margin: DEFAULT_VIEWPORT_MARGIN,
        }
    }

    /// Expanded range clamped to `total_lines`.
    pub fn expanded(self, total_lines: usize) -> Range<usize> {
        if total_lines == 0 {
            return 0..0;
        }
        let start = self.start_line.saturating_sub(self.margin).min(total_lines);
        let end = self
            .end_line
            .max(self.start_line.saturating_add(1))
            .saturating_add(self.margin)
            .min(total_lines);
        start..end.max(start)
    }
}

/// Single-range byte edit delta applied to the canonical source buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditDelta {
    pub start: usize,
    pub old_end: usize,
    pub new_end: usize,
    pub new_revision: u64,
}

/// One indexed logical line in the canonical Markdown buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineEntry {
    /// UTF-8 byte offset of line start.
    pub start: usize,
    /// UTF-8 byte offset of line end (excluding `\r\n` or `\n`).
    pub end: usize,
    /// UTF-8 byte offset immediately after the line terminator (or `source.len()` on last line).
    pub next_start: usize,
    /// Whether this line ended with `\r\n`.
    pub crlf: bool,
    pub entry_state: BlockState,
    pub exit_state: BlockState,
    pub kind: LineBlockKind,
    pub tokens: Vec<LineSpan>,
    pub cached_revision: u64,
    pub dirty: bool,
}

/// Highlight span in absolute canonical document byte coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DocumentSpan {
    pub start: usize,
    pub end: usize,
    pub kind: LineTokenKind,
}

/// Structured, content-free summary of one incremental update, scroll check, or idle step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UpdateReport {
    pub doc_id: u64,
    pub revision: u64,
    pub generation: u64,
    pub scope: InvalidationScope,
    pub visible_lines: usize,
    pub cached_hit_lines: usize,
    pub recomputed_lines: usize,
    pub propagated_lines: usize,
    pub dirty_remaining: usize,
    pub total_lines: usize,
    pub latency_us: u64,
}

/// Revision-bound incremental Markdown line and semantic block-state index.
#[derive(Clone, Debug)]
pub struct IncrementalMdIndex {
    doc_id: u64,
    revision: u64,
    generation: u64,
    byte_len: usize,
    lines: Vec<LineEntry>,
    dirty_count: usize,
}

impl IncrementalMdIndex {
    /// Cold-build an index for `source`, scanning line offsets and block states in one linear
    /// pass and tokenizing only `visible.expanded()` up to `budget.max_lines`.
    pub fn build(
        doc_id: u64,
        revision: u64,
        generation: u64,
        source: &str,
        visible: VisibleWindow,
        budget: StepBudget,
    ) -> (Self, UpdateReport) {
        let t0 = Instant::now();
        let mut lines = Vec::new();
        scan_slice_lines(source, 0, source.len(), 0, BlockState::Normal, true, &mut lines);
        let dirty_count = lines.len();
        let mut index = Self {
            doc_id,
            revision,
            generation,
            byte_len: source.len(),
            lines,
            dirty_count,
        };
        let (visible_lines, cached_hit_lines, recomputed_lines) =
            index.tokenize_range(source, visible.expanded(index.lines.len()), budget);
        let report = UpdateReport {
            doc_id,
            revision,
            generation,
            scope: InvalidationScope::Full,
            visible_lines,
            cached_hit_lines,
            recomputed_lines,
            propagated_lines: 0,
            dirty_remaining: index.dirty_count,
            total_lines: index.lines.len(),
            latency_us: t0.elapsed().as_micros().min(u64::MAX as u128) as u64,
        };
        (index, report)
    }

    pub fn doc_id(&self) -> u64 {
        self.doc_id
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn byte_len(&self) -> usize {
        self.byte_len
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    pub fn dirty_count(&self) -> usize {
        self.dirty_count
    }

    pub fn lines(&self) -> &[LineEntry] {
        &self.lines
    }

    /// Binary-search the 0-based logical line containing `byte`.
    pub fn line_for_byte(&self, byte: usize) -> usize {
        if self.lines.is_empty() {
            return 0;
        }
        let target = byte.min(self.byte_len);
        let idx = self.lines.partition_point(|l| l.start <= target);
        idx.saturating_sub(1).min(self.lines.len() - 1)
    }

    /// Byte range covering `lines` (clamped to document bounds).
    pub fn byte_range_for_lines(&self, range: Range<usize>) -> Range<usize> {
        if self.lines.is_empty() || range.start >= self.lines.len() {
            return self.byte_len..self.byte_len;
        }
        let start = self.lines[range.start].start;
        let last = range.end.saturating_sub(1).min(self.lines.len() - 1);
        let end = if range.start >= range.end {
            start
        } else {
            self.lines[last].next_start
        };
        start..end
    }

    /// Collect cached highlight spans in absolute document byte offsets for `range`.
    pub fn visible_spans(&self, range: Range<usize>) -> Vec<DocumentSpan> {
        let start = range.start.min(self.lines.len());
        let end = range.end.min(self.lines.len());
        let mut out = Vec::new();
        for entry in &self.lines[start..end] {
            for tok in &entry.tokens {
                let abs_start = entry.start + tok.start as usize;
                let abs_end = entry.start + tok.end as usize;
                if abs_start < abs_end && abs_end <= entry.end {
                    out.push(DocumentSpan {
                        start: abs_start,
                        end: abs_end,
                        kind: tok.kind,
                    });
                }
            }
        }
        out
    }

    /// Scroll/resize fast path when the canonical revision has not changed.
    /// Returns `InvalidationScope::None` and `recomputed_lines == 0` when all lines in
    /// `visible.expanded()` are already tokenized.
    pub fn ensure_visible(
        &mut self,
        source: &str,
        visible: VisibleWindow,
        budget: StepBudget,
    ) -> UpdateReport {
        let t0 = Instant::now();
        let range = visible.expanded(self.lines.len());
        let (visible_lines, cached_hit_lines, recomputed_lines) =
            self.tokenize_range(source, range, budget);
        UpdateReport {
            doc_id: self.doc_id,
            revision: self.revision,
            generation: self.generation,
            scope: InvalidationScope::None,
            visible_lines,
            cached_hit_lines,
            recomputed_lines,
            propagated_lines: 0,
            dirty_remaining: self.dirty_count,
            total_lines: self.lines.len(),
            latency_us: t0.elapsed().as_micros().min(u64::MAX as u128) as u64,
        }
    }

    /// Synchronize against `source` at `new_revision`, using `hint` when available or
    /// short-circuiting on unchanged revision (scroll/resize).
    pub fn sync_source(
        &mut self,
        source: &str,
        new_revision: u64,
        generation: u64,
        hint: Option<EditDelta>,
        visible: VisibleWindow,
        budget: StepBudget,
    ) -> UpdateReport {
        if new_revision == self.revision && source.len() == self.byte_len {
            return self.ensure_visible(source, visible, budget);
        }
        if let Some(delta) = hint
            && delta.new_revision == new_revision
        {
            return self.apply_edit(source, delta, generation, visible, budget);
        }
        self.rebuild_full(source, new_revision, generation, visible, budget)
    }

    /// Apply a localized byte edit, updating only affected lines + suffix offsets,
    /// propagating downstream ONLY if a semantic block boundary diverged, and
    /// prioritizing tokenization of `visible.expanded()`.
    pub fn apply_edit(
        &mut self,
        source: &str,
        edit: EditDelta,
        generation: u64,
        visible: VisibleWindow,
        budget: StepBudget,
    ) -> UpdateReport {
        let t0 = Instant::now();
        let old_len = self.byte_len;
        let new_len = source.len();
        let delta_len = edit.new_end as isize - edit.old_end as isize;
        let valid_delta = edit.start <= edit.old_end
            && edit.old_end <= old_len
            && edit.start <= edit.new_end
            && edit.new_end <= new_len
            && (old_len as isize + delta_len) == new_len as isize
            && source.is_char_boundary(edit.start)
            && source.is_char_boundary(edit.new_end)
            && !self.lines.is_empty();

        if !valid_delta || (edit.start == 0 && edit.old_end == old_len) {
            return self.rebuild_full(source, edit.new_revision, generation, visible, budget);
        }

        // Determine the inclusive line range affected by `edit.start..edit.old_end`.
        let mut first_line = self.line_for_byte(edit.start);
        if first_line > 0 && edit.start == self.lines[first_line].start {
            // Protect CRLF split and frontmatter line-0/1 boundary edits.
            first_line -= 1;
        }
        let mut old_last_line = self.line_for_byte(edit.old_end);
        if old_last_line + 1 < self.lines.len() && edit.old_end > self.lines[old_last_line].end {
            // The edit removed or touched the line terminator of `old_last_line`, merging
            // it with the following line.
            old_last_line += 1;
        }
        // If line 0 was touched and frontmatter may have been opened/closed, start at 0.
        if first_line == 1 && self.lines[0].entry_state == BlockState::Normal
            && self.lines[0].exit_state == BlockState::InFrontmatter
        {
            first_line = 0;
        }

        let slice_start = self.lines[first_line].start;
        let entry_state = if first_line == 0 {
            BlockState::Normal
        } else {
            self.lines[first_line - 1].exit_state
        };
        let is_to_eof = old_last_line + 1 == self.lines.len();
        let slice_end = if is_to_eof {
            new_len
        } else {
            (self.lines[old_last_line].next_start as isize + delta_len) as usize
        };

        if slice_start > slice_end
            || slice_end > new_len
            || !source.is_char_boundary(slice_start)
            || !source.is_char_boundary(slice_end)
        {
            return self.rebuild_full(source, edit.new_revision, generation, visible, budget);
        }

        let mut replacement = Vec::new();
        scan_slice_lines(
            source,
            slice_start,
            slice_end,
            first_line,
            entry_state,
            is_to_eof,
            &mut replacement,
        );

        let removed_dirty = self.lines[first_line..=old_last_line]
            .iter()
            .filter(|l| l.dirty)
            .count();
        let added_dirty = replacement.len();
        let new_tail_start = first_line + replacement.len();

        self.lines.splice(first_line..=old_last_line, replacement);
        self.dirty_count = self.dirty_count - removed_dirty + added_dirty;

        // Shift byte offsets of untouched suffix lines in O(suffix) integer adds (no parsing!).
        if delta_len != 0 {
            for line in &mut self.lines[new_tail_start..] {
                line.start = (line.start as isize + delta_len) as usize;
                line.end = (line.end as isize + delta_len) as usize;
                line.next_start = (line.next_start as isize + delta_len) as usize;
            }
        }

        // Propagate downstream ONLY if semantic block state diverged at the boundary.
        let mut propagated_lines = 0usize;
        if new_tail_start < self.lines.len() {
            let mut prev_exit = if new_tail_start == 0 {
                BlockState::Normal
            } else {
                self.lines[new_tail_start - 1].exit_state
            };
            let mut i = new_tail_start;
            while i < self.lines.len() && self.lines[i].entry_state != prev_exit {
                let line_str = &source[self.lines[i].start..self.lines[i].end];
                let (kind, exit_state) = scan_line_state(line_str, i, prev_exit);
                let was_dirty = self.lines[i].dirty;
                self.lines[i].entry_state = prev_exit;
                self.lines[i].exit_state = exit_state;
                self.lines[i].kind = kind;
                self.lines[i].dirty = true;
                if !was_dirty {
                    self.dirty_count += 1;
                }
                prev_exit = exit_state;
                propagated_lines += 1;
                i += 1;
            }
        }

        self.revision = edit.new_revision;
        self.generation = generation;
        self.byte_len = new_len;

        let scope = if propagated_lines > 0 {
            InvalidationScope::Propagated
        } else {
            InvalidationScope::Local
        };

        let (visible_lines, cached_hit_lines, recomputed_lines) =
            self.tokenize_range(source, visible.expanded(self.lines.len()), budget);

        UpdateReport {
            doc_id: self.doc_id,
            revision: self.revision,
            generation: self.generation,
            scope,
            visible_lines,
            cached_hit_lines,
            recomputed_lines,
            propagated_lines,
            dirty_remaining: self.dirty_count,
            total_lines: self.lines.len(),
            latency_us: t0.elapsed().as_micros().min(u64::MAX as u128) as u64,
        }
    }

    /// Bounded idle-fill step: tokenizes remaining dirty lines closest to `visible` first.
    pub fn step_idle(
        &mut self,
        source: &str,
        visible: VisibleWindow,
        budget: StepBudget,
    ) -> UpdateReport {
        let t0 = Instant::now();
        let vis = visible.expanded(self.lines.len());
        if self.dirty_count == 0 || budget.max_lines == 0 {
            return UpdateReport {
                doc_id: self.doc_id,
                revision: self.revision,
                generation: self.generation,
                scope: InvalidationScope::None,
                visible_lines: vis.len(),
                cached_hit_lines: vis.len(),
                recomputed_lines: 0,
                propagated_lines: 0,
                dirty_remaining: self.dirty_count,
                total_lines: self.lines.len(),
                latency_us: t0.elapsed().as_micros().min(u64::MAX as u128) as u64,
            };
        }

        let mut recomputed = 0usize;
        // 1. Finish any dirty lines still in the visible window first.
        let (_, _, vis_recomputed) = self.tokenize_range(source, vis.clone(), budget);
        recomputed += vis_recomputed;

        // 2. Expand outward from the visible window (below first, then above).
        let mut after = vis.end;
        let mut before = vis.start;
        while recomputed < budget.max_lines && self.dirty_count > 0 {
            let mut progressed = false;
            while after < self.lines.len() && recomputed < budget.max_lines {
                if self.lines[after].dirty {
                    self.tokenize_one(source, after);
                    recomputed += 1;
                    progressed = true;
                    after += 1;
                    break;
                }
                after += 1;
            }
            while before > 0 && recomputed < budget.max_lines {
                before -= 1;
                if self.lines[before].dirty {
                    self.tokenize_one(source, before);
                    recomputed += 1;
                    progressed = true;
                    break;
                }
            }
            if !progressed {
                break;
            }
        }

        UpdateReport {
            doc_id: self.doc_id,
            revision: self.revision,
            generation: self.generation,
            scope: InvalidationScope::None,
            visible_lines: vis.len(),
            cached_hit_lines: vis.len().saturating_sub(vis_recomputed),
            recomputed_lines: recomputed,
            propagated_lines: 0,
            dirty_remaining: self.dirty_count,
            total_lines: self.lines.len(),
            latency_us: t0.elapsed().as_micros().min(u64::MAX as u128) as u64,
        }
    }

    fn rebuild_full(
        &mut self,
        source: &str,
        new_revision: u64,
        generation: u64,
        visible: VisibleWindow,
        budget: StepBudget,
    ) -> UpdateReport {
        let (rebuilt, report) =
            Self::build(self.doc_id, new_revision, generation, source, visible, budget);
        *self = rebuilt;
        report
    }

    fn tokenize_range(
        &mut self,
        source: &str,
        range: Range<usize>,
        budget: StepBudget,
    ) -> (usize, usize, usize) {
        let start = range.start.min(self.lines.len());
        let end = range.end.min(self.lines.len());
        let visible_lines = end.saturating_sub(start);
        let mut cached_hit = 0usize;
        let mut recomputed = 0usize;
        for i in start..end {
            if self.lines[i].dirty {
                if recomputed < budget.max_lines {
                    self.tokenize_one(source, i);
                    recomputed += 1;
                }
            } else {
                cached_hit += 1;
            }
        }
        (visible_lines, cached_hit, recomputed)
    }

    fn tokenize_one(&mut self, source: &str, idx: usize) {
        let entry = &mut self.lines[idx];
        if !entry.dirty {
            return;
        }
        let line_str = source.get(entry.start..entry.end).unwrap_or("");
        entry.tokens = tokenize_line(line_str, entry.kind, entry.entry_state);
        entry.cached_revision = self.revision;
        entry.dirty = false;
        self.dirty_count = self.dirty_count.saturating_sub(1);
    }
}

/// Scan logical lines within `source[slice_start..slice_end]`, starting at `first_line_idx`
/// and carrying `entry_state` forward.
fn scan_slice_lines(
    source: &str,
    slice_start: usize,
    slice_end: usize,
    first_line_idx: usize,
    mut entry_state: BlockState,
    include_trailing_empty: bool,
    out: &mut Vec<LineEntry>,
) {
    let bytes = source.as_bytes();
    let mut pos = slice_start;
    let mut line_idx = first_line_idx;

    if slice_start == slice_end {
        if include_trailing_empty {
            let (kind, exit_state) = scan_line_state("", line_idx, entry_state);
            out.push(LineEntry {
                start: slice_start,
                end: slice_start,
                next_start: slice_start,
                crlf: false,
                entry_state,
                exit_state,
                kind,
                tokens: Vec::new(),
                cached_revision: 0,
                dirty: true,
            });
        }
        return;
    }

    while pos < slice_end {
        let line_start = pos;
        while pos < slice_end && bytes[pos] != b'\n' {
            pos += 1;
        }
        let has_lf = pos < slice_end && bytes[pos] == b'\n';
        let crlf = has_lf && pos > line_start && bytes[pos - 1] == b'\r';
        let line_end = if crlf { pos - 1 } else { pos };
        let next_start = if has_lf { pos + 1 } else { pos };
        let line_str = &source[line_start..line_end];
        let (kind, exit_state) = scan_line_state(line_str, line_idx, entry_state);
        out.push(LineEntry {
            start: line_start,
            end: line_end,
            next_start,
            crlf,
            entry_state,
            exit_state,
            kind,
            tokens: Vec::new(),
            cached_revision: 0,
            dirty: true,
        });
        entry_state = exit_state;
        pos = next_start;
        line_idx += 1;
        if has_lf && pos == slice_end && include_trailing_empty {
            let (kind, exit_state) = scan_line_state("", line_idx, entry_state);
            out.push(LineEntry {
                start: pos,
                end: pos,
                next_start: pos,
                crlf: false,
                entry_state,
                exit_state,
                kind,
                tokens: Vec::new(),
                cached_revision: 0,
                dirty: true,
            });
        }
    }
}
