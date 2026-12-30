//! Only a surviving scalar immediately adjacent to the selection can have
//! changed its delimiter-flanking context. Use a CommonMark numeric character
//! reference as a last resort: it is text, not HTML, and preserves the glyph
//! and its exact styling (including styled whitespace).
use super::{Projection, Splice, Style, intersects};
use std::ops::Range;

impl Projection {
    pub(super) fn seam_references(
        &self, raw: &str, removed: &[Range<usize>], a: usize, b: usize,
    ) -> Vec<Splice> {
        let left = self.visible[..a].char_indices().next_back();
        let right = self.visible[b..].chars().next().map(|c| (b, c));
        [right, left].into_iter().flatten().filter_map(|(v, c)| {
            if c.is_control() {
                return None;
            }
            let start = self.edges(v).ok()?.1;
            let end = self.edges(v + c.len_utf8()).ok()?.0;
            // The source must be precisely the displayed scalar, never a
            // fragment of an existing encoded atom or concealed delimiter.
            if raw.get(start..end)? != c.encode_utf8(&mut [0; 4]) {
                return None;
            }
            let owner = self.roots.iter().find(|r| r.source.start <= start && end <= r.source.end)?;
            if !owner.supported || !removed.iter().any(|s| intersects(&owner.source, s)) {
                return None;
            }
            // Code spells an entity literally; inline images advertise
            // exact original Markdown spelling as their editable source.
            if self.runs.iter().any(|r| r.style == Style::Code && r.range.contains(&v))
                || self.inline_images.iter().any(|i| i.display.contains(&v))
            {
                return None;
            }
            Some(Splice { source: start..end, insert: format!("&#x{:X};", c as u32) })
        }).collect()
    }
}
