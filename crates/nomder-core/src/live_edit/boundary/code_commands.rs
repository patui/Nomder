//! Only certified body bytes may change. The native source editor commits the
//! complete candidate once; no independent code editor model or undo history.
use super::{
    Projection, Refusal, Splice, StructuralChange, StructuralEdit, candidate, map_pos, map_span,
    valid_endpoint,
};
use std::collections::BTreeSet;

const INDENT: usize = 4; // Same default as the native Source CodeEditor.

impl Projection {
    /// For every command (also list/paragraph commands elsewhere), translate the
    /// exact code-pair metadata. If editing code, certify all outside roots and
    /// list identities, including duplicate task labels, before returning.
    pub(in crate::live_edit) fn verify_code_regions(
        &self,
        raw: &str,
        want: &str,
        next: &Projection,
        edits: &[Splice],
        active: Option<usize>,
    ) -> Result<(), Refusal> {
        if self.code_blocks.len() != next.code_blocks.len() {
            return Err(Refusal::Structural);
        }
        for (i, (old, new)) in self.code_blocks.iter().zip(&next.code_blocks).enumerate() {
            let changed = active == Some(i);
            let expected_body = if changed {
                if edits
                    .iter()
                    .any(|e| e.source.start < old.body.start || e.source.end > old.body.end)
                {
                    return Err(Refusal::Structural);
                }
                map_pos(edits, old.body.start, false).ok_or(Refusal::Structural)?
                    ..map_pos(edits, old.body.end, true).ok_or(Refusal::Structural)?
            } else {
                map_span(edits, &old.body).ok_or(Refusal::Structural)?
            };
            let opener = map_span(edits, &old.opener).ok_or(Refusal::Structural)?;
            let closer = map_span(edits, &old.closer).ok_or(Refusal::Structural)?;
            let root = opener.start..closer.end;
            if opener != new.opener
                || closer != new.closer
                || root != new.root
                || expected_body != new.body
                || old.language != new.language
                || raw.get(old.opener.clone()) != want.get(opener)
                || raw.get(old.closer.clone()) != want.get(closer)
                || (!changed && raw.get(old.body.clone()) != want.get(new.body.clone()))
            {
                return Err(Refusal::Structural);
            }
            if changed {
                let root_index = self
                    .roots
                    .iter()
                    .position(|r| r.source == old.root)
                    .ok_or(Refusal::Stale)?;
                self.verify_roots(want, next, edits, root_index..root_index + 1)?;
                self.verify_items(raw, want, next, edits, &BTreeSet::new(), &[], None)?;
                // No surrounding hidden token, inline style boundary, or
                // neighboring raw object may be consumed by new code text.
                if self.hidden.len() != next.hidden.len()
                    || !self.hidden.iter().zip(&next.hidden).all(|(a, b)| {
                        map_span(edits, &a.source).is_some_and(|r| {
                            r == b.source
                                && a.open == b.open
                                && raw.get(a.source.clone()) == want.get(r)
                        })
                    })
                {
                    return Err(Refusal::Structural);
                }
            }
        }
        Ok(())
    }

    pub(super) fn code_key(
        &self,
        raw: &str,
        index: usize,
        selection: (usize, usize),
        command: StructuralEdit,
    ) -> Result<StructuralChange, Refusal> {
        let code = self.code_blocks.get(index).ok_or(Refusal::Stale)?;
        let (anchor, focus) = self.source_selection(selection.0, selection.1)?;
        let (a, b) = (anchor.min(focus), anchor.max(focus));
        if a < code.body.start
            || b > code.body.end
            || !valid_endpoint(raw, a)
            || !valid_endpoint(raw, b)
        {
            return Err(Refusal::Boundary);
        }
        let line_start = |p: usize| {
            raw[code.body.start..p]
                .rfind('\n')
                .map_or(code.body.start, |i| code.body.start + i + 1)
        };
        let mut edits = vec![];
        let after;
        match command {
            StructuralEdit::Enter => {
                // The reserved body terminator is always present, so even the
                // final editable line has a definite local EOL spelling.
                let lf = a + raw[a..code.closer.end].find('\n').ok_or(Refusal::Stale)?;
                let eol = if raw.as_bytes().get(lf.wrapping_sub(1)) == Some(&b'\r') {
                    "\r\n"
                } else {
                    "\n"
                };
                let prefix = &raw[line_start(a)..a];
                let n = prefix
                    .bytes()
                    .take_while(|b| matches!(b, b' ' | b'\t'))
                    .count();
                let leading = &prefix[..n];
                let before = prefix.trim_end_matches([' ', '\t']).chars().next_back();
                let suffix = raw[b..code.body.end]
                    .split('\n')
                    .next()
                    .unwrap_or("")
                    .trim_start_matches([' ', '\t']);
                let next = suffix.chars().next();
                let mut insert = format!("{eol}{leading}");
                if matches!(before, Some('{' | '[' | '(' | ':')) {
                    insert.push_str("    ");
                }
                let caret = a + insert.len();
                if matches!(
                    (before, next),
                    (Some('{'), Some('}')) | (Some('['), Some(']')) | (Some('('), Some(')'))
                ) {
                    insert.push_str(eol);
                    insert.push_str(leading);
                }
                edits.push(Splice {
                    source: a..b,
                    insert,
                });
                after = (caret, caret);
            }
            StructuralEdit::Indent if a == b => {
                let mut col = 0usize;
                for ch in raw[line_start(a)..a].chars() {
                    col += if ch == '\t' {
                        INDENT - (col % INDENT)
                    } else {
                        1
                    };
                }
                let insert = " ".repeat(INDENT - (col % INDENT));
                let at = a + insert.len();
                edits.push(Splice {
                    source: a..a,
                    insert,
                });
                after = (at, at);
            }
            StructuralEdit::Indent | StructuralEdit::Outdent => {
                let start = line_start(a);
                // Selection ending at the next physical row's start does not
                // include that row, exactly like native Source indentation.
                let last = if b > a && raw.as_bytes().get(b - 1) == Some(&b'\n') {
                    b - 1
                } else {
                    b
                };
                let starts = std::iter::once(start).chain(
                    raw[start..last]
                        .match_indices('\n')
                        .map(|(i, _)| start + i + 1),
                );
                for row in starts {
                    if command == StructuralEdit::Indent {
                        edits.push(Splice {
                            source: row..row,
                            insert: "    ".into(),
                        });
                    } else {
                        let tail = &raw[row..code.body.end];
                        let n = if tail.starts_with('\t') {
                            1
                        } else {
                            tail.bytes().take(INDENT).take_while(|&c| c == b' ').count()
                        };
                        if n > 0 {
                            edits.push(Splice {
                                source: row..row + n,
                                insert: String::new(),
                            });
                        }
                    }
                }
                let map = |p: usize, affinity: bool| {
                    map_pos(&edits, p, affinity)
                        .or_else(|| {
                            edits
                                .iter()
                                .find(|e| e.source.contains(&p))
                                .and_then(|e| map_pos(&edits, e.source.start, false))
                        })
                        .ok_or(Refusal::Structural)
                };
                let lo = map(a, a == b || a != start)?;
                let hi = map(b, false)?;
                after = if anchor <= focus {
                    (lo, hi.max(lo))
                } else {
                    (hi.max(lo), lo)
                };
            }
            _ => return Err(Refusal::Structural),
        }
        let want = candidate(raw, &edits)?;
        let next = self.reproject(&want)?;
        self.verify_code_regions(raw, &want, &next, &edits, Some(index))?;
        self.verify_table_regions(raw, &want, &next, &edits, None)?;
        self.verify_image_regions(raw,&want,&next,&edits,None)?;
        self.verify_body_regions(raw,&want,&next,&edits)?;
        let mapped = (next.to_display(after.0), next.to_display(after.1));
        if next.source_selection(mapped.0, mapped.1).ok() != Some(after) {
            return Err(Refusal::Structural);
        }
        self.finish(raw, selection, want, next, after)
    }
}
