//! Regression coverage: whitespace typed at the right edge of a concealed
//! inline span (bold, italic, strikethrough, inline code, link) exits the span.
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
    p.literal_input(raw, (at, at), &new, at + insert.len())
        .unwrap_or_else(|e| panic!("{raw:?} + {insert:?}: {e:?}"))
        .candidate
}

/// Visible offset of the right edge of the first occurrence of `text`.
fn right_edge(raw: &str, text: &str) -> usize {
    let p = Projection::parse(raw).unwrap();
    p.visible.find(text).unwrap() + text.len()
}

fn type_seq(raw: &str, at: usize, text: &str) -> String {
    let mut cur = raw.to_owned();
    let mut caret = at;
    for ch in text.chars() {
        let before = Projection::parse(&cur).unwrap();
        let next = type_at(&cur, caret, &ch.to_string());
        let p = Projection::parse(&next).unwrap();
        let src = before.source_selection(caret, caret).unwrap().0;
        // The inserted bytes follow the (possibly relocated) insertion point.
        let inserted_at = if ch == ' ' {
            before.inline_right_edge_exit(src)
        } else {
            src
        };
        caret = p.to_display(inserted_at + ch.len_utf8());
        cur = next;
    }
    cur
}

#[test]
fn space_at_right_edge_exits_every_concealed_inline_span() {
    for (raw, text, want) in [
        ("**天不错吧天气**\n", "天不错吧天气", "**天不错吧天气** \n"),
        ("__天不错吧天气__\n", "天不错吧天气", "__天不错吧天气__ \n"),
        ("*斜体*\n", "斜体", "*斜体* \n"),
        ("_斜体_\n", "斜体", "_斜体_ \n"),
        ("~~删除~~\n", "删除", "~~删除~~ \n"),
        ("`code`\n", "code", "`code` \n"),
        ("[text](https://example.com)\n", "text", "[text](https://example.com) \n"),
        ("**天不错吧天气** tail\n", "天不错吧天气", "**天不错吧天气**  tail\n"),
        ("**a**b\n", "a", "**a** b\n"),
        ("**a**.\n", "a", "**a** .\n"),
        ("- **bold**\n", "bold", "- **bold** \n"),
        ("> **bold**\n", "bold", "> **bold** \n"),
        ("# **bold**\n", "bold", "# **bold** \n"),
        ("**a**\r\n", "a", "**a** \r\n"),
    ] {
        let at = right_edge(raw, text);
        assert_eq!(type_at(raw, at, " "), want, "{raw:?}");
        // The span stays rendered: the visible text only gains the space.
        let next = Projection::parse(want).unwrap();
        let before = Projection::parse(raw).unwrap();
        let mut visible = before.visible.clone();
        visible.insert(at, ' ');
        assert_eq!(next.visible, visible, "{raw:?}");
    }
}

#[test]
fn nested_spans_exit_outside_every_closing_delimiter() {
    for (raw, text, want) in [
        ("**[link](url)**\n", "link", "**[link](url)** \n"),
        ("[**b**](url)\n", "b", "[**b**](url) \n"),
        ("***b***\n", "b", "***b*** \n"),
        ("**a *b***\n", "a b", "**a *b*** \n"),
        ("`code` and [x](y)\n", "x", "`code` and [x](y) \n"),
    ] {
        let at = right_edge(raw, text);
        assert_eq!(type_at(raw, at, " "), want, "{raw:?}");
    }
    // Inner italic ends while the bold continues: leave only the italic.
    let raw = "**a *b* c**\n";
    let at = right_edge(raw, "a b");
    assert_eq!(type_at(raw, at, " "), "**a *b*  c**\n");
}

#[test]
fn text_after_the_exit_space_stays_outside_the_span() {
    for (raw, text, want) in [
        ("**天不错吧天气**\n", "天不错吧天气", "**天不错吧天气** xy\n"),
        ("[text](https://example.com)\n", "text", "[text](https://example.com) xy\n"),
        ("`code`\n", "code", "`code` xy\n"),
        ("~~删除~~\n", "删除", "~~删除~~ xy\n"),
        ("*斜体*\n", "斜体", "*斜体* xy\n"),
        ("**[link](url)**\n", "link", "**[link](url)** xy\n"),
    ] {
        let at = right_edge(raw, text);
        assert_eq!(type_seq(raw, at, " xy"), want, "{raw:?}");
    }
}

#[test]
fn non_space_typing_and_inner_spaces_keep_editing_the_span() {
    // Letters at the right edge still extend the span.
    assert_eq!(type_at("**天不错吧天气**\n", right_edge("**天不错吧天气**\n", "天不错吧天气"), "x"), "**天不错吧天气x**\n");
    assert_eq!(type_at("[text](https://example.com)\n", 4, "x"), "[textx](https://example.com)\n");
    assert_eq!(type_at("`code`\n", 4, "x"), "`codex`\n");
    // Spaces in the middle of a span stay inside it.
    assert_eq!(type_at("**天不错吧天气**\n", 6, " "), "**天不 错吧天气**\n");
    assert_eq!(type_at("[text](https://example.com)\n", 2, " "), "[te xt](https://example.com)\n");
    assert_eq!(type_at("`code`\n", 2, " "), "`co de`\n");
    // A space at the left edge keeps the previous (inside) affinity.
    assert_eq!(type_at("[text](https://example.com)\n", 0, " "), "[ text](https://example.com)\n");
    // Already outside the closing delimiter: unchanged.
    assert_eq!(type_at("**a**\n", 2, " "), "**a**\n ");
}

#[test]
fn exit_offset_only_moves_from_a_closing_content_edge() {
    let p = Projection::parse("**[link](url)**\n").unwrap();
    assert_eq!(p.inline_right_edge_exit(7), 15);
    assert_eq!(p.inline_right_edge_exit(3), 3);
    assert_eq!(p.inline_right_edge_exit(15), 15);
    assert!(super::inline_exit::is_exit_whitespace(" "));
    assert!(super::inline_exit::is_exit_whitespace("\u{3000}"));
    assert!(!super::inline_exit::is_exit_whitespace(""));
    assert!(!super::inline_exit::is_exit_whitespace("\n"));
    assert!(!super::inline_exit::is_exit_whitespace(" a"));
}
