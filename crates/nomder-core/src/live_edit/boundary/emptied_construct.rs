//! #153: fallbacks for deletions the certified planners refuse because the
//! result changes how the remaining Markdown is projected.
use super::{candidate, Projection, Refusal, RootKind, Splice, StructuralChange, StructuralEdit,};
use crate::live_edit::{LineKind, RawKind};
use std::ops::Range;

impl Projection {
    pub(super) fn delete_emptied_construct(
        &self,
        raw: &str,
        original: (usize, usize),
        range: Range<usize>,
        command: StructuralEdit,
    ) -> Result<Option<StructuralChange>, Refusal> {
        if range.is_empty() {
            return Ok(None);
        }
        if self.visible[range.clone()].contains(['\r', '\n']) {
            if command == StructuralEdit::Delete {
                return self.delete_empty_parent_lift(raw, original, range);
            }
            return Ok(None);
        }
        if let Some(ch) = self.delete_emptied_heading(raw, original, range.clone())? {
            return Ok(Some(ch));
        }
        if let Some(ch) = self.delete_emptied_nested_item(raw, original, range.clone())? {
            return Ok(Some(ch));
        }
        if let Some(ch) = self.delete_literal_raw(raw, original, range.clone())? {
            return Ok(Some(ch));
        }
        self.delete_literal_becoming_block(raw, original, range)
    }

    fn commit_literal(
        &self,
        raw: &str,
        original: (usize, usize),
        edits: Vec<Splice>,
        caret_display: usize,
    ) -> Result<StructuralChange, Refusal> {
        let want = candidate(raw, &edits)?;
        let next = self.reproject(&want)?;
        let at = caret_display.min(next.visible.len());
        let mut caret = None;
        for d in (0..=at).rev() {
            if let Ok(c) = next.caret(d) { caret = Some(c); break; }
        }
        let caret = caret.unwrap_or(0);
        self.finish(raw, original, want, next, (caret, caret))
    }

    fn line_end(&self, at: usize) -> usize {
        let v = &self.visible;
        let mut end = at;
        while end < v.len() && !matches!(v.as_bytes()[end], b'\r' | b'\n') {
            end += 1;
        }
        end
    }
    fn line_start(&self, at: usize) -> usize {
        let v = &self.visible;
        let mut start = at;
        while start > 0 && !matches!(v.as_bytes()[start - 1], b'\r' | b'\n') {
            start -= 1;
        }
        start
    }

    fn delete_emptied_heading(
        &self,
        raw: &str,
        original: (usize, usize),
        range: Range<usize>,
    ) -> Result<Option<StructuralChange>, Refusal> {
        let start = self.line_start(range.start);
        let end = self.line_end(range.start);
        if range.end > end || range.start != start || start == end {
            return Ok(None);
        }
        let Some(marker) = self.hidden.iter().find(|h| h.open && h.at == start) else {
            return Ok(None);
        };
        let spelling = raw.get(marker.source.clone()).unwrap_or("");
        let hashes = spelling.bytes().take_while(|&b| b == b'#').count();
        if hashes == 0 || hashes > 6 || spelling.len() != hashes + 1 || !spelling.ends_with(' ') {
            return Ok(None);
        }
        let content_end = start + self.visible[start..end].trim_end_matches([' ', '\t']).len();
        if range.end < content_end {
            return Ok(None);
        }
        // The display end of the heading can map before concealed closing
        // inline delimiters (`# **t**`). Remove the whole physical heading
        // line, keeping its newline, so no stray `**` / `~~` remains.
        let mut line_source_end = marker.source.start;
        while line_source_end < raw.len() && raw.as_bytes()[line_source_end] != b'\n' {
            line_source_end += 1;
        }
        if line_source_end > marker.source.start && raw.as_bytes()[line_source_end - 1] == b'\r' {
            line_source_end -= 1;
        }
        let _ = end;
        if marker.source.start >= line_source_end {
            return Ok(None);
        }
        let edits = vec![Splice { source: marker.source.start..line_source_end, insert: String::new() }];
        let want = candidate(raw, &edits)?;
        let next = self.reproject(&want)?;
        if next.roots.iter().any(|r| !r.supported) {
            return Ok(None);
        }
        self.commit_literal(raw, original, edits, start).map(Some)
    }

    fn delete_emptied_nested_item(
        &self,
        raw: &str,
        original: (usize, usize),
        range: Range<usize>,
    ) -> Result<Option<StructuralChange>, Refusal> {
        let Some(i) = self.item_at(range.start) else { return Ok(None) };
        if self.items[i].parent.is_none() {
            return Ok(None);
        }
        let Some(body) = self.item_body(i) else { return Ok(None) };
        if body.is_empty() || range.start != body.start || range.end != body.end {
            return Ok(None);
        }
        if self.items.iter().any(|ch| ch.parent == Some(self.items[i].marker.start)) {
            return Ok(None);
        }
        let mut s = self.items[i].prefix.start;
        let mut e = s;
        while e < raw.len() && raw.as_bytes()[e] != b'\n' {
            e += 1;
        }
        if e < raw.len() {
            e += 1;
        } else if s > 0 && raw.as_bytes()[s - 1] == b'\n' {
            s -= 1;
            if s > 0 && raw.as_bytes()[s - 1] == b'\r' {
                s -= 1;
            }
        }
        let edits = vec![Splice { source: s..e, insert: String::new() }];
        let want = candidate(raw, &edits)?;
        let next = self.reproject(&want)?;
        if next.roots.iter().any(|r| !r.supported) {
            return Ok(None);
        }
        let prev = self.visible[..range.start].trim_end_matches(['\r', '\n']).len();
        self.commit_literal(raw, original, edits, prev).map(Some)
    }

    fn delete_literal_raw(
        &self,
        raw: &str,
        original: (usize, usize),
        range: Range<usize>,
    ) -> Result<Option<StructuralChange>, Refusal> {
        let Some(block) = self
            .raw_blocks
            .iter()
            .find(|b| b.range.start <= range.start && range.end <= b.range.end)
        else {
            return Ok(None);
        };
        if matches!(
            block.kind,
            RawKind::Code | RawKind::Html | RawKind::Math | RawKind::Mermaid | RawKind::Table | RawKind::Image
        ) {
            return Ok(None);
        }
        let (s0, _) = self.source_selection(range.start, range.start)?;
        let (_, s1) = self.source_selection(range.end, range.end)?;
        if s0 >= s1 || raw.get(s0..s1) != self.visible.get(range.clone()) {
            return Ok(None);
        }
        let edits = vec![Splice { source: s0..s1, insert: String::new() }];
        self.commit_literal(raw, original, edits, range.start).map(Some)
    }

    fn delete_literal_becoming_block(
        &self,
        raw: &str,
        original: (usize, usize),
        range: Range<usize>,
    ) -> Result<Option<StructuralChange>, Refusal> {
        let (s0, _) = self.source_selection(range.start, range.start)?;
        let (_, s1) = self.source_selection(range.end, range.end)?;
        if s0 >= s1 || raw.get(s0..s1) != self.visible.get(range.clone()) {
            return Ok(None);
        }
        if self.hidden.iter().any(|h| range.start < h.at && h.at < range.end) {
            return Ok(None);
        }
        let edits = vec![Splice { source: s0..s1, insert: String::new() }];
        let want = candidate(raw, &edits)?;
        let next = self.reproject(&want)?;
        let became_block = next.roots.iter().any(|r| matches!(r.kind, RootKind::Other(RawKind::Rule)))
            || next.lines.iter().any(|l| matches!(l.kind, LineKind::Rule));
        if !became_block {
            return Ok(None);
        }
        self.commit_literal(raw, original, edits, range.start).map(Some)
    }

    fn delete_empty_parent_lift(
        &self,
        raw: &str,
        original: (usize, usize),
        range: Range<usize>,
    ) -> Result<Option<StructuralChange>, Refusal> {
        if self.visible.get(range.clone()) != Some("\n") && self.visible.get(range.clone()) != Some("\r\n") {
            return Ok(None);
        }
        let Some(i) = self.item_at(range.start) else { return Ok(None) };
        let Some(body) = self.item_body(i) else { return Ok(None) };
        if !body.is_empty() || range.start != body.start {
            return Ok(None);
        }
        if !self.items.iter().any(|ch| ch.parent == Some(self.items[i].marker.start)) {
            return Ok(None);
        }
        let Some(edits) = self.lift_empty_task_edits(raw, i) else { return Ok(None) };
        let want = candidate(raw, &edits)?;
        let next = self.reproject(&want)?;
        if next.roots.iter().any(|r| !r.supported) {
            return Ok(None);
        }
        self.commit_literal(raw, original, edits, range.start).map(Some)
    }
}
