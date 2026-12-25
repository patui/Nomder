use super::{Projection, StructuralEdit};

fn prev_boundary(s: &str, at: usize) -> usize {
    let mut i = at;
    loop {
        i -= 1;
        if s.is_char_boundary(i) { return i; }
    }
}
fn next_boundary(s: &str, at: usize) -> usize {
    let mut i = at + 1;
    while i < s.len() && !s.is_char_boundary(i) { i += 1; }
    i
}

fn chain(raw: &str, forward: bool) -> Result<Vec<String>, String> {
    let mut cur = raw.to_string();
    let mut steps = Vec::new();
    for _ in 0..40 {
        let p = Projection::parse(&cur).map_err(|e| format!("parse {e:?}"))?;
        if p.visible.trim().is_empty() { return Ok(steps); }
        let (original, range, cmd) = if forward {
            let end = next_boundary(&p.visible, 0);
            ((0, 0), 0..end, StructuralEdit::Delete)
        } else {
            let end = p.visible.len();
            let start = prev_boundary(&p.visible, end);
            ((end, end), start..end, StructuralEdit::Backspace)
        };
        match p.delete_intent(&cur, original, range, cmd, true) {
            Ok(Some(ch)) => {
                if ch.candidate == cur { return Err(format!("no progress at {cur:?}")); }
                cur = ch.candidate;
                steps.push(cur.clone());
            }
            Ok(None) => return Err(format!("noop at {cur:?} vis {:?}", p.visible)),
            Err(e) => return Err(format!("refused {e:?} at {cur:?} vis {:?}", p.visible)),
        }
    }
    Err(format!("did not empty, last {cur:?}"))
}

const CASES: &[&str] = &[
    "**text**", "*text*", "__text__", "_text_", "~~text~~", "`code`", "[text](https://example.com)",
    "**中**", "a **t** b", "**t** b", "*t* b", "~~t~~ b", "`t` b", "[t](u) b", "***t*** b", "__t__ b", "**天** b",
    "***天气***", "**_天气_**", "**~~天气~~**", "[**天气**](https://example.com)", "[***天气***](url)", "**`code`**", "*_天气_*",
    "# t\n", "## t\n", "# **t**\n", "# ***t***\n", "## ***标题***\n", "# t\n\n后文",
    "> **引用**", "> text", "> > text", "> > ", "> - item", "> > > text",
    "- **条目**", "- item", "- a\n  - subitem", "- a\n  - [ ] subtask", "1. a\n   1. b",
    "- [ ] ***天气***", "> ", "- ", "1. ", "- [ ] ", "# ", "## ",
    "天***",
];

#[test]
fn emptied_constructs_backspace_to_empty_without_refusal() {
    let mut failed = Vec::new();
    for raw in CASES {
        if let Err(e) = chain(raw, false) { failed.push(format!("BS {raw:?}: {e}")); }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn emptied_constructs_delete_forward_without_refusal() {
    let mut failed = Vec::new();
    for raw in CASES {
        if let Err(e) = chain(raw, true) { failed.push(format!("DEL {raw:?}: {e}")); }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn last_character_of_followed_span_removes_concealed_delimiters() {
    let p = Projection::parse("**t** b").unwrap();
    let end = p.visible.find('t').unwrap() + 1;
    let ch = p.delete_intent("**t** b", (end, end), end - 1..end, StructuralEdit::Backspace, true).unwrap().unwrap();
    assert_eq!(ch.candidate, " b");
}

#[test]
fn emptied_heading_with_inline_markers_leaves_no_stray_delimiters() {
    let raw = "# **t**\n";
    let p = Projection::parse(raw).unwrap();
    assert_eq!(p.visible, "t\n");
    let ch = p.delete_intent(raw, (0, 0), 0..1, StructuralEdit::Delete, true).unwrap().unwrap();
    assert_eq!(ch.candidate, "\n");
    let ch = p.delete_intent(raw, (1, 1), 0..1, StructuralEdit::Backspace, true).unwrap().unwrap();
    assert_eq!(ch.candidate, "\n");
}
