//! Pure preflight: this layer never mutates a source editor.
use super::{Change, MAX_SOURCE_BYTES, Projection, Refusal};
impl Projection {
    /// A checked/unchecked state change is structural, never a native field text edit.
    /// No other source bytes or editable content may move.
    pub fn toggle_task(&self, raw: &str, row: usize) -> Result<Change, Refusal> {
        let (source, state) = self.task_change(raw, row)?;
        let replacement = state.to_string();
        let mut candidate = raw.to_owned();
        candidate.replace_range(source.clone(), &replacement);
        let next = self.reproject(&candidate)?;
        // Certify a layout-identical one-byte state mutation, not just equal
        // visible text. UI can retain that exact focusable checkbox across the
        // commit; all hits are still checked against the new native layout.
        let identical_rows = self.lines.len() == next.lines.len()
            && self.lines.iter().zip(&next.lines).all(|(old, new)| {
                if old.row != row {
                    return old == new;
                }
                let mut expected = old.clone();
                let super::LineKind::Task { checked, .. } = &mut expected.kind else {
                    return false;
                };
                *checked = !*checked;
                expected == *new
            });
        if next.visible != self.visible
            || !identical_rows
            || self.runs != next.runs
            || self.hidden != next.hidden
            || self.references != next.references
            || self.inline_marks != next.inline_marks
            || self.raw_blocks != next.raw_blocks
            || self.items != next.items
            || self.code_blocks != next.code_blocks
            || self.tables != next.tables
            || self.images != next.images
            || self.math_objects != next.math_objects
            || self.roots != next.roots
            || next.task_change(&candidate, row)?.0 != source
        {
            return Err(Refusal::Structural);
        }
        Ok(Change {
            source,
            replacement,
            next,
            exact_code: false,
        })
    }
    /// A UI field can edit only a transient string. The canonical writer may apply
    /// this plan only after verifying document/model/revision and exact source bytes.
    pub fn plan(
        &self,
        raw: &str,
        old: (usize, usize),
        new: &str,
        after: usize,
    ) -> Result<Change, Refusal> {
        if new.len() > MAX_SOURCE_BYTES || !new.is_char_boundary(after) {
            return Err(Refusal::Limit);
        }
        let before = &self.visible;
        let (a, b) = (old.0.min(old.1), old.0.max(old.1));
        if !before.is_char_boundary(a) || !before.is_char_boundary(b) {
            return Err(Refusal::Boundary);
        }
        // Anchor the delta to the actual pre-event selection and post-event
        // caret. Longest-common-prefix alone edits the wrong equal run in "aaaa".
        let suffix = new.get(after..).ok_or(Refusal::Boundary)?;
        if !before.ends_with(suffix) {
            return Err(Refusal::Structural);
        }
        let end = before.len() - suffix.len();
        let start = if a != b {
            if b != end {
                return Err(Refusal::Structural);
            }
            a
        } else if a <= end {
            a.min(after)
        } else {
            return Err(Refusal::Structural);
        };
        if !before.is_char_boundary(start)
            || !before.is_char_boundary(end)
            || start > end
            || !new.is_char_boundary(start)
            || start > after
            || before[..start] != new[..start]
        {
            return Err(Refusal::Structural);
        }
        let code = self.code_selection(start, end)?;
        let (mut sa, mut sb) = self.source_selection(start, end)?;
        let insert = new.get(start..after).ok_or(Refusal::Boundary)?;
        // Whitespace typed at the right edge of a concealed inline span exits it.
        if start == end && old.0 == old.1 && sa == sb && code.is_none() {
            let exit = self.inline_exit_insertion(sa, insert);
            sa = exit;
            sb = exit;
        }
        if let Some(index) = code {
            self.require_current(raw)?;
            let body = &self.code_blocks[index].body;
            if !(body.start <= sa && sb <= body.end)
                || !super::boundary::valid_endpoint(raw, sa)
                || !super::boundary::valid_endpoint(raw, sb)
            {
                return Err(Refusal::Boundary);
            }
        }
        if self.hidden.iter().any(|h| start < h.at && h.at < end && !self.consumes_reference(h, sa, sb)) {
            return Err(Refusal::Structural);
        }
        self.certify_field_splice(raw, sa..sb, insert, new, code)
    }

    /// The shared proof for a native field delta and an explicit physical line
    /// break. The latter may use a structural affinity outside a concealed
    /// opening/closing delimiter, but must meet exactly the same postconditions.
    pub(super) fn certify_field_splice(
        &self, raw: &str, range: std::ops::Range<usize>, insert: &str,
        new: &str, code: Option<usize>,
    ) -> Result<Change, Refusal> {
        let (sa, sb) = (range.start, range.end);
        let mut candidate = String::with_capacity(raw.len() + insert.len());
        candidate.push_str(raw.get(..sa).ok_or(Refusal::Stale)?);
        candidate.push_str(insert);
        candidate.push_str(raw.get(sb..).ok_or(Refusal::Stale)?);
        let next = self.reproject(&candidate)?;
        // Syntax-changing edits must be explicit in Source until a structural
        // planner exists. A rejected tentative native edit has never touched disk.
        // Equal rendered prose is not a certificate: two links, lists or inline
        // runs can look identical while addressing different protected syntax.
        // A normal field edit must leave every protected token verbatim, in
        // order and at its precisely translated source byte range. Explicit
        // structural commands take the single canonical command path instead.
        let mut remaining = self.hidden.iter().filter(|h| !self.consumes_reference(h, sa, sb));
        let stable_tokens = remaining.clone().count() == next.hidden.len()
            && remaining.by_ref().zip(&next.hidden).all(|(old, new)| {
                let translated = if old.source.end <= sa {
                    old.source.clone()
                } else if old.source.start >= sb {
                    (old.source.start - sb + sa + insert.len())
                        ..(old.source.end - sb + sa + insert.len())
                } else {
                    return false;
                };
                old.open == new.open
                    && translated == new.source
                    && raw.get(old.source.clone()) == candidate.get(new.source.clone())
            });
        if next.visible != new || !stable_tokens {
            return Err(Refusal::Structural);
        }
        let edits = [super::boundary::Splice {
            source: sa..sb,
            insert: insert.to_owned(),
        }];
        self.verify_table_regions(raw, &candidate, &next, &edits, None)?;
        self.verify_image_regions(raw,&candidate,&next,&edits,None)?;
        self.verify_body_regions(raw,&candidate,&next,&edits)?;
        if !self.code_blocks.is_empty() || !next.code_blocks.is_empty() {
            self.verify_code_regions(raw, &candidate, &next, &edits, code)?;
        }
        Ok(Change {
            source: sa..sb,
            replacement: insert.to_owned(),
            next,
            exact_code: code.is_some(),
        })
    }
}
