//! Pure YAML frontmatter splitting and flat property parsing (#202).
//!
//! Splits optional leading YAML frontmatter from Markdown source without ever
//! mutating the canonical source bytes. Callers receive exact `rest_offset`
//! byte offsets so Outline headings, Find matches, scroll sync, Live Edit,
//! Undo/Redo, Save, and Local History remain bound to untouched source bytes.

/// Classification of leading YAML frontmatter for preview rendering and
/// privacy-safe structured diagnostics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrontmatterState {
    /// No leading YAML frontmatter (including leading thematic breaks `---`).
    None,
    /// Valid flat top-level `key: value` properties (including empty `---\n---`).
    Properties,
    /// Nested maps/lists, multiline scalars, comments-only, or unparseable YAML.
    YamlFallback,
    /// Opening `---` followed by YAML-like lines with no closing `---` or `...`.
    Unclosed,
}

impl FrontmatterState {
    /// Closed-set static code for structured `app_log` diagnostics.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Properties => "properties",
            Self::YamlFallback => "yaml_fallback",
            Self::Unclosed => "unclosed",
        }
    }
}

/// One flat top-level YAML property row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrontmatterProperty {
    pub key: String,
    pub value: String,
}

/// Rendered representation of a split frontmatter header, if any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FrontmatterBlock<'a> {
    /// Flat top-level `key: value` rows (non-empty).
    Properties(Vec<FrontmatterProperty>),
    /// Raw YAML slice (without opening/closing fences) for quiet fenced `yaml` fallback.
    YamlFallback(&'a str),
    /// Empty frontmatter (`---\n---`) omitted cleanly from preview body.
    Empty,
}

/// Result of splitting optional leading YAML frontmatter from Markdown source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrontmatterSplit<'a> {
    pub state: FrontmatterState,
    pub block: Option<FrontmatterBlock<'a>>,
    pub body: &'a str,
    pub rest_offset: usize,
}

impl<'a> FrontmatterSplit<'a> {
    /// Number of parsed flat properties (0 for none, empty, fallback, or unclosed).
    pub fn property_count(&self) -> usize {
        match &self.block {
            Some(FrontmatterBlock::Properties(props)) => props.len(),
            _ => 0,
        }
    }
}

/// Split leading YAML frontmatter from `source`, returning the structured
/// frontmatter block (if any), the remaining Markdown `body`, and the exact
/// byte offset `rest_offset` where `body` begins in `source`.
pub fn split(source: &str) -> FrontmatterSplit<'_> {
    let none = || FrontmatterSplit {
        state: FrontmatterState::None,
        block: None,
        body: source,
        rest_offset: 0,
    };

    let bom_len = if source.starts_with('\u{FEFF}') {
        '\u{FEFF}'.len_utf8()
    } else {
        0
    };
    let after_bom = &source[bom_len..];

    let Some((open_line, open_end_rel)) = next_line(after_bom) else {
        return none();
    };
    if open_line.trim_end_matches([' ', '\t']) != "---" {
        return none();
    }
    if open_end_rel == open_line.len() {
        return none();
    }

    let yaml_start = bom_len + open_end_rel;
    let mut cursor = yaml_start;
    let mut closing: Option<(usize, usize)> = None;

    while cursor < source.len() {
        let Some((line, line_advance)) = next_line(&source[cursor..]) else {
            break;
        };
        let trimmed = line.trim_end_matches([' ', '\t']);
        if trimmed == "---" || trimmed == "..." {
            closing = Some((cursor, cursor + line_advance));
            break;
        }
        cursor += line_advance;
    }

    let Some((yaml_end, rest_offset)) = closing else {
        let tail = &source[yaml_start..];
        if looks_like_unclosed_frontmatter(tail) {
            return FrontmatterSplit {
                state: FrontmatterState::Unclosed,
                block: None,
                body: source,
                rest_offset: 0,
            };
        }
        return none();
    };

    let raw_yaml = &source[yaml_start..yaml_end];
    if raw_yaml.bytes().all(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n')) {
        return FrontmatterSplit {
            state: FrontmatterState::Properties,
            block: Some(FrontmatterBlock::Empty),
            body: &source[rest_offset..],
            rest_offset,
        };
    }

    if looks_like_thematic_break_prose(raw_yaml) {
        return none();
    }

    match parse_flat_properties(raw_yaml) {
        Some(props) if !props.is_empty() => FrontmatterSplit {
            state: FrontmatterState::Properties,
            block: Some(FrontmatterBlock::Properties(props)),
            body: &source[rest_offset..],
            rest_offset,
        },
        _ => FrontmatterSplit {
            state: FrontmatterState::YamlFallback,
            block: Some(FrontmatterBlock::YamlFallback(trim_trailing_line_endings(raw_yaml))),
            body: &source[rest_offset..],
            rest_offset,
        },
    }
}

fn next_line(s: &str) -> Option<(&str, usize)> {
    if s.is_empty() {
        return None;
    }
    let bytes = s.as_bytes();
    if let Some(nl) = bytes.iter().position(|&b| b == b'\n') {
        let line_end = if nl > 0 && bytes[nl - 1] == b'\r' {
            nl - 1
        } else {
            nl
        };
        Some((&s[..line_end], nl + 1))
    } else {
        let line_end = bytes.len().saturating_sub(usize::from(bytes.ends_with(b"\r")));
        Some((&s[..line_end], bytes.len()))
    }
}

fn trim_trailing_line_endings(s: &str) -> &str {
    s.trim_end_matches(['\r', '\n'])
}

fn looks_like_unclosed_frontmatter(tail: &str) -> bool {
    let Some((first_line, _)) = next_line(tail) else {
        return false;
    };
    let trimmed = first_line.trim_matches([' ', '\t']);
    if trimmed.is_empty() || first_line.starts_with([' ', '\t']) {
        return false;
    }
    has_yaml_mapping_colon(first_line)
}

fn looks_like_thematic_break_prose(raw_yaml: &str) -> bool {
    let mut first_line_blank = false;
    let mut first_non_blank_is_heading = false;
    let mut saw_non_blank = false;
    let mut has_yaml_signal = false;

    let mut cursor = 0;
    let mut line_index = 0usize;
    while cursor < raw_yaml.len() {
        let Some((line, advance)) = next_line(&raw_yaml[cursor..]) else {
            break;
        };
        cursor += advance;
        let trimmed = line.trim_matches([' ', '\t']);
        if trimmed.is_empty() {
            if line_index == 0 {
                first_line_blank = true;
            }
            line_index += 1;
            continue;
        }
        if !saw_non_blank {
            saw_non_blank = true;
            if is_atx_heading(trimmed) {
                first_non_blank_is_heading = true;
            }
        }
        if has_yaml_mapping_colon(line)
            || trimmed.starts_with("- ")
            || trimmed.starts_with('{')
            || trimmed.starts_with('[')
            || trimmed.starts_with(':')
        {
            has_yaml_signal = true;
            break;
        }
        line_index += 1;
    }

    !has_yaml_signal && (first_line_blank || first_non_blank_is_heading)
}

fn is_atx_heading(trimmed: &str) -> bool {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    (1..=6).contains(&hashes)
        && trimmed
            .as_bytes()
            .get(hashes)
            .is_some_and(|&b| b == b' ' || b == b'\t')
}

fn has_yaml_mapping_colon(line: &str) -> bool {
    split_key_value(line).is_some()
}

fn parse_flat_properties(raw_yaml: &str) -> Option<Vec<FrontmatterProperty>> {
    let mut props = Vec::new();
    let mut cursor = 0;

    while cursor < raw_yaml.len() {
        let (line, advance) = next_line(&raw_yaml[cursor..])?;
        cursor += advance;

        let trimmed = line.trim_matches([' ', '\t']);
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('#') {
            continue;
        }
        if line.starts_with([' ', '\t']) || trimmed == "-" || trimmed.starts_with("- ") {
            return None;
        }

        let (raw_key, raw_val) = split_key_value(line)?;
        let key = parse_key(raw_key)?;
        let value = parse_flat_scalar(raw_val)?;
        props.push(FrontmatterProperty { key, value });
    }

    Some(props)
}

fn split_key_value(line: &str) -> Option<(&str, &str)> {
    let bytes = line.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let colon_idx = match bytes[0] {
        b'"' => {
            let mut i = 1;
            let mut escaped = false;
            let mut close = None;
            while i < bytes.len() {
                if escaped {
                    escaped = false;
                } else if bytes[i] == b'\\' {
                    escaped = true;
                } else if bytes[i] == b'"' {
                    close = Some(i);
                    break;
                }
                i += 1;
            }
            let close = close?;
            let after = close + 1;
            let ws = bytes[after..]
                .iter()
                .take_while(|&&b| b == b' ' || b == b'\t')
                .count();
            let idx = after + ws;
            if bytes.get(idx) != Some(&b':') {
                return None;
            }
            idx
        }
        b'\'' => {
            let mut i = 1;
            let mut close = None;
            while i < bytes.len() {
                if bytes[i] == b'\'' {
                    if bytes.get(i + 1) == Some(&b'\'') {
                        i += 2;
                        continue;
                    }
                    close = Some(i);
                    break;
                }
                i += 1;
            }
            let close = close?;
            let after = close + 1;
            let ws = bytes[after..]
                .iter()
                .take_while(|&&b| b == b' ' || b == b'\t')
                .count();
            let idx = after + ws;
            if bytes.get(idx) != Some(&b':') {
                return None;
            }
            idx
        }
        _ => {
            let mut found = None;
            for (i, &b) in bytes.iter().enumerate() {
                if b == b':' {
                    let next = bytes.get(i + 1).copied();
                    if matches!(next, None | Some(b' ' | b'\t')) {
                        found = Some(i);
                        break;
                    }
                }
            }
            found?
        }
    };

    let next = bytes.get(colon_idx + 1).copied();
    if !matches!(next, None | Some(b' ' | b'\t')) {
        return None;
    }

    let raw_key = line[..colon_idx].trim_end_matches([' ', '\t']);
    let raw_val = &line[colon_idx + 1..];
    if raw_key.is_empty() {
        return None;
    }
    Some((raw_key, raw_val))
}

fn parse_key(raw: &str) -> Option<String> {
    if raw.starts_with('"') {
        parse_double_quoted(raw)
    } else if raw.starts_with('\'') {
        parse_single_quoted(raw)
    } else {
        let first = raw.as_bytes().first().copied()?;
        if matches!(
            first,
            b'[' | b']' | b'{' | b'}' | b',' | b'&' | b'*' | b'!' | b'|' | b'>' | b'%' | b'@' | b'\x60' | b'?' | b'#' | b':'
        ) {
            return None;
        }
        Some(raw.to_owned())
    }
}

fn parse_flat_scalar(raw: &str) -> Option<String> {
    let trimmed = raw.trim_matches([' ', '\t']);
    if trimmed.is_empty() {
        return Some(String::new());
    }
    let first = trimmed.as_bytes()[0];
    if matches!(first, b'[' | b'{' | b'|' | b'>' | b'&' | b'*' | b'!') {
        return None;
    }
    if first == b'"' {
        return parse_double_quoted(trimmed);
    }
    if first == b'\'' {
        return parse_single_quoted(trimmed);
    }
    let value = strip_inline_comment(trimmed).trim_end_matches([' ', '\t']);
    Some(value.to_owned())
}

fn parse_single_quoted(s: &str) -> Option<String> {
    let rest = s.strip_prefix('\'')?;
    let bytes = rest.as_bytes();
    let mut out = String::with_capacity(rest.len());
    let mut i = 0;
    let mut closed_at = None;
    while i < bytes.len() {
        if bytes[i] == b'\'' {
            if bytes.get(i + 1) == Some(&b'\'') {
                out.push('\'');
                i += 2;
                continue;
            }
            closed_at = Some(i + 1);
            break;
        }
        let ch = rest[i..].chars().next()?;
        out.push(ch);
        i += ch.len_utf8();
    }
    let after = rest[closed_at?..].trim_start_matches([' ', '\t']);
    if after.is_empty() || after.starts_with('#') {
        Some(out)
    } else {
        None
    }
}

fn parse_double_quoted(s: &str) -> Option<String> {
    let rest = s.strip_prefix('"')?;
    let mut out = String::with_capacity(rest.len());
    let mut chars = rest.char_indices();
    let mut closed_at = None;
    while let Some((idx, ch)) = chars.next() {
        match ch {
            '"' => {
                closed_at = Some(idx + 1);
                break;
            }
            '\\' => {
                let (_, esc) = chars.next()?;
                match esc {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    '/' => out.push('/'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    '0' => out.push('\0'),
                    _ => return None,
                }
            }
            c => out.push(c),
        }
    }
    let after = rest[closed_at?..].trim_start_matches([' ', '\t']);
    if after.is_empty() || after.starts_with('#') {
        Some(out)
    } else {
        None
    }
}

fn strip_inline_comment(s: &str) -> &str {
    let bytes = s.as_bytes();
    for i in 1..bytes.len() {
        if bytes[i] == b'#' && matches!(bytes[i - 1], b' ' | b'\t') {
            return &s[..i];
        }
    }
    s
}

#[cfg(test)]
#[path = "frontmatter_tests.rs"]
mod tests;
