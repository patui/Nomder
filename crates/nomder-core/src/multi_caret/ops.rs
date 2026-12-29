//! High-level transactional multi-caret operations (insert, paste, backspace,
//! delete, indent, outdent, add-next-occurrence, vertical caret addition).

use super::plan::{apply_sorted_edits_unchecked, validate_and_sort_edits};
use super::{
    BatchRejectReason, BatchResult, EditGuards, Selection, SelectionSet, TextEdit, validate_offset,
};

fn validate_all_selections(source: &str, selections: &SelectionSet) -> Result<(), BatchRejectReason> {
    if selections.is_empty() {
        return Err(BatchRejectReason::EmptySelectionSet);
    }
    for sel in selections.selections() {
        validate_offset(source, sel.anchor)?;
        validate_offset(source, sel.focus)?;
    }
    Ok(())
}

/// Inserts `text` at every caret (replacing any non-empty selections) in one
/// atomic transaction. Each resulting caret is collapsed at the end of its insertion.
pub fn plan_insert(
    source: &str,
    selections: &SelectionSet,
    text: &str,
    guards: EditGuards,
) -> Result<BatchResult, BatchRejectReason> {
    guards.check()?;
    validate_all_selections(source, selections)?;

    let mut edits = Vec::with_capacity(selections.len());
    for &sel in selections.selections() {
        let (s, e) = sel.range();
        edits.push(TextEdit::new(s, e, text));
    }
    let sorted = validate_and_sort_edits(source, &edits)?;
    let new_text = apply_sorted_edits_unchecked(source, &sorted);

    let mut new_sels = Vec::with_capacity(sorted.len());
    let mut delta: isize = 0;
    for e in &sorted {
        let end_pos = (e.start as isize + delta) as usize + e.replacement.len();
        new_sels.push(Selection::caret(end_pos));
        delta += e.replacement.len() as isize - (e.end - e.start) as isize;
    }
    let remapped = SelectionSet::from_slice(&new_text, &new_sels, selections.primary_index())?;
    Ok(BatchResult { text: new_text, selections: remapped, applied_edits: sorted })
}

/// Transactional multi-caret paste.
///
/// If `clipboard` has multiple lines and its line count equals `selections.len()`,
/// line `i` is distributed to caret `i` in document order. Otherwise the full
/// clipboard text (normalized to the document's line ending style when CRLF is dominant)
/// is inserted at every caret.
pub fn plan_paste(
    source: &str,
    selections: &SelectionSet,
    clipboard: &str,
    guards: EditGuards,
) -> Result<BatchResult, BatchRejectReason> {
    guards.check()?;
    validate_all_selections(source, selections)?;

    let use_crlf = source.contains("\r\n");
    let lines = split_clipboard_lines(clipboard);
    let distribute = selections.len() > 1 && lines.len() == selections.len();

    let full_normalized = if distribute {
        String::new()
    } else {
        normalize_line_endings(clipboard, use_crlf)
    };

    let mut edits = Vec::with_capacity(selections.len());
    for (i, &sel) in selections.selections().iter().enumerate() {
        let (s, e) = sel.range();
        let piece = if distribute { lines[i].to_string() } else { full_normalized.clone() };
        edits.push(TextEdit::new(s, e, piece));
    }
    let sorted = validate_and_sort_edits(source, &edits)?;
    let new_text = apply_sorted_edits_unchecked(source, &sorted);

    let mut new_sels = Vec::with_capacity(sorted.len());
    let mut delta: isize = 0;
    for e in &sorted {
        let end_pos = (e.start as isize + delta) as usize + e.replacement.len();
        new_sels.push(Selection::caret(end_pos));
        delta += e.replacement.len() as isize - (e.end - e.start) as isize;
    }
    let remapped = SelectionSet::from_slice(&new_text, &new_sels, selections.primary_index())?;
    Ok(BatchResult { text: new_text, selections: remapped, applied_edits: sorted })
}

fn split_clipboard_lines(clipboard: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let bytes = clipboard.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            let end = if i > start && bytes[i - 1] == b'\r' { i - 1 } else { i };
            out.push(&clipboard[start..end]);
            start = i + 1;
        }
        i += 1;
    }
    out.push(&clipboard[start..]);
    out
}

fn normalize_line_endings(text: &str, use_crlf: bool) -> String {
    if !text.contains('\n') && !text.contains('\r') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\r' {
            if bytes.get(i + 1) == Some(&b'\n') {
                i += 2;
            } else {
                i += 1;
            }
            out.push_str(if use_crlf { "\r\n" } else { "\n" });
        } else if bytes[i] == b'\n' {
            i += 1;
            out.push_str(if use_crlf { "\r\n" } else { "\n" });
        } else {
            let ch = text[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

/// Transactional multi-caret Backspace.
/// Non-empty selections are deleted; collapsed carets delete the preceding
/// CRLF pair or UTF-8 grapheme cluster (combining marks / VS16 / ZWJ sequences).
pub fn plan_backspace(
    source: &str,
    selections: &SelectionSet,
    guards: EditGuards,
) -> Result<BatchResult, BatchRejectReason> {
    guards.check()?;
    validate_all_selections(source, selections)?;

    let mut raw_ranges: Vec<(usize, usize, bool)> = Vec::with_capacity(selections.len());
    for (i, &sel) in selections.selections().iter().enumerate() {
        let is_pri = i == selections.primary_index();
        let (s, e) = sel.range();
        let del = if s < e { (s, e) } else { (prev_delete_boundary(source, s), s) };
        raw_ranges.push((del.0, del.1, is_pri));
    }
    apply_delete_ranges(source, raw_ranges)
}

/// Transactional multi-caret forward Delete.
pub fn plan_delete_forward(
    source: &str,
    selections: &SelectionSet,
    guards: EditGuards,
) -> Result<BatchResult, BatchRejectReason> {
    guards.check()?;
    validate_all_selections(source, selections)?;

    let mut raw_ranges: Vec<(usize, usize, bool)> = Vec::with_capacity(selections.len());
    for (i, &sel) in selections.selections().iter().enumerate() {
        let is_pri = i == selections.primary_index();
        let (s, e) = sel.range();
        let del = if s < e { (s, e) } else { (s, next_delete_boundary(source, s)) };
        raw_ranges.push((del.0, del.1, is_pri));
    }
    apply_delete_ranges(source, raw_ranges)
}

fn apply_delete_ranges(
    source: &str,
    raw_ranges: Vec<(usize, usize, bool)>,
) -> Result<BatchResult, BatchRejectReason> {
    // Merge overlapping deletion ranges so adjacent carets never produce conflicting edits.
    let mut merged: Vec<(usize, usize, bool)> = Vec::with_capacity(raw_ranges.len());
    for (s, e, pri) in raw_ranges {
        if let Some(last) = merged.last_mut() {
            if s <= last.1 && (s < last.1 || (s == e && last.0 == last.1)) {
                last.1 = last.1.max(e);
                last.2 |= pri;
                continue;
            }
        }
        merged.push((s, e, pri));
    }

    let mut edits = Vec::with_capacity(merged.len());
    for &(s, e, _) in &merged {
        if s < e {
            edits.push(TextEdit::new(s, e, ""));
        }
    }
    let sorted = validate_and_sort_edits(source, &edits)?;
    let new_text = apply_sorted_edits_unchecked(source, &sorted);

    // Compute resulting collapsed caret for each merged entry.
    let mut new_sels = Vec::with_capacity(merged.len());
    let mut pri_idx = 0usize;
    let mut edit_i = 0usize;
    let mut delta: isize = 0;
    for (idx, &(s, e, pri)) in merged.iter().enumerate() {
        if pri {
            pri_idx = idx;
        }
        while edit_i < sorted.len() && sorted[edit_i].end <= s {
            delta -= (sorted[edit_i].end - sorted[edit_i].start) as isize;
            edit_i += 1;
        }
        let caret_pos = (s as isize + delta) as usize;
        new_sels.push(Selection::caret(caret_pos));
        if edit_i < sorted.len() && sorted[edit_i].start == s && sorted[edit_i].end == e {
            delta -= (e - s) as isize;
            edit_i += 1;
        }
    }
    let remapped = SelectionSet::from_slice(&new_text, &new_sels, pri_idx)?;
    Ok(BatchResult { text: new_text, selections: remapped, applied_edits: sorted })
}

fn is_combining_or_modifier(ch: char) -> bool {
    let cp = ch as u32;
    (0x0300..=0x036F).contains(&cp) // Combining Diacritical Marks
        || (0x1AB0..=0x1AFF).contains(&cp)
        || (0x1DC0..=0x1DFF).contains(&cp)
        || (0x20D0..=0x20FF).contains(&cp)
        || (0xFE00..=0xFE0F).contains(&cp) // Variation Selectors (VS1..VS16)
        || (0xFE20..=0xFE2F).contains(&cp)
        || (0x1F3FB..=0x1F3FF).contains(&cp) // Emoji Fitzpatrick skin tone modifiers
        || cp == 0x200D // ZWJ
}

fn prev_delete_boundary(source: &str, pos: usize) -> usize {
    if pos == 0 {
        return 0;
    }
    let bytes = source.as_bytes();
    if pos >= 2 && bytes[pos - 2] == b'\r' && bytes[pos - 1] == b'\n' {
        return pos - 2;
    }
    let mut cur = pos;
    // Step back over one base char, continuing through combining marks, skin tone modifiers, and ZWJ chains.
    loop {
        let Some((idx, ch)) = source[..cur].char_indices().next_back() else {
            return 0;
        };
        cur = idx;
        if is_combining_or_modifier(ch) && cur > 0 {
            continue;
        }
        // If the preceding char is ZWJ, keep consuming the joined emoji base.
        if let Some((zwj_idx, zwj)) = source[..cur].char_indices().next_back() {
            if zwj == '\u{200D}' {
                cur = zwj_idx;
                continue;
            }
        }
        break;
    }
    cur
}

fn next_delete_boundary(source: &str, pos: usize) -> usize {
    if pos >= source.len() {
        return source.len();
    }
    let bytes = source.as_bytes();
    if bytes[pos] == b'\r' && bytes.get(pos + 1) == Some(&b'\n') {
        return pos + 2;
    }
    let mut cur = pos;
    let Some(first) = source[cur..].chars().next() else {
        return source.len();
    };
    cur += first.len_utf8();
    while let Some(next) = source[cur..].chars().next() {
        if next == '\u{200D}' {
            cur += next.len_utf8();
            if let Some(joined) = source[cur..].chars().next() {
                cur += joined.len_utf8();
                continue;
            }
            break;
        }
        if is_combining_or_modifier(next) {
            cur += next.len_utf8();
        } else {
            break;
        }
    }
    cur
}

/// Indents every unique line touched by `selections` with `unit`, deduplicating
/// lines shared by multiple carets.
pub fn plan_indent(
    source: &str,
    selections: &SelectionSet,
    unit: &str,
    guards: EditGuards,
) -> Result<BatchResult, BatchRejectReason> {
    guards.check()?;
    validate_all_selections(source, selections)?;

    let line_starts = affected_line_starts(source, selections);
    let edits: Vec<TextEdit> =
        line_starts.into_iter().map(|ls| TextEdit::new(ls, ls, unit)).collect();
    super::plan::apply_batch(source, selections, &edits, guards)
}

/// Outdents every unique line touched by `selections` by removing one leading `\t`
/// or up to `width` leading ASCII spaces.
pub fn plan_outdent(
    source: &str,
    selections: &SelectionSet,
    width: usize,
    guards: EditGuards,
) -> Result<BatchResult, BatchRejectReason> {
    guards.check()?;
    validate_all_selections(source, selections)?;

    let line_starts = affected_line_starts(source, selections);
    let bytes = source.as_bytes();
    let mut edits = Vec::new();
    for ls in line_starts {
        let remove = if bytes.get(ls) == Some(&b'\t') {
            1
        } else {
            let mut n = 0usize;
            while n < width && bytes.get(ls + n) == Some(&b' ') {
                n += 1;
            }
            n
        };
        if remove > 0 {
            edits.push(TextEdit::new(ls, ls + remove, ""));
        }
    }
    super::plan::apply_batch(source, selections, &edits, guards)
}

fn line_start_of(source: &str, pos: usize) -> usize {
    source[..pos].rfind('\n').map_or(0, |nl| nl + 1)
}

fn line_end_of(source: &str, pos: usize) -> usize {
    let rest = &source[pos..];
    match rest.find('\n') {
        Some(rel) => {
            let abs = pos + rel;
            if abs > pos && source.as_bytes()[abs - 1] == b'\r' { abs - 1 } else { abs }
        }
        None => source.len(),
    }
}

fn affected_line_starts(source: &str, selections: &SelectionSet) -> Vec<usize> {
    let mut starts = Vec::new();
    for &sel in selections.selections() {
        let (s, e) = sel.range();
        let mut cur = line_start_of(source, s);
        // If a non-empty selection ends right at the start of a new line, don't include that trailing line.
        let limit = if s < e && e > 0 && source.as_bytes()[e - 1] == b'\n' { e - 1 } else { e };
        loop {
            starts.push(cur);
            match source[cur..].find('\n') {
                Some(rel) => {
                    let next = cur + rel + 1;
                    if next > limit {
                        break;
                    }
                    cur = next;
                }
                None => break,
            }
        }
    }
    starts.sort_unstable();
    starts.dedup();
    starts
}

/// Adds the next occurrence of the primary selection to `selections`.
/// If primary is collapsed, expands primary to the word under the caret first.
pub fn add_next_occurrence(
    source: &str,
    selections: &SelectionSet,
) -> Result<Option<SelectionSet>, BatchRejectReason> {
    validate_all_selections(source, selections)?;
    let pri = selections.primary();
    if pri.is_empty() {
        let (ws, we) = word_bounds_at(source, pri.focus);
        if ws == we {
            return Ok(None);
        }
        let next_pri = Selection::selection(ws, we);
        return Ok(Some(SelectionSet::new(source, next_pri, selections.secondary())?));
    }

    let (ps, pe) = pri.range();
    let needle = &source[ps..pe];
    if needle.is_empty() {
        return Ok(None);
    }

    let existing: Vec<(usize, usize)> =
        selections.selections().iter().map(|s| s.range()).collect();
    let is_occupied = |s: usize, e: usize| existing.iter().any(|&(es, ee)| s < ee && es < e);

    // Search after the last occurrence in document order, wrapping around to 0.
    let mut search_from = selections.selections().last().map_or(pe, |s| s.end());
    for _ in 0..2 {
        let mut cursor = search_from;
        while cursor <= source.len() {
            let Some(rel) = source[cursor..].find(needle) else {
                break;
            };
            let hit_s = cursor + rel;
            let hit_e = hit_s + needle.len();
            if !is_occupied(hit_s, hit_e) {
                let mut sec: Vec<Selection> = selections.secondary().collect();
                sec.push(Selection::selection(hit_s, hit_e));
                return Ok(Some(SelectionSet::new(source, pri, sec)?));
            }
            cursor = hit_e.max(cursor + 1);
            while cursor < source.len() && !source.is_char_boundary(cursor) {
                cursor += 1;
            }
        }
        search_from = 0;
    }
    Ok(None)
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn word_bounds_at(source: &str, pos: usize) -> (usize, usize) {
    let mut start = pos;
    for (i, ch) in source[..pos].char_indices().rev() {
        if is_word_char(ch) {
            start = i;
        } else {
            break;
        }
    }
    let mut end = pos;
    for (rel, ch) in source[pos..].char_indices() {
        if is_word_char(ch) {
            end = pos + rel + ch.len_utf8();
        } else {
            break;
        }
    }
    (start, end)
}

/// Adds a collapsed caret on the line above the topmost caret (matching char column).
pub fn add_caret_above(
    source: &str,
    selections: &SelectionSet,
) -> Result<Option<SelectionSet>, BatchRejectReason> {
    add_caret_vertical(source, selections, true)
}

/// Adds a collapsed caret on the line below the bottommost caret (matching char column).
pub fn add_caret_below(
    source: &str,
    selections: &SelectionSet,
) -> Result<Option<SelectionSet>, BatchRejectReason> {
    add_caret_vertical(source, selections, false)
}

fn add_caret_vertical(
    source: &str,
    selections: &SelectionSet,
    above: bool,
) -> Result<Option<SelectionSet>, BatchRejectReason> {
    validate_all_selections(source, selections)?;
    let anchor_sel = if above {
        *selections.selections().first().unwrap()
    } else {
        *selections.selections().last().unwrap()
    };
    let ls = line_start_of(source, anchor_sel.focus);
    let col_chars = source[ls..anchor_sel.focus].chars().count();

    let target_line_start = if above {
        if ls == 0 {
            return Ok(None);
        }
        line_start_of(source, ls - 1)
    } else {
        let Some(nl_rel) = source[ls..].find('\n') else {
            return Ok(None);
        };
        ls + nl_rel + 1
    };
    let target_line_end = line_end_of(source, target_line_start);
    let target_pos = advance_chars_clamped(source, target_line_start, target_line_end, col_chars);

    let mut sec: Vec<Selection> = selections.secondary().collect();
    sec.push(Selection::caret(target_pos));
    let next = SelectionSet::new(source, selections.primary(), sec)?;
    if next.len() == selections.len() { Ok(None) } else { Ok(Some(next)) }
}

fn advance_chars_clamped(source: &str, start: usize, end: usize, chars: usize) -> usize {
    let slice = &source[start..end];
    match slice.char_indices().nth(chars) {
        Some((rel, _)) => start + rel,
        None => end,
    }
}
