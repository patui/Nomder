//! Pure preflight: this layer never mutates a source editor.
use super::{Change, MAX_SOURCE_BYTES, Projection, Refusal};
impl Projection {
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
        let (sa, sb) = self.source_selection(start, end)?;
        if self.hidden.iter().any(|h| start < h.at && h.at < end) {
            return Err(Refusal::Structural);
        }
        let insert = new.get(start..after).ok_or(Refusal::Boundary)?;
        let mut candidate = String::with_capacity(raw.len() + insert.len());
        candidate.push_str(raw.get(..sa).ok_or(Refusal::Stale)?);
        candidate.push_str(insert);
        candidate.push_str(raw.get(sb..).ok_or(Refusal::Stale)?);
        let next = Self::parse(&candidate)?;
        // Syntax-changing edits must be explicit in Source until a structural
        // planner exists. A rejected tentative native edit has never touched disk.
        if next.visible != new {
            return Err(Refusal::Structural);
        }
        Ok(Change {
            source: sa..sb,
            replacement: insert.to_owned(),
            next,
        })
    }
}
