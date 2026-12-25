//! Raw-source fallback blocks ("Editing Markdown source: <kind>") show their
//! exact Markdown spelling, so deletion inside them is a literal source edit.
use super::{Projection, RawKind, StructuralEdit};

const USER_REPRO: &str = "- 模型是否支持自动检测或夹杂，以卡 0a![Untitled](assets/Untitled-0f2db0f5.jpg)对已加载模型的能力核对为\n";

const FALLBACKS: &[(&str, RawKind)] = &[
    ("- list\n  continuation ![a](b.png)\n", RawKind::List),
    ("see ![alt][ref] here\n\n[ref]: b.png\n", RawKind::Image),
    ("> - nested ![a](b.png) text\n", RawKind::List),
    ("- item\n\n    indented code\n", RawKind::List),
    ("> quote\nlazy ![a](b.png)\n", RawKind::Quote),
    ("text <b>html</b> end\n", RawKind::Html),
    ("<div>\nblock\n</div>\n", RawKind::Html),
    ("- item <span>x</span> y\n", RawKind::Html),
    ("see [text][ref] here\n\n[ref]: http://x\n", RawKind::Link),
    ("<https://example.com> x\n", RawKind::Link),
    ("note[^1] here\n\n[^1]: foot\n", RawKind::Syntax),
    ("Setext ![a](b.png)\n===\n", RawKind::Syntax),
    ("para with \\(x\\) math\n", RawKind::Syntax),
    ("math $x^2$ inline\n", RawKind::Math),
    ("- item $x$ y\n", RawKind::Math),
    ("| a | b |\n|---|---|\n| ![i](x.png) | d |\n", RawKind::Table),
    ("```\nunclosed code\n", RawKind::Code),
    ("para\n\n    indented\n    code\n", RawKind::Code),
    ("> ```mermaid\ngraph TD; A-->B\n```\n", RawKind::Mermaid),
    ("[ref]: /url \"title\"\n", RawKind::Gap),
];

fn bounds(s: &str) -> Vec<usize> {
    s.char_indices().map(|(i, _)| i).chain(std::iter::once(s.len())).collect()
}

fn splits_crlf(s: &str, at: usize) -> bool {
    at > 0 && s.as_bytes().get(at - 1) == Some(&b'\r') && s.as_bytes().get(at) == Some(&b'\n')
}

/// Source span removed for a visible range, using the same endpoint mapping.
fn literal(p: &Projection, raw: &str, range: std::ops::Range<usize>) -> Option<String> {
    let (s0, _) = p.source_selection(range.start, range.start).ok()?;
    let (_, s1) = p.source_selection(range.end, range.end).ok()?;
    let mut out = raw.to_string();
    out.replace_range(s0..s1, "");
    Some(out)
}

#[test]
fn every_raw_source_fallback_kind_accepts_literal_deletion_inside_the_block() {
    let mut failures = Vec::new();
    let mut checked = 0;
    for &(raw, kind) in FALLBACKS {
        let p = Projection::parse(raw).unwrap();
        assert!(
            p.raw_blocks.iter().any(|b| b.kind == kind),
            "{raw:?} is not shown as {kind:?}: {:?}",
            p.raw_blocks
        );
        let v = p.visible.clone();
        let bs = bounds(&v);
        for blk in &p.raw_blocks {
            let mut end = blk.range.end;
            let tail = &v[end..];
            if tail.starts_with("\r\n") {
                end += 2;
            } else if tail.starts_with(['\r', '\n']) {
                end += 1;
            }
            let inside: Vec<usize> = bs
                .iter()
                .copied()
                .filter(|&i| blk.range.start <= i && i <= end && !splits_crlf(&v, i))
                .collect();
            let mut ops = Vec::new();
            for (xi, &a) in inside.iter().enumerate() {
                for &b in &inside[xi + 1..] {
                    if b > blk.range.end && a > blk.range.end {
                        continue;
                    }
                    ops.push(((a, b), a..b, StructuralEdit::Backspace, false));
                    ops.push(((b, a), a..b, StructuralEdit::Delete, false));
                    ops.push(((a, b), a..b, StructuralEdit::Cut, false));
                }
            }
            for &c in &inside {
                if c > blk.range.end {
                    continue;
                }
                let i = bs.iter().position(|&x| x == c).unwrap();
                if i > 0 && bs[i - 1] >= blk.range.start {
                    ops.push(((c, c), bs[i - 1]..c, StructuralEdit::Backspace, true));
                }
                if i + 1 < bs.len() && bs[i + 1] <= end && !splits_crlf(&v, bs[i + 1]) {
                    ops.push(((c, c), c..bs[i + 1], StructuralEdit::Delete, true));
                }
            }
            for (orig, range, cmd, join) in ops {
                checked += 1;
                match p.delete_intent(raw, orig, range.clone(), cmd, join) {
                    Ok(Some(ch)) => {
                        let want = literal(&p, raw, range.clone()).unwrap();
                        if ch.candidate != want {
                            failures.push(format!("{raw:?} {orig:?} {range:?} {cmd:?}: got {:?}, literal {want:?}", ch.candidate));
                        }
                        assert_eq!(ch.source_after.0, ch.source_after.1);
                        Projection::parse(&ch.candidate).unwrap();
                    }
                    Ok(None) => failures.push(format!("{raw:?} {orig:?} {range:?} {cmd:?}: noop")),
                    Err(e) => failures.push(format!("{raw:?} {orig:?} {range:?} {:?} {cmd:?}: {e:?}", &v[range.clone()])),
                }
            }
        }
    }
    assert!(checked > 10_000, "coverage too small: {checked}");
    assert!(failures.is_empty(), "{} failures:\n{}", failures.len(), failures.iter().take(40).cloned().collect::<Vec<_>>().join("\n"));
}

#[test]
fn user_repro_list_item_with_inline_image_is_rich_and_deletes_the_image_atomically() {
    // #160: the owner's list item is no longer a raw-source fallback. The
    // picture is painted over the literal spelling, and deleting that spelling
    // (whole image) is an ordinary exact source edit.
    let raw = USER_REPRO;
    let p = Projection::parse(raw).unwrap();
    assert!(p.raw_blocks.is_empty(), "{:?}", p.raw_blocks);
    assert_eq!(p.inline_images.len(), 1);
    let image = p.inline_images[0].display.clone();
    assert_eq!(&p.visible[image.clone()], "![Untitled](assets/Untitled-0f2db0f5.jpg)");
    let without_image = raw.replace("![Untitled](assets/Untitled-0f2db0f5.jpg)", "");
    for (orig, cmd) in [((image.end, image.end), StructuralEdit::Backspace), ((image.start, image.start), StructuralEdit::Delete), ((image.start, image.end), StructuralEdit::Cut)] {
        let ch = p.delete_intent(raw, orig, image.clone(), cmd, false).unwrap().unwrap();
        assert_eq!(ch.candidate, without_image, "{cmd:?}");
        assert!(ch.next.inline_images.is_empty());
    }
}

#[test]
fn forward_delete_of_the_line_ending_after_a_raw_block_is_literal() {
    let raw = "intro\n\n- list\n  continuation ![a](b.png)\n\noutro\n";
    let p = Projection::parse(raw).unwrap();
    let end = p.raw_blocks[0].range.end;
    let ch = p.delete_intent(raw, (end, end), end..end + 1, StructuralEdit::Delete, true).unwrap().unwrap();
    assert_eq!(ch.candidate, "intro\n\n- list\n  continuation ![a](b.png)\noutro\n");
}
