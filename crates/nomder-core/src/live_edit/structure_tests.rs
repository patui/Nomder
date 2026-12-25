use super::*;
#[test]
fn annotated_lists_keep_source_spelling_and_structure_outside_the_text_field() {
    let src = "009) First\r\n010) 中文\r\n011) ";
    let v = Projection::parse(src).unwrap();
    assert_eq!(v.visible, "First\r\n中文\r\n");
    assert!(v.raw_blocks.is_empty());
    for (l, marker) in v.lines.iter().zip(["009)", "010)", "011)"]) {
        assert_eq!(
            l.kind,
            LineKind::Numbered {
                spelling: marker.to_owned()
            }
        );
        assert_eq!(v.caret(l.body_start).unwrap(), l.prefix.end);
        assert_eq!(&src[l.prefix.clone()], format!("{marker} "));
    }
    let src = "- Parent\r\n  - [X] Child\r\n  + [ ] ";
    let v = Projection::parse(src).unwrap();
    assert_eq!(v.visible, "Parent\r\nChild\r\n");
    assert_eq!(
        v.lines.iter().map(|l| l.level).collect::<Vec<_>>(),
        [0, 1, 1]
    );
    let (r, b) = v.task_change(src, 1).unwrap();
    assert_eq!(&src[r], "X");
    assert_eq!(b, ' ');
    let (r, b) = v.task_change(src, 2).unwrap();
    assert_eq!(&src[r], " ");
    assert_eq!(b, 'x');
    assert!(v.task_change(src, 0).is_err());
    assert!(v.task_change(&src.replace("[X]", "[ ]"), 1).is_err());
}
#[test]
fn proven_inline_link_only_targets_label_no_url_reconstruction() {
    let src = "Before [中文](./docs/(a).md \"Title\") after\r\n";
    let v = Projection::parse(src).unwrap();
    let k = "Before 中".len();
    assert_eq!(v.visible, "Before 中文 after\r\n");
    assert_eq!(v.runs.len(), 1);
    assert_eq!(v.runs[0].style, Style::Link);
    assert_eq!(&v.visible[v.runs[0].range.clone()], "中文");
    let c = v
        .plan(src, (k, k), "Before 中好文 after\r\n", k + 3)
        .unwrap();
    let mut actual = src.to_owned();
    actual.replace_range(c.source, &c.replacement);
    assert_eq!(actual, "Before [中好文](./docs/(a).md \"Title\") after\r\n");
    for s in [
        "[x][r]\n\n[r]: url",
        "> lazy\ncontinuation",
        "- item\n  wrapped",
        "> - list",
        "- > quote",
        "<https://example.com>",
        "[link\\]](url)",
        "[a [b]](url)",
    ] {
        let v = Projection::parse(s).unwrap();
        assert_eq!(v.visible, s, "{s}");
        assert!(!v.raw_blocks.is_empty(), "{s}");
    }
    // An inline image no longer forces its paragraph to raw source: the link
    // label renders and the image spelling stays literal for the inline picture.
    let v = Projection::parse("[x](url) ![image](a.png)").unwrap();
    assert_eq!(v.visible, "x ![image](a.png)");
    assert!(v.raw_blocks.is_empty());
    assert_eq!(v.inline_images.len(), 1);
}
#[test]
fn directional_cjk_edits_and_cancel_safety_protect_prefixes() {
    for (raw, body) in [
        (
            "+ Before\r\n+ 中文样例\r\n\r\nAfter\r\n",
            "Before\r\n中文样例\r\n\r\nAfter\r\n",
        ),
        ("> Before\r\n> 中文样例\r\n", "Before\r\n中文样例\r\n"),
        (
            "- [X] Before\r\n  - [ ] 中文样例\r\n",
            "Before\r\n中文样例\r\n",
        ),
    ] {
        let p = Projection::parse(raw).unwrap();
        assert_eq!(p.visible, body);
        let a = body.find("中文").unwrap();
        let b = a + "中文".len();
        for old in [(a, b), (b, a)] {
            let c = p
                .plan(raw, old, &body.replace("中文", "测试"), a + 6)
                .unwrap();
            assert_eq!(&raw[c.source.clone()], "中文");
            let mut act = raw.to_owned();
            act.replace_range(c.source, &c.replacement);
            assert_eq!(act, raw.replace("中文", "测试"));
        }
        assert!(
            p.plan(raw, (0, b), &body[b..], 0).is_err(),
            "{raw:?}: do not swallow hidden marker"
        );
    }
}
#[test]
fn body_boundaries_certify_styled_quote_rules_and_mixed_raw() {
    let src = "> **Hello**\r\n> [文](./notes.md)\r\n\r\n***\r\n\r\n```md\r\n- [ ] literal\r\n```";
    let p = Projection::parse(src).unwrap();
    assert_eq!(
        p.visible,
        "Hello\r\n文\r\n\r\n\r\n\r\n- [ ] literal"
    );
    assert_eq!(p.lines.len(), 3);
    assert_eq!(p.lines[0].kind, LineKind::Quote);
    assert_eq!(p.lines[1].row, 1);
    assert_eq!(p.lines[2].kind, LineKind::Rule);
    assert!(p.raw_blocks.is_empty());
    assert_eq!(p.code_blocks.len(),1);
    assert_eq!(p.caret(0).unwrap(), 4);
}
/// Checks output against source spelling deliberately independent of our own endpoints:
/// all character boundaries and both directions; even repeated labels in different links.
#[test]
fn exact_bytes_preserved_for_every_supported_body_selection() {
    for payload in ["aaaa", "é中👩🏽‍💻e\u{301}", "AB"] {
        let edges: Vec<_> = payload
            .char_indices()
            .map(|p| p.0)
            .chain([payload.len()])
            .collect();
        for (open, close) in [
            ("- ", ""),
            ("* ", ""),
            ("+ [X] ", ""),
            ("009) ", ""),
            ("> ", ""),
            ("[", "](./x(a).md 'old')"),
        ] {
            let head = "[same](./first.md)\n\n";
            let tail = "\r\n\r\n[same](./last.md)\n";
            let source = format!("{head}{open}{payload}{close}{tail}");
            let p = Projection::parse(&source).unwrap();
            let base = "same\n\n".len();
            assert_eq!(p.visible, format!("same\n\n{payload}\r\n\r\nsame\n"));
            for &a in &edges {
                for &b in &edges {
                    let mut exp = source.clone();
                    exp.replace_range(
                        head.len() + open.len() + a.min(b)..head.len() + open.len() + a.max(b),
                        "界",
                    );
                    let mut proposed = p.visible.clone();
                    proposed.replace_range(base + a.min(b)..base + a.max(b), "界");
                    let c = p
                        .plan(
                            &source,
                            (base + a, base + b),
                            &proposed,
                            base + a.min(b) + 3,
                        )
                        .unwrap_or_else(|e| panic!("{source:?} {a} ->{b}, {e:?}"));
                    let mut got = source.clone();
                    got.replace_range(c.source, &c.replacement);
                    assert_eq!(got, exp, "{source:?} {a} ->{b}");
                }
            }
        }
    }
}
#[test]
fn no_action_or_ambiguous_edit_can_retarget_a_neighbor() {
    let p = Projection::parse("[a](a)[b](b)").unwrap();
    assert_eq!(p.visible, "ab");
    assert!(p.caret(1).is_err());
    assert!(p.plan("[a](a)[b](b)", (1, 1), "aXb", 2).is_err());
    for s in [
        "---\n\nNext",
        "- [x] Check\n- item",
        "> one\n> two",
        "[x](url) **y**",
    ] {
        let p = Projection::parse(s).unwrap();
        for b in 0..=p.visible.len() {
            if p.visible.is_char_boundary(b) {
                let (lo, hi) = p.edges(b).unwrap();
                assert!(lo <= hi);
                assert!(s.is_char_boundary(lo) && s.is_char_boundary(hi));
                assert_eq!(p.to_display(lo), b);
                assert_eq!(p.to_display(hi), b);
            }
        }
    }
}
#[test]
fn mixed_layout_boundary_oracles_cover_safe_refusal_and_lossless_ordinary_typing() {
    let chunks = [
        "# Head",
        "- Parent",
        "  - [x] Child",
        "> Text",
        "Lazy",
        "009) Foo",
        "---",
        "\t# Code",
        "[lab](a.md)",
        "[a][r]",
        "[r]: a.md",
        "[ ]",
        "\\- literal",
        "*",
        "`,a`",
        "文",
        "e\u{301}",
        "",
        "  ",
        "- [ ]",
        "<div>raw</div>",
    ];
    for sep in ["\r\n", "\n", "\r"] {
        for a in chunks {
            for b in chunks {
                let src = format!("{a}{sep}{b}{sep}{sep}Tail");
                let view = Projection::parse(&src).unwrap_or_else(|e| panic!("{src:?} -> {e:?}"));
                for (offset, _) in view
                    .visible
                    .char_indices()
                    .chain([(view.visible.len(), '\0')])
                {
                    let (lo, hi) = view.edges(offset).unwrap();
                    assert!(
                        lo <= hi && src.is_char_boundary(lo) && src.is_char_boundary(hi),
                        "{src:?} @ {offset}"
                    );
                    assert_eq!(view.to_display(lo), offset);
                    assert_eq!(view.to_display(hi), offset);
                }
                let at = view.visible.rfind("Tail").unwrap() + 2;
                let mut display = view.visible.clone();
                display.insert(at, '好');
                let change = view
                    .plan(&src, (at, at), &display, at + 3)
                    .unwrap_or_else(|e| {
                        panic!("{src:?}: valid separated literal edit unexpectedly rejected: {e:?}")
                    });
                let mut changed = src.clone();
                changed.replace_range(change.source, &change.replacement);
                assert_eq!(changed, format!("{a}{sep}{b}{sep}{sep}Ta好il"));
            }
        }
    }
}
#[test]
fn layout_rejection_keeps_editable_verbatim_whole_rows_with_no_write_and_no_retry_loop() {
    let raw = "# Heading\n\n- [X] 中文\n\n> Quote\n\n[link](a.md)";
    let p = Projection::with_verbatim_rows(raw).unwrap();
    assert_eq!(p.visible, "Heading\n\n- [X] 中文\n\n> Quote\n\nlink");
    assert!(p.lines.is_empty());
    assert_eq!(p.raw_blocks.len(), 2);
    let k = p.visible.find("中文").unwrap() + 3;
    let change = p
        .plan(raw, (k, k), &p.visible.replacen("中文", "中好文", 1), k + 3)
        .unwrap();
    assert!(change.next.lines.is_empty());
    let mut got = raw.to_owned();
    got.replace_range(change.source, &change.replacement);
    assert_eq!(got, raw.replacen("中文", "中好文", 1));
    let many = "- x\n".repeat(MAX_STRUCTURAL_ROWS + 1);
    let p = Projection::parse(&many).unwrap();
    assert_eq!(p.visible, many);
    assert!(p.lines.is_empty());
    assert_eq!(p.raw_blocks[0].kind, RawKind::List);
}
