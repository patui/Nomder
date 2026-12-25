//! Regression coverage for #113 / #114 / #115 / #119 (Framework 1 literal input).
use super::Projection;

/// Type `insert` at visible caret `at`, through the ordinary planner first and
/// the literal source transaction when the ordinary planner refuses.
fn type_at(raw: &str, at: usize, insert: &str) -> String {
    let p = Projection::parse(raw).unwrap();
    let mut new = p.visible.clone();
    new.insert_str(at, insert);
    if let Ok(c) = p.plan(raw, (at, at), &new, at + insert.len()) {
        let mut s = raw.to_owned();
        s.replace_range(c.source.clone(), &c.replacement);
        return s;
    }
    let c = p
        .literal_input(raw, (at, at), &new, at + insert.len())
        .unwrap_or_else(|e| panic!("{raw:?} + {insert:?}: {e:?}"));
    assert_eq!(c.expected, raw);
    c.candidate
}

fn type_seq(raw: &str, at: usize, text: &str) -> String {
    let mut cur = raw.to_owned();
    let mut caret = at;
    for ch in text.chars() {
        let before = Projection::parse(&cur).unwrap();
        let next = type_at(&cur, caret, &ch.to_string());
        let p = Projection::parse(&next).unwrap();
        // Follow the caret by the typed character in source coordinates.
        let src = before.source_selection(caret, caret).unwrap().0 + ch.len_utf8();
        caret = p.to_display(src);
        cur = next;
    }
    cur
}

#[test]
fn issue_113_empty_heading_accepts_typed_title() {
    assert_eq!(type_at("# \n\nAlpha\n", 2, "T"), "# T\n\nAlpha\n");
    assert_eq!(type_at("## \n\nAlpha\n", 3, "T"), "## T\n\nAlpha\n");
    assert_eq!(type_at("# \n\nAlpha\n", 2, "中"), "# 中\n\nAlpha\n");
    assert_eq!(type_seq("# \n\nAlpha\n", 2, "Title"), "# Title\n\nAlpha\n");
}

#[test]
fn issue_114_blank_line_accepts_list_and_quote_markers() {
    for marker in ["-", "*", "+", ">"] {
        assert_eq!(type_at("\n\nAlpha\n", 0, marker), format!("{marker}\n\nAlpha\n"));
    }
    assert_eq!(type_at("1\n\nAlpha\n", 1, "."), "1.\n\nAlpha\n");
    assert_eq!(type_at("1\n\nAlpha\n", 1, ")"), "1)\n\nAlpha\n");
    assert_eq!(type_at("Alpha\n\n\nOmega\n", 7, "-"), "Alpha\n\n-\nOmega\n");
    assert_eq!(type_at("", 0, "-"), "-");
    // Continuing after the marker: space, then text.
    assert_eq!(type_at("-\n\nAlpha\n", 0, " "), "- \n\nAlpha\n");
    assert_eq!(type_seq("\n\nAlpha\n", 0, "- item"), "- item\n\nAlpha\n");
    assert_eq!(type_seq("\n\nAlpha\n", 0, "> quote"), "> quote\n\nAlpha\n");
}

#[test]
fn issue_115_completing_or_pasting_inline_syntax_is_literal() {
    assert_eq!(type_at("Alpha beta**b*\n", 14, "*"), "Alpha beta**b**\n");
    assert_eq!(type_at("Alpha beta*s\n", 12, "*"), "Alpha beta*s*\n");
    assert_eq!(type_at("Alpha beta`s\n", 12, "`"), "Alpha beta`s`\n");
    assert_eq!(type_at("Alpha beta~~s~\n", 14, "~"), "Alpha beta~~s~~\n");
    assert_eq!(type_at("Alpha beta[a](b\n", 15, ")"), "Alpha beta[a](b)\n");
    assert_eq!(type_at("Alpha beta\n", 10, "**bold**"), "Alpha beta**bold**\n");
    assert_eq!(type_at("Alpha beta\n", 10, "`x`"), "Alpha beta`x`\n");
    assert_eq!(type_at("Alpha beta\n", 10, "[a](b)"), "Alpha beta[a](b)\n");
    assert_eq!(type_at("Alpha\n", 0, "# "), "# Alpha\n");
    assert_eq!(type_seq("Alpha beta\n", 10, "**b**"), "Alpha beta**b**\n");
}

#[test]
fn literal_input_never_turns_a_pure_deletion_into_an_insertion() {
    let raw = "Alpha beta\n";
    let p = Projection::parse(raw).unwrap();
    assert!(p.literal_input(raw, (5, 6), "Alphabeta\n", 5).is_err());
}

#[test]
fn literal_input_result_caret_is_a_reversible_display_caret() {
    for (raw, at, insert) in [
        ("# \n\nAlpha\n", 2, "T"),
        ("\n\nAlpha\n", 0, "-"),
        ("Alpha beta**b*\n", 14, "*"),
        ("Alpha beta[a](b\n", 15, ")"),
    ] {
        let p = Projection::parse(raw).unwrap();
        let mut new = p.visible.clone();
        new.insert_str(at, insert);
        let c = p.literal_input(raw, (at, at), &new, at + insert.len()).unwrap();
        let d = c.next.to_display(c.source_after.0);
        assert_eq!(c.next.source_selection(d, d), Ok(c.source_after), "{raw:?}");
        // Undo restores the exact preimage.
        assert_eq!(c.expected, raw);
    }
}

