//! Line-level Markdown block-state scanner and UTF-8 char-boundary-safe inline tokenizer.

/// Fence delimiter character for fenced code blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FenceChar {
    Backtick,
    Tilde,
}

/// Semantic Markdown block state carried across line boundaries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum BlockState {
    #[default]
    Normal,
    /// Inside a leading YAML frontmatter block opened on line 0 with `---`.
    InFrontmatter,
    /// Inside a CommonMark fenced code block.
    InFence {
        marker: FenceChar,
        count: u8,
        indent: u8,
    },
    /// Inside a blockquote continuation.
    InBlockquote { depth: u8 },
    /// Inside a list item continuation.
    InList { indent: u8, ordered: bool },
    /// Inside a GFM pipe table.
    InTable,
}

/// Primary block classification for a single logical line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LineBlockKind {
    Blank,
    FrontmatterDelim,
    FrontmatterBody,
    FenceOpen,
    FenceBody,
    FenceClose,
    Heading(u8),
    Blockquote,
    ListItem,
    TableRow,
    ThematicBreak,
    LinkDef,
    Paragraph,
}

/// Semantic highlight token kind for Markdown source lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LineTokenKind {
    Heading,
    Fence,
    CodeBody,
    InlineCode,
    Strong,
    Emphasis,
    Strike,
    Link,
    Reference,
    QuoteMarker,
    ListMarker,
    TablePipe,
    Frontmatter,
    Rule,
}

/// Highlight span relative to the start of its line (byte offsets within line, excluding EOL).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineSpan {
    pub start: u32,
    pub end: u32,
    pub kind: LineTokenKind,
}

/// Count leading ASCII spaces (up to `max`), returning `(spaces, rest_byte_offset)`.
fn leading_spaces(line: &str, max: usize) -> (usize, usize) {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() && i < max && bytes[i] == b' ' {
        i += 1;
    }
    (i, i)
}

fn is_blank(line: &str) -> bool {
    line.bytes().all(|b| b == b' ' || b == b'\t')
}

/// Detect a CommonMark opening fence: 0..=3 leading spaces + >=3 backticks or tildes.
/// Backtick info strings cannot contain backticks.
fn parse_fence_open(line: &str) -> Option<(FenceChar, u8, u8)> {
    let (indent, idx) = leading_spaces(line, 3);
    let rest = &line.as_bytes()[idx..];
    let first = *rest.first()?;
    let marker = match first {
        b'`' => FenceChar::Backtick,
        b'~' => FenceChar::Tilde,
        _ => return None,
    };
    let mut count = 0usize;
    while count < rest.len() && rest[count] == first {
        count += 1;
    }
    if count < 3 {
        return None;
    }
    if marker == FenceChar::Backtick && rest[count..].contains(&b'`') {
        return None;
    }
    Some((marker, count.min(u8::MAX as usize) as u8, indent as u8))
}

/// Detect a CommonMark closing fence matching `(marker, min_count)`.
fn is_fence_close(line: &str, marker: FenceChar, min_count: u8) -> bool {
    let (_, idx) = leading_spaces(line, 3);
    let rest = &line.as_bytes()[idx..];
    let ch = match marker {
        FenceChar::Backtick => b'`',
        FenceChar::Tilde => b'~',
    };
    let mut count = 0usize;
    while count < rest.len() && rest[count] == ch {
        count += 1;
    }
    if count < min_count as usize {
        return false;
    }
    rest[count..].iter().all(|&b| b == b' ' || b == b'\t')
}

fn parse_atx_heading(line: &str) -> Option<u8> {
    let (_, idx) = leading_spaces(line, 3);
    let rest = &line.as_bytes()[idx..];
    let mut level = 0usize;
    while level < rest.len() && level < 6 && rest[level] == b'#' {
        level += 1;
    }
    if level == 0 {
        return None;
    }
    match rest.get(level) {
        None | Some(b' ') | Some(b'\t') => Some(level as u8),
        _ => None,
    }
}

fn is_thematic_break(line: &str) -> bool {
    let (_, idx) = leading_spaces(line, 3);
    let rest = &line.as_bytes()[idx..];
    let mut ch = 0u8;
    let mut count = 0usize;
    for &b in rest {
        match b {
            b' ' | b'\t' => continue,
            b'-' | b'*' | b'_' => {
                if ch == 0 {
                    ch = b;
                } else if ch != b {
                    return false;
                }
                count += 1;
            }
            _ => return false,
        }
    }
    count >= 3
}

fn blockquote_depth(line: &str) -> u8 {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    let mut depth = 0u8;
    loop {
        let mut spaces = 0;
        while i < bytes.len() && spaces < 3 && bytes[i] == b' ' {
            i += 1;
            spaces += 1;
        }
        if i < bytes.len() && bytes[i] == b'>' {
            depth = depth.saturating_add(1);
            i += 1;
            if i < bytes.len() && bytes[i] == b' ' {
                i += 1;
            }
        } else {
            break;
        }
    }
    depth
}

/// Returns `Some((indent, ordered, marker_end_byte))` if `line` starts a list item.
fn parse_list_item(line: &str) -> Option<(u8, bool, usize)> {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && bytes[i] == b' ' {
        i += 1;
    }
    let indent = i.min(u8::MAX as usize) as u8;
    let rest = &bytes[i..];
    let first = *rest.first()?;
    if matches!(first, b'-' | b'*' | b'+') {
        if matches!(rest.get(1), Some(b' ' | b'\t') | None) {
            return Some((indent, false, i + 1));
        }
        return None;
    }
    if first.is_ascii_digit() {
        let mut d = 0usize;
        while d < rest.len() && d < 9 && rest[d].is_ascii_digit() {
            d += 1;
        }
        if matches!(rest.get(d), Some(b'.' | b')'))
            && matches!(rest.get(d + 1), Some(b' ' | b'\t') | None)
        {
            return Some((indent, true, i + d + 1));
        }
    }
    None
}

fn is_link_def(line: &str) -> bool {
    let (_, idx) = leading_spaces(line, 3);
    let rest = &line.as_bytes()[idx..];
    if rest.first() != Some(&b'[') {
        return false;
    }
    if let Some(close) = rest[1..].iter().position(|&b| b == b']') {
        return rest.get(1 + close + 1) == Some(&b':');
    }
    false
}

fn looks_like_table_row(line: &str) -> bool {
    let trimmed = line.trim_matches(|c| c == ' ' || c == '\t');
    if trimmed.is_empty() {
        return false;
    }
    trimmed.starts_with('|') || trimmed.contains(" | ") || trimmed.ends_with('|')
}

/// Advance Markdown block state across a single logical line (without trailing `\r`/`\n`).
pub fn scan_line_state(line: &str, line_idx: usize, entry: BlockState) -> (LineBlockKind, BlockState) {
    // 1. Inside YAML frontmatter opened on line 0.
    if entry == BlockState::InFrontmatter {
        let trimmed = line.trim_end_matches(|c| c == ' ' || c == '\t');
        if trimmed == "---" || trimmed == "..." {
            return (LineBlockKind::FrontmatterDelim, BlockState::Normal);
        }
        return (LineBlockKind::FrontmatterBody, BlockState::InFrontmatter);
    }

    // 2. Inside a fenced code block: only a matching closing fence exits.
    if let BlockState::InFence { marker, count, .. } = entry {
        if is_fence_close(line, marker, count) {
            return (LineBlockKind::FenceClose, BlockState::Normal);
        }
        return (LineBlockKind::FenceBody, entry);
    }

    // 3. Line 0 YAML frontmatter opening delimiter (matches #202 strict rule).
    if line_idx == 0 {
        let stripped = line.strip_prefix('\u{feff}').unwrap_or(line);
        if stripped.trim_end_matches(|c| c == ' ' || c == '\t') == "---" {
            return (LineBlockKind::FrontmatterDelim, BlockState::InFrontmatter);
        }
    }

    if is_blank(line) {
        return (LineBlockKind::Blank, BlockState::Normal);
    }

    if let Some((marker, count, indent)) = parse_fence_open(line) {
        return (
            LineBlockKind::FenceOpen,
            BlockState::InFence {
                marker,
                count,
                indent,
            },
        );
    }

    if let Some(level) = parse_atx_heading(line) {
        return (LineBlockKind::Heading(level), BlockState::Normal);
    }

    if is_thematic_break(line) {
        return (LineBlockKind::ThematicBreak, BlockState::Normal);
    }

    let q_depth = blockquote_depth(line);
    if q_depth > 0 {
        return (
            LineBlockKind::Blockquote,
            BlockState::InBlockquote { depth: q_depth },
        );
    }

    if let Some((indent, ordered, _)) = parse_list_item(line) {
        return (
            LineBlockKind::ListItem,
            BlockState::InList { indent, ordered },
        );
    }

    if is_link_def(line) {
        return (LineBlockKind::LinkDef, BlockState::Normal);
    }

    if looks_like_table_row(line) {
        return (LineBlockKind::TableRow, BlockState::InTable);
    }

    // Continuation lines inside lists stay in list state until blank line.
    if let BlockState::InList { indent, ordered } = entry {
        let (sp, _) = leading_spaces(line, usize::from(indent) + 4);
        if sp >= 2 {
            return (LineBlockKind::Paragraph, BlockState::InList { indent, ordered });
        }
    }

    (LineBlockKind::Paragraph, BlockState::Normal)
}

/// Tokenize a single logical line into sorted, non-overlapping, char-boundary-safe spans.
pub fn tokenize_line(line: &str, kind: LineBlockKind, _entry: BlockState) -> Vec<LineSpan> {
    if line.is_empty() {
        return Vec::new();
    }
    let len = line.len().min(u32::MAX as usize) as u32;
    let mut spans = Vec::new();
    match kind {
        LineBlockKind::Blank => {}
        LineBlockKind::FrontmatterDelim | LineBlockKind::FrontmatterBody => {
            spans.push(LineSpan {
                start: 0,
                end: len,
                kind: LineTokenKind::Frontmatter,
            });
        }
        LineBlockKind::FenceOpen | LineBlockKind::FenceClose => {
            spans.push(LineSpan {
                start: 0,
                end: len,
                kind: LineTokenKind::Fence,
            });
        }
        LineBlockKind::FenceBody => {
            spans.push(LineSpan {
                start: 0,
                end: len,
                kind: LineTokenKind::CodeBody,
            });
        }
        LineBlockKind::ThematicBreak => {
            spans.push(LineSpan {
                start: 0,
                end: len,
                kind: LineTokenKind::Rule,
            });
        }
        LineBlockKind::Heading(_) => {
            spans.push(LineSpan {
                start: 0,
                end: len,
                kind: LineTokenKind::Heading,
            });
        }
        LineBlockKind::LinkDef => {
            spans.push(LineSpan {
                start: 0,
                end: len,
                kind: LineTokenKind::Reference,
            });
        }
        LineBlockKind::Blockquote => {
            let bytes = line.as_bytes();
            let mut i = 0;
            while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'>') {
                i += 1;
            }
            if i > 0 {
                spans.push(LineSpan {
                    start: 0,
                    end: i as u32,
                    kind: LineTokenKind::QuoteMarker,
                });
            }
            tokenize_inline(line, i, &mut spans);
        }
        LineBlockKind::ListItem => {
            let prefix_end = parse_list_item(line).map_or(0, |(_, _, end)| end);
            if prefix_end > 0 {
                spans.push(LineSpan {
                    start: 0,
                    end: prefix_end as u32,
                    kind: LineTokenKind::ListMarker,
                });
            }
            tokenize_inline(line, prefix_end, &mut spans);
        }
        LineBlockKind::TableRow => {
            tokenize_table_row(line, &mut spans);
        }
        LineBlockKind::Paragraph => {
            tokenize_inline(line, 0, &mut spans);
        }
    }
    debug_assert!(spans.windows(2).all(|w| w[0].end <= w[1].start));
    debug_assert!(spans.iter().all(|s| {
        let (a, b) = (s.start as usize, s.end as usize);
        a < b && b <= line.len() && line.is_char_boundary(a) && line.is_char_boundary(b)
    }));
    spans
}

fn tokenize_table_row(line: &str, spans: &mut Vec<LineSpan>) {
    let bytes = line.as_bytes();
    let mut seg_start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'|' && (i == 0 || bytes[i - 1] != b'\\') {
            if seg_start < i {
                tokenize_inline_slice(line, seg_start, i, spans);
            }
            spans.push(LineSpan {
                start: i as u32,
                end: (i + 1) as u32,
                kind: LineTokenKind::TablePipe,
            });
            i += 1;
            seg_start = i;
        } else {
            i += 1;
        }
    }
    if seg_start < bytes.len() {
        tokenize_inline_slice(line, seg_start, bytes.len(), spans);
    }
}

fn tokenize_inline(line: &str, from: usize, spans: &mut Vec<LineSpan>) {
    tokenize_inline_slice(line, from, line.len(), spans);
}

/// Scan inline Markdown constructs inside `line[from..to]`, emitting strictly
/// non-overlapping, UTF-8 char-boundary-aligned spans.
fn tokenize_inline_slice(line: &str, from: usize, to: usize, spans: &mut Vec<LineSpan>) {
    let bytes = line.as_bytes();
    let mut i = from;
    while i < to {
        match bytes[i] {
            b'\\' => {
                // Skip escaped ASCII punctuation or next char boundary safely.
                i += 1;
                if i < to {
                    while i < to && !line.is_char_boundary(i) {
                        i += 1;
                    }
                    if i < to {
                        i += line[i..to].chars().next().map_or(1, char::len_utf8);
                    }
                }
            }
            b'`' => {
                let mut ticks = 0usize;
                while i + ticks < to && bytes[i + ticks] == b'`' {
                    ticks += 1;
                }
                if let Some(end) = find_closing_ticks(bytes, i + ticks, to, ticks) {
                    spans.push(LineSpan {
                        start: i as u32,
                        end: end as u32,
                        kind: LineTokenKind::InlineCode,
                    });
                    i = end;
                    continue;
                }
                i += ticks;
            }
            b'*' | b'_' => {
                let ch = bytes[i];
                let doubled = i + 1 < to && bytes[i + 1] == ch;
                if doubled {
                    if let Some(close) = find_pair(bytes, i + 2, to, ch, ch) {
                        if close > i + 2 {
                            spans.push(LineSpan {
                                start: i as u32,
                                end: (close + 2) as u32,
                                kind: LineTokenKind::Strong,
                            });
                            i = close + 2;
                            continue;
                        }
                    }
                } else if let Some(close) = find_single(bytes, i + 1, to, ch) {
                    if close > i + 1 {
                        spans.push(LineSpan {
                            start: i as u32,
                            end: (close + 1) as u32,
                            kind: LineTokenKind::Emphasis,
                        });
                        i = close + 1;
                        continue;
                    }
                }
                i += if doubled { 2 } else { 1 };
            }
            b'~' if i + 1 < to && bytes[i + 1] == b'~' => {
                if let Some(close) = find_pair(bytes, i + 2, to, b'~', b'~') {
                    if close > i + 2 {
                        spans.push(LineSpan {
                            start: i as u32,
                            end: (close + 2) as u32,
                            kind: LineTokenKind::Strike,
                        });
                        i = close + 2;
                        continue;
                    }
                }
                i += 2;
            }
            b'[' => {
                if let Some((end, kind)) = find_link_or_ref(bytes, i, to) {
                    spans.push(LineSpan {
                        start: i as u32,
                        end: end as u32,
                        kind,
                    });
                    i = end;
                    continue;
                }
                i += 1;
            }
            _ => {
                // Advance by one full UTF-8 scalar so CJK & emoji never split.
                i += line[i..to].chars().next().map_or(1, char::len_utf8);
            }
        }
    }
}

fn find_closing_ticks(bytes: &[u8], mut i: usize, to: usize, ticks: usize) -> Option<usize> {
    while i < to {
        if bytes[i] == b'`' {
            let mut n = 0;
            while i + n < to && bytes[i + n] == b'`' {
                n += 1;
            }
            if n == ticks {
                return Some(i + n);
            }
            i += n;
        } else {
            i += 1;
        }
    }
    None
}

fn find_pair(bytes: &[u8], mut i: usize, to: usize, a: u8, b: u8) -> Option<usize> {
    while i + 1 < to {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == a && bytes[i + 1] == b {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn find_single(bytes: &[u8], mut i: usize, to: usize, ch: u8) -> Option<usize> {
    while i < to {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == ch {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn find_link_or_ref(bytes: &[u8], start: usize, to: usize) -> Option<(usize, LineTokenKind)> {
    let mut i = start + 1;
    while i < to {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == b']' {
            break;
        }
        i += 1;
    }
    if i >= to || bytes[i] != b']' {
        return None;
    }
    let after = i + 1;
    if after >= to {
        return None;
    }
    match bytes[after] {
        b'(' => {
            let mut j = after + 1;
            let mut depth = 1usize;
            while j < to {
                if bytes[j] == b'\\' {
                    j += 2;
                    continue;
                }
                match bytes[j] {
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some((j + 1, LineTokenKind::Link));
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            None
        }
        b'[' => {
            let mut j = after + 1;
            while j < to {
                if bytes[j] == b'\\' {
                    j += 2;
                    continue;
                }
                if bytes[j] == b']' {
                    return Some((j + 1, LineTokenKind::Reference));
                }
                j += 1;
            }
            None
        }
        _ => None,
    }
}
