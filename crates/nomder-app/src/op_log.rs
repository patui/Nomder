//! Privacy-safe descriptions of editor context and formatting outcomes (#14).
//!
//! Everything here is derived from the source but only classifications,
//! offsets and counts are returned: block prefix kind, neighbour character
//! classes, line geometry. No document text is ever copied into a record.
use nomder_core::formatting::{Action, Rejection};

const TICK: char = '\u{60}';


fn inline_action(action: Action) -> bool {
    matches!(action, Action::Bold | Action::Italic | Action::Strike | Action::Code)
}

pub(crate) fn rejection_name(r: Rejection) -> &'static str {
    match r {
        Rejection::SelectText => "select_text",
        Rejection::Unsupported => "unsupported",
        Rejection::TooLarge => "too_large",
    }
}

/// Stable code for a user-facing formatting notice.
pub(crate) fn notice_code(notice: &str) -> &'static str {
    match notice {
        "Select text to format." => "select_text",
        "This selection cannot be formatted safely." => "cannot_format_safely",
        "Select a smaller range to format." => "range_too_large",
        "Finish text composition or use one caret to format." => "composition_or_multiple_carets",
        "The document or selection changed. Try the command again." => "stale_target",
        "Formatting would exceed the document editing limit." => "document_limit",
        "Formatting would exceed the editor's input limit." => "input_limit",
        "This command cannot safely change this line." => "slash_line_unsafe",
        _ => "other_notice",
    }
}

/// Character class next to the caret. Delimiter characters are Markdown
/// syntax, so naming them is safe; letters, digits and symbols are only
/// classified.
pub(crate) fn char_class(c: Option<char>) -> &'static str {
    match c {
        None => "eof",
        Some('\n' | '\r') => "newline",
        Some(' ') => "space",
        Some('\t') => "tab",
        Some('*') => "delim:*",
        Some('_') => "delim:_",
        Some('~') => "delim:~",
        Some(TICK) => "delim:backtick",
        Some('\\') => "delim:backslash",
        Some('[') => "delim:[",
        Some(']') => "delim:]",
        Some('(') => "delim:(",
        Some(')') => "delim:)",
        Some('<') => "delim:<",
        Some('>') => "delim:>",
        Some('$') => "delim:$",
        Some('!') => "delim:!",
        Some('#') => "delim:#",
        Some('|') => "delim:|",
        Some('-') => "punct:-",
        Some('+') => "punct:+",
        Some('.') => "punct:.",
        Some(c) if c.is_alphanumeric() && c.is_ascii() => "word",
        Some(c) if c.is_alphanumeric() => "word_non_ascii",
        Some(c) if c.is_ascii_punctuation() => "punct",
        Some(_) => "symbol",
    }
}

fn ambiguous(c: char) -> bool {
    matches!(c, '*' | '_' | '~' | '\u{60}' | '\\' | '[' | ']' | '(' | ')' | '<' | '>' | '$' | '!' | '#' | '|')
}

fn fence_line(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with("\u{60}\u{60}\u{60}") || t.starts_with("~~~")
}

pub(crate) fn fences_above_odd(source: &str, line_start: usize) -> bool {
    source[..line_start].lines().filter(|l| fence_line(l)).count() % 2 == 1
}

/// Classify a line's leading block marker. Mirrors the planner's prefix kinds
/// closely enough for diagnosis; "invalid" means an unrecognized container.
pub(crate) fn prefix_kind(line: &str) -> (&'static str, usize) {
    let indent = line.bytes().take_while(|&c| c == b' ').count();
    let content = &line[indent..];
    if content.starts_with('\t') {
        return ("invalid_tab_indent", indent);
    }
    if content.is_empty() {
        return (if indent > 0 { "blank_indented" } else { "blank" }, indent);
    }
    let hashes = content.bytes().take_while(|&c| c == b'#').count();
    if (1..=6).contains(&hashes) && content.as_bytes().get(hashes) == Some(&b' ') {
        return ("heading", indent + hashes + 1);
    }
    for marker in ["- ", "+ ", "* "] {
        if let Some(rest) = content.strip_prefix(marker) {
            for check in ["[ ] ", "[x] ", "[X] ", "[~] "] {
                if rest.starts_with(check) {
                    return (if indent > 3 { "nested_task" } else { "task" }, indent + marker.len() + check.len());
                }
            }
            if rest.trim().is_empty() || (rest.trim().len() >= 2 && rest.trim().bytes().all(|b| matches!(b, b'-' | b'*' | b' '))) {
                return ("thematic_break_or_empty_item", indent + marker.len());
            }
            return (if indent > 3 { "nested_bullet" } else { "bullet" }, indent + marker.len());
        }
    }
    if content.len() >= 3 && content.trim_end().bytes().all(|b| matches!(b, b'-' | b' ')) && content.contains('-') {
        return ("thematic_break", indent);
    }
    if content.len() >= 3 && content.trim_end().bytes().all(|b| b == b'*') {
        return ("thematic_break", indent);
    }
    let digits = content.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=9).contains(&digits) && (content[digits..].starts_with(". ") || content[digits..].starts_with(") ")) {
        return (if indent > 3 { "nested_number" } else { "number" }, indent + digits + 2);
    }
    if let Some(rest) = content.strip_prefix("> ") {
        if rest.trim_start().starts_with('>') {
            return ("nested_quote", indent + 2);
        }
        return ("quote", indent + 2);
    }
    if content.starts_with('>') {
        return ("quote_no_space", indent + 1);
    }
    if fence_line(content) {
        return ("fence", indent);
    }
    if content.starts_with('|') {
        return ("table_row", indent);
    }
    if content.starts_with('<') {
        return ("html", indent);
    }
    if content.starts_with('=') && content.trim_end().bytes().all(|b| b == b'=') {
        return ("setext_underline", indent);
    }
    if indent > 3 {
        return ("indented_code_or_nested", indent);
    }
    ("plain", indent)
}

pub(crate) struct LineInfo {
    pub line_no: usize,
    pub start: usize,
    pub end: usize,
}

pub(crate) fn line_at(source: &str, at: usize) -> LineInfo {
    let at = at.min(source.len());
    let bytes = source.as_bytes();
    let start = bytes[..at].iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
    let end = bytes[at..].iter().position(|&b| b == b'\n').map_or(source.len(), |i| i + at);
    let end = if end > start && bytes[end - 1] == b'\r' { end - 1 } else { end };
    let line_no = bytes[..start].iter().filter(|&&b| b == b'\n').count() + 1;
    LineInfo { line_no, start, end }
}

pub(crate) fn line_ending(source: &str, end: usize) -> &'static str {
    let bytes = source.as_bytes();
    if end >= source.len() {
        return "eof";
    }
    match bytes[end] {
        b'\n' if end > 0 && bytes[end - 1] == b'\r' => "crlf",
        b'\n' => "lf",
        b'\r' => "crlf",
        _ => "eof",
    }
}

/// Sanitized context of one caret/selection.
pub(crate) fn caret_context(source: &str, anchor: usize, focus: usize) -> Vec<(&'static str, crate::app_log::Value)> {
    use crate::app_log::Value::{Code, Count, Flag};
    let mut f = Vec::with_capacity(24);
    let len = source.len();
    let a = anchor.min(len);
    let b = focus.min(len);
    let (lo, hi) = (a.min(b), a.max(b));
    f.push(("anchor", Count(anchor as u64)));
    f.push(("focus", Count(focus as u64)));
    f.push(("selection_len", Count((hi - lo) as u64)));
    f.push(("backward", Flag(anchor > focus)));
    f.push(("doc_len", Count(len as u64)));
    let boundary_ok = source.is_char_boundary(a) && source.is_char_boundary(b);
    f.push(("boundary_ok", Flag(boundary_ok)));
    if !boundary_ok {
        return f;
    }
    let line = line_at(source, b);
    let text = &source[line.start..line.end];
    let (kind, prefix_len) = prefix_kind(text);
    f.push(("line", Count(line.line_no as u64)));
    f.push(("col", Count((b - line.start) as u64)));
    f.push(("line_len", Count(text.len() as u64)));
    f.push(("line_ending", Code(line_ending(source, line.end))));
    f.push(("line_blank", Flag(text.trim().is_empty())));
    f.push(("trailing_spaces", Count(text.bytes().rev().take_while(|&c| c == b' ').count() as u64)));
    f.push(("prefix_kind", Code(kind)));
    f.push(("prefix_len", Count(prefix_len as u64)));
    f.push(("in_prefix", Flag(b - line.start < prefix_len)));
    f.push((
        "after_prefix_only_spaces",
        Flag(b >= line.start + prefix_len
            && b <= line.end
            && source.as_bytes()[b..line.end].iter().all(|&c| c == b' ')),
    ));
    f.push(("prev_char_class", Code(char_class(source[..b].chars().next_back()))));
    f.push(("next_char_class", Code(char_class(source[b..].chars().next()))));
    if lo != hi {
        let selected = &source[lo..hi];
        f.push(("selection_multiline", Flag(selected.contains(['\n', '\r']))));
        f.push(("selection_blank", Flag(selected.trim().is_empty())));
        let first = line_at(source, lo);
        let (_, first_prefix) = prefix_kind(&source[first.start..first.end]);
        f.push(("selection_starts_in_prefix", Flag(lo - first.start < first_prefix)));
        f.push(("selection_lines", Count(selected.matches('\n').count() as u64 + 1)));
    }
    f.push(("fences_above_odd", Flag(fences_above_odd(source, line.start))));
    f
}

/// Best-effort specific sub-reason for a refused formatting command. The
/// planner only returns a coarse Rejection; this re-derives which guard most
/// likely fired from sanitized context, and is labelled as a diagnosis.
pub(crate) fn refusal_detail_impl(
    source: &str,
    selection: [usize; 2],
    action: Action,
    rejection: Rejection,
    planner: &str,
) -> &'static str {
    let [anchor, focus] = selection;
    let len = source.len();
    if anchor > len || focus > len || !source.is_char_boundary(anchor) || !source.is_char_boundary(focus) {
        return "not_char_boundary";
    }
    match rejection {
        Rejection::TooLarge => return "range_too_large",
        Rejection::SelectText => return "empty_or_blank_selection",
        Rejection::Unsupported => {}
    }
    let (lo, hi) = (anchor.min(focus), anchor.max(focus));
    let line = line_at(source, lo);
    let text = &source[line.start..line.end];
    let (kind, prefix_len) = prefix_kind(text);
    if !inline_action(action) {
        if kind.starts_with("invalid") || kind.starts_with("nested") {
            return "prefix_invalid";
        }
        if source[lo..hi].contains('\n') {
            return "multiline_block_context";
        }
        return "block_context_unsupported";
    }
    if lo == hi {
        let prev = source[..lo].chars().next_back();
        let next = source[lo..].chars().next();
        if prev.is_some_and(ambiguous) || next.is_some_and(ambiguous) {
            return "ambiguous_neighbor";
        }
        if lo - line.start < prefix_len && !text.trim().is_empty() {
            return "inside_block_marker";
        }
        if matches!(kind, "thematic_break" | "setext_underline") {
            return "rule_or_setext_line";
        }
        if kind.starts_with("invalid") || kind == "nested_quote" {
            return "prefix_invalid";
        }
        if fences_above_odd(source, line.start) || kind == "fence" {
            return "inside_protected_span";
        }
        if matches!(kind, "indented_code_or_nested" | "table_row" | "html") {
            return "inside_protected_span";
        }
        if planner == "plan_caret" {
            return "not_plain_slot_or_whole_doc_proof_failed";
        }
        return "unsupported_caret_context";
    }
    let selected = &source[lo..hi];
    if selected.contains(['\n', '\r']) {
        return "multiline_selection";
    }
    if lo - line.start < prefix_len {
        if first_content_end(line.start, prefix_len) >= hi {
            return "marker_only_selection";
        }
        if kind.starts_with("invalid") {
            return "prefix_invalid";
        }
    }
    if kind.starts_with("invalid") && selected.trim_start().starts_with(['-', '+', '*', '>', '#']) {
        return "prefix_invalid";
    }
    if fences_above_odd(source, line.start) || selected.contains(TICK) || selected.contains('$') {
        return "inside_protected_span";
    }
    "ambiguous_neighbor_or_whole_doc_proof_failed"
}

fn first_content_end(line_start: usize, prefix_len: usize) -> usize {
    line_start + prefix_len
}

use std::cell::Cell;

thread_local! {
    static TRIGGER: Cell<&'static str> = const { Cell::new("command") };
    /// Set while a logged command runs its planner, so apply_format_patch can
    /// report the final outcome (the patch can still be refused there).
    static PENDING: Cell<Option<Pending>> = const { Cell::new(None) };
}

#[derive(Clone, Copy)]
pub(crate) struct Pending;

pub(crate) fn set_trigger(trigger: &'static str) {
    TRIGGER.with(|t| t.set(trigger));
}
pub(crate) fn trigger() -> &'static str {
    TRIGGER.with(|t| t.get())
}
pub(crate) fn set_pending(p: Option<Pending>) {
    PENDING.with(|c| c.set(p));
}
pub(crate) fn take_pending() -> Option<Pending> {
    PENDING.with(|c| c.take())
}

pub(crate) fn mode_name(mode: crate::workspace::Mode) -> &'static str {
    match mode {
        crate::workspace::Mode::Editor => "editor",
        crate::workspace::Mode::Live => "live",
        crate::workspace::Mode::Split => "split",
        crate::workspace::Mode::Preview => "preview",
    }
}

thread_local! {
    static OUTCOME: std::cell::RefCell<Option<Outcome>> = const { std::cell::RefCell::new(None) };
}
#[derive(Default, Clone, Copy)]
struct Outcome {
    planner: &'static str,
    outcome: &'static str,
    reason: Option<&'static str>,
    detail: Option<&'static str>,
}

/// Record the planner path and outcome of the formatting command in flight.
/// An empty planner keeps the planner recorded earlier.
pub(crate) fn planned(planner: &'static str, outcome: &'static str, reason: Option<&'static str>, detail: Option<&'static str>) {
    OUTCOME.with(|o| {
        let mut o = o.borrow_mut();
        let prev = o.unwrap_or_default();
        *o = Some(Outcome {
            planner: if planner.is_empty() { prev.planner } else { planner },
            outcome,
            reason,
            detail,
        });
    });
}

pub(crate) fn refusal_detail(source: &str, selection: [usize; 2], action: Action, rejection: Rejection) -> &'static str {
    let planner = if selection[0] == selection[1] && inline_action(action) { "plan_caret" } else { "plan" };
    refusal_detail_impl(source, selection, action, rejection, planner)
}

use crate::app_log::{Level, Value};

pub(crate) struct CommandTrace {
    action: &'static str,
    trigger: &'static str,
    id: Option<u64>,
    revision: Option<u64>,
    fields: Vec<(&'static str, Value)>,
}
impl CommandTrace {
    pub(crate) fn begin(s: &crate::workspace::State, action: &'static str) -> Self {
        OUTCOME.with(|o| *o.borrow_mut() = None);
        let mut fields = Vec::with_capacity(32);
        let doc = s.active_doc();
        fields.push(("trigger", Value::Code(trigger())));
        fields.push(("action", Value::Code(action)));
        let mut revision = None;
        if let Some(d) = doc {
            revision = Some(d.editor().content_revision());
            fields.push(("mode", Value::Code(mode_name(d.mode))));
            fields.push(("composing", Value::Flag(d.editor().is_composing())));
            fields.push(("read_only", Value::Flag(!d.editable())));
            fields.push(("large_file", Value::Flag(d.large.is_some())));
            fields.push(("disk_conflict", Value::Flag(d.disk_changed)));
            fields.push(("format_surface", Value::Flag(s.can_format_source())));
            let e = d.editor();
            fields.extend(caret_context(&e.text, e.anchor, e.focus));
        } else {
            fields.push(("no_document", Value::Flag(true)));
        }
        set_pending(Some(Pending));
        CommandTrace { action, trigger: trigger(), id: doc.map(|d| d.id), revision, fields }
    }
    pub(crate) fn finish(mut self, s: &crate::workspace::State) {
        set_pending(None);
        let recorded = OUTCOME.with(|o| o.borrow_mut().take());
        let doc = s.active_doc().filter(|d| Some(d.id) == self.id);
        let after = doc.map(|d| d.editor().content_revision());
        let changed = after != self.revision;
        let notice = s
            .formatting
            .notice
            .filter(|(owner, _)| Some(*owner) == self.id)
            .map(|(_, n)| n);
        let (outcome, reason, detail, planner) = match recorded {
            Some(o) if o.outcome == "planned" => (
                if changed { "applied" } else { "noop" },
                o.reason,
                o.detail,
                o.planner,
            ),
            Some(o) => (o.outcome, o.reason, o.detail, o.planner),
            None => {
                // Insert commands, slash commands and early returns.
                if changed {
                    ("applied", None, None, "insert_or_dispatch")
                } else if let Some(n) = notice {
                    ("rejected", Some(notice_code(n)), Some(notice_code(n)), "insert_or_dispatch")
                } else {
                    ("noop", Some("no_change"), None, "insert_or_dispatch")
                }
            }
        };
        let _ = self.action;
        let _ = self.trigger;
        self.fields.push(("planner", Value::Code(planner)));
        self.fields.push(("outcome", Value::Code(outcome)));
        if let Some(r) = reason {
            self.fields.push(("reason", Value::Code(r)));
        }
        if let Some(d) = detail {
            self.fields.push(("detail", Value::Code(d)));
        }
        if let Some(n) = notice {
            self.fields.push(("notice", Value::Code(notice_code(n))));
        }
        if let Some(d) = doc {
            let e = d.editor();
            self.fields.push(("after_anchor", Value::Count(e.anchor as u64)));
            self.fields.push(("after_focus", Value::Count(e.focus as u64)));
            self.fields.push(("after_doc_len", Value::Count(e.text.len() as u64)));
        }
        let level = if outcome == "rejected" { Level::Warn } else { Level::Info };
        crate::app_log::log(level, "format", "editor_command", &self.fields);
        set_trigger("command");
    }
}

/// Enter pressed in the source editor: list continuation applied, or handed to
/// the native editor.
pub(crate) fn enter_key(s: &crate::workspace::State, outcome: &'static str) {
    let mut fields = vec![
        ("trigger", Value::Code("shortcut")),
        ("planner", Value::Code("plan_list_enter")),
        ("outcome", Value::Code(outcome)),
    ];
    if let Some(d) = s.active_doc() {
        fields.push(("mode", Value::Code(mode_name(d.mode))));
        let e = d.editor();
        fields.extend(caret_context(&e.text, e.anchor, e.focus));
    }
    crate::app_log::log(Level::Info, "operation", "enter", &fields);
}


/// Generic user operation with a few static fields.
pub(crate) fn operation(level: Level, event: &'static str, fields: &[(&'static str, Value)]) {
    crate::app_log::log(level, "operation", event, fields);
}
