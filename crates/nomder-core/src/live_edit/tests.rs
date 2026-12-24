use super::*;

fn write(raw: &str, selection: (usize, usize), new: &str, caret: usize) -> Result<String, Refusal> {
    let p = Projection::parse(raw)?;
    let change = p.plan(raw, selection, new, caret)?;
    let mut out = raw.to_owned();
    out.replace_range(change.source, &change.replacement);
    assert_eq!(Projection::parse(&out)?.visible, new);
    Ok(out)
}
#[test]
fn unsupported_is_local_and_parser_context_is_never_guessed() {
    for barrier in [
        "[known][ref]",
        "> first\nlazy **quote**",
        "\\*escaped*",
        "a &amp; b",
        "- **task**\n  continuation",
        "  ~~~\n**literal**\n~~~",
    ] {
        let source = format!("# Heading\r\n\r\n{barrier}\n\n**after**\n\n[ref]: link.md\n");
        let expected = format!("Heading\r\n\r\n{barrier}\n\nafter\n\n[ref]: link.md\n");
        let p = Projection::parse(&source).unwrap();
        assert_eq!(p.visible, expected);
        assert!(
            p.runs
                .iter()
                .any(|v| v.style == Style::Heading(1) && &p.visible[v.range.clone()] == "Heading")
        );
        assert!(
            p.runs
                .iter()
                .any(|v| v.style == Style::Strong && &p.visible[v.range.clone()] == "after")
        );
    }
}
#[test]
fn concealed_boundaries_do_not_become_native_deletion_targets() {
    for (r, sel, new, c, expected) in [
        ("a**bold**c", (1, 1), "aoldc", 1, "a**old**c"),
        ("a**bold**c", (5, 5), "abolc", 4, "a**bol**c"),
        ("a**bold**c", (1, 1), "boldc", 0, "**bold**c"),
        ("a**bold**c", (5, 5), "abold", 5, "a**bold**"),
        ("a**bold**c", (1, 1), "a中boldc", 4, "a**中bold**c"),
        ("a**bold**c", (5, 5), "abold中c", 8, "a**bold中**c"),
        ("**中文**", (3, 0), "我文", 3, "**我文**"),
        ("a**aa**a", (2, 2), "aa文aa", 5, "a**a文a**a"),
        ("a**aa**a", (2, 2), "aaaaa", 3, "a**aaa**a"),
        ("**👩🏽‍💻** x", (15, 0), "中 x", 3, "**中** x"),
        (
            "# T\r\n\r\n**t**",
            (5, 5),
            "T\r\n\r\nXt",
            6,
            "# T\r\n\r\n**Xt**",
        ),
    ] {
        assert_eq!(write(r, sel, new, c).unwrap(), expected, "{r:?}/{sel:?}");
    }
    assert!(
        write("a**bold**c", (0, 4), "Qdc", 1).is_err(),
        "crossing hidden syntax needs structural plan"
    );
    assert!(
        write("a**b**c", (1, 2), "ac", 1).is_err(),
        "do not leave two empty delimiters"
    );
    assert!(
        write("**中文**", (1, 1), "坏", 0).is_err(),
        "never split UTF-8"
    );
}
#[test]
fn byte_and_projection_limits_are_explicit() {
    assert!(matches!(
        Projection::parse(&"x".repeat(MAX_SOURCE_BYTES + 1)),
        Err(Refusal::Limit)
    ));
    let src = "**outer *inner***\n\n`code`";
    let p = Projection::parse(src).unwrap();
    assert!(
        p.runs
            .iter()
            .any(|r| r.style == Style::Emphasis && &p.visible[r.range.clone()] == "inner")
    );
    for (v, _) in p
        .visible
        .char_indices()
        .chain(std::iter::once((p.visible.len(), '\0')))
    {
        let (l, r) = p.edges(v).unwrap();
        assert!(l <= r && src.is_char_boundary(l) && src.is_char_boundary(r));
        assert_eq!((p.to_display(l), p.to_display(r)), (v, v));
    }
}

/// The oracle is the *known original wrapped payload*, not our mapping
/// implementation. Exercise both selection directions and every scalar edge,
/// including offsets inside multi-scalar graphemes supplied by a native IME.
#[test]
fn every_payload_edge_preserves_its_markers_and_untouched_source_bytes() {
    let mut verified = 0;
    for payload in ["aaaa", "简中", "cafe\u{301}👩🏽‍💻"] {
        let edges: Vec<_> = payload
            .char_indices()
            .map(|(i, _)| i)
            .chain(std::iter::once(payload.len()))
            .collect();
        for (opener, closer) in [
            ("**", "**"),
            ("*", "*"),
            ("~~", "~~"),
            ("`", "`"),
            ("# ", ""),
        ] {
            let raw = format!("{opener}{payload}{closer}\r\n\r\n```\r\n**untouched**\r\n```");
            let view = Projection::parse(&raw).unwrap();
            let tail = "\r\n\r\n```\r\n**untouched**\r\n```";
            let view_tail = "\r\n\r\n**untouched**";
            assert_eq!(view.visible, format!("{payload}{view_tail}"));
            for &anchor in &edges {
                for &focus in &edges {
                    let (lo, hi) = (anchor.min(focus), anchor.max(focus));
                    let updated = format!("{}界{}", &payload[..lo], &payload[hi..]);
                    assert_eq!(
                        write(&raw, (anchor, focus), &format!("{updated}{view_tail}"), lo + 3).unwrap(),
                        format!("{opener}{updated}{closer}{tail}"),
                        "{raw:?}: {anchor}->{focus}"
                    );
                    verified += 1;
                }
            }
        }
    }
    assert!(verified > 400);
}

#[test]
fn ordinary_punctuation_is_lossless_and_fallbacks_identify_the_real_source_block() {
    let source = "Don't **hide** R&D -- or... C:\\Users.

  ```rs
*raw*
```

[site][ref]

A &amp; **raw**

[ref]: local.md
";
    let p = Projection::parse(source).unwrap();
    assert_eq!(p.visible, source.replacen("**hide**", "hide", 1));
    assert_eq!(p.raw_blocks.len(), 4);
    for (needle, kind) in [
        ("*raw*", RawKind::Code),
        ("site", RawKind::Link),
        ("&amp;", RawKind::Syntax),
        ("[ref]:", RawKind::Gap),
    ] {
        assert_eq!(
            p.raw_at(p.visible.find(needle).unwrap()).unwrap().kind,
            kind
        );
    }
    assert!(p.raw_at(p.visible.find("R&D").unwrap()).is_none());
    assert!(
        p.raw_blocks
            .windows(2)
            .all(|pair| pair[0].range.end <= pair[1].range.start)
    );
}
