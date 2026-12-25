//! #148: the Live Edit deletion matrix over every block widget kind, with the
//! real app table resolver. Every anchored widget (table, image, thematic
//! break, display math, diagram) and every block object (fenced/indented code,
//! HTML) × Delete / Backspace / Cut × selection shape / collapsed gesture is
//! one exact source transaction; partial cuts into code stay refused.
use nomder_core::live_edit::{Projection, StructuralEdit};
use std::ops::Range;

const ANCHORED: [&str; 8] = [
    "| a | b |\n|---|---|\n| 1 | 2 |",
    "| only |\n|---|",
    "![alt](img.png)",
    "---",
    "***",
    "___",
    "$$\nx^2\n$$",
    "```mermaid\ngraph TD; A-->B\n```",
];
const BLOCKS: [&str; 5] = [
    "```rust\nlet a = 1;\n```",
    "~~~\ncode\n~~~",
    "    indented",
    "<div>html</div>",
    "# Title",
];
const ALL_CMDS: [StructuralEdit; 3] = [StructuralEdit::Delete, StructuralEdit::Backspace, StructuralEdit::Cut];

fn view(raw: &str) -> Projection {
    Projection::parse_with_tables(raw, super::tables::resolve).unwrap()
}
fn crlf(s: &str) -> String {
    s.replace('\n', "\r\n")
}
fn nl(v: &str, at: usize) -> usize {
    if v[at..].starts_with("\r\n") { 2 } else { 1 }
}
/// One certified transaction with exact visible postcondition and Undo owner.
fn planned(raw: &str, original: (usize, usize), range: Range<usize>, cmd: StructuralEdit) -> String {
    let p = view(raw);
    let ch = p
        .delete_intent(raw, original, range.clone(), cmd, false)
        .unwrap_or_else(|e| panic!("{raw:?} {original:?} {range:?} {cmd:?}: {e:?}"))
        .unwrap_or_else(|| panic!("{raw:?} {original:?} {range:?} {cmd:?}: no plan"));
    assert_eq!(ch.expected, raw);
    assert_ne!(ch.candidate, raw);
    assert_eq!(ch.next.visible, view(&ch.candidate).visible);
    let (lo, hi) = (original.0.min(original.1), original.0.max(original.1));
    let shown = ch.next.to_display(ch.source_after.0);
    assert_eq!(ch.source_after.0, ch.source_after.1);
    assert!(shown <= lo.max(range.start), "{raw:?} caret {shown} after {original:?}");
    let _ = hi;
    // The Undo owner is the user's real selection (or caret).
    let expect_before = p.object_selection(original.0, original.1).unwrap();
    assert_eq!(ch.source_before, expect_before);
    ch.candidate
}
fn selected(raw: &str, a: usize, b: usize) -> String {
    let mut out = None;
    for original in [(a, b), (b, a)] {
        for cmd in ALL_CMDS {
            let got = planned(raw, original, a..b, cmd);
            if let Some(prev) = &out { assert_eq!(&got, prev, "{raw:?} {cmd:?}"); }
            out = Some(got);
        }
    }
    out.unwrap()
}

#[test]
fn every_anchored_widget_deletes_by_selection_and_collapsed_gesture_lf_and_crlf() {
    for w in ANCHORED {
        for eol in [false, true] {
            let fix = |s: &str| if eol { crlf(s) } else { s.to_owned() };
            let raw = fix(&format!("Para\n\n{w}\n\nTail\n"));
            let p = view(&raw);
            assert_eq!(p.block_object_count(), 1, "{raw:?}");
            let v = p.visible.clone();
            let s = v.find("Para").unwrap() + 4 + nl(&v, 4) + nl(&v, 4 + nl(&v, 4));
            let e = s; // anchored widget: zero-width row
            let n = nl(&v, e);
            let before = s - nl(&v, s - if eol { 2 } else { 1 });
            let one_row = fix("Para\n\n\nTail\n");
            // Select the widget row (with its row break).
            assert_eq!(selected(&raw, s, e + n), one_row, "{raw:?}");
            // Blank row above through the widget row: one separator survives.
            assert_eq!(selected(&raw, before, e + n), fix("Para\n\nTail\n"), "{raw:?}");
            // Blank row above up to the widget row: removing just that blank
            // row when Markdown allows it (e.g. `***` after a paragraph),
            // otherwise the selection reaches (selects) the widget.
            let got = selected(&raw, before, s);
            assert!(
                got == fix("Para\n\n\nTail\n") || got == fix("Para\n\nTail\n") || got == fix(&format!("Para\n{w}\n\nTail\n")),
                "{raw:?} {got:?}"
            );
            // Collapsed: caret on the widget row, Backspace / Delete.
            assert_eq!(planned(&raw, (s, s), before..s, StructuralEdit::Backspace), one_row);
            assert_eq!(planned(&raw, (s, s), s..s + n, StructuralEdit::Delete), one_row);
            // Backspace on the row right after; Delete at the end of the row before.
            assert_eq!(planned(&raw, (e + n, e + n), e..e + n, StructuralEdit::Backspace), one_row);
            assert_eq!(planned(&raw, (before, before), before..s, StructuralEdit::Delete), one_row);
            // With adjacent prose, and whole document.
            let tail = v.find("Tail").unwrap();
            assert_eq!(selected(&raw, 0, e + n), fix("\nTail\n"));
            assert_eq!(selected(&raw, s, tail + 4), fix("Para\n\n\n"));
            assert_eq!(selected(&raw, 0, v.len()), "");
        }
    }
}

#[test]
fn every_block_object_deletes_when_wholly_selected() {
    for w in BLOCKS {
        for eol in [false, true] {
            let fix = |s: &str| if eol { crlf(s) } else { s.to_owned() };
            let raw = fix(&format!("Para\n\n{w}\n\nTail\n"));
            let v = view(&raw).visible;
            let first = v.find("Para").unwrap() + 4;
            let s = first + nl(&v, first) + nl(&v, first + nl(&v, first));
            let e = s + v[s..].find(['\r', '\n']).unwrap();
            let n = nl(&v, e);
            let before = s - nl(&v, s - if eol { 2 } else { 1 });
            assert_eq!(selected(&raw, s, e + n), fix("Para\n\n\nTail\n"), "{raw:?}");
            assert_eq!(selected(&raw, s, e), fix("Para\n\n\n\nTail\n"), "{raw:?}");
            assert_eq!(selected(&raw, before, e + n), fix("Para\n\nTail\n"), "{raw:?}");
            let tail = v.find("Tail").unwrap();
            assert_eq!(selected(&raw, 0, e + n), fix("\nTail\n"), "{raw:?}");
            assert_eq!(selected(&raw, s, tail + 4), fix("Para\n\n\n"), "{raw:?}");
            assert_eq!(selected(&raw, 0, v.len()), "", "{raw:?}");
        }
    }
}

#[test]
fn fixture_with_every_widget_deletes_each_and_keeps_the_rest_byte_exact() {
    let parts = [
        "# Heading", "Para **bold** *it* ~~del~~ `code` [link](https://e.x) end.",
        "| a | b |\n|---|---|\n| 1 | 2 |", "![alt](img.png)", "---", "```rust\nlet a = 1;\n```",
        "    indented", "> quote\n> more", "- one\n- two", "1. first\n2. second", "- [ ] task\n- [x] done",
        "$$\nx^2\n$$", "```mermaid\ngraph TD; A-->B\n```", "<div>html</div>", "***", "Tail",
    ];
    let raw = format!("{}\n", parts.join("\n\n"));
    let p = view(&raw);
    assert_eq!(p.tables.len(), 1);
    assert_eq!(p.images.len(), 1);
    assert_eq!(p.math_objects.len(), 1);
    assert_eq!(p.diagram_objects.len(), 1);
    // Each anchored widget: caret on its row + Delete removes exactly it.
    let anchors: Vec<usize> = p.tables.iter().map(|t| t.anchor)
        .chain(p.images.iter().map(|i| i.anchor))
        .chain(p.math_objects.iter().map(|m| m.anchor))
        .chain(p.diagram_objects.iter().map(|d| d.anchor))
        .chain(p.lines.iter().filter(|l| l.kind == nomder_core::live_edit::LineKind::Rule).map(|l| l.body_start))
        .collect();
    assert_eq!(anchors.len(), 6);
    for at in anchors {
        let out = planned(&raw, (at, at), at..at + 1, StructuralEdit::Delete);
        let next = view(&out);
        assert_eq!(next.block_object_count() + 1, p.block_object_count(), "{out:?}");
        assert_eq!(next.visible.len() + 1, p.visible.len());
        // Exactly one widget (and its row break) went; everything else is
        // byte-for-byte unchanged.
        let hits: Vec<&&str> = parts.iter()
            .filter(|w| raw.replacen(&format!("\n\n{w}\n"), "\n\n", 1) == out).collect();
        assert_eq!(hits.len(), 1, "{out:?}");
    }
    // Each prose/block row selected whole with its break also deletes.
    for part in parts {
        let first_line = part.lines().next().unwrap();
        let shown = view(first_line).visible;
        let Some(at) = p.visible.find(shown.trim_end_matches('\n')) else { continue };
        if shown.trim().is_empty() { continue }
        let end = at + p.visible[at..].find('\n').unwrap() + 1;
        let out = selected(&raw, at, end);
        assert!(out.len() < raw.len(), "{part:?}");
    }
}

#[test]
fn partial_cuts_into_code_or_raw_blocks_stay_refused() {
    for raw in ["Para\n\n```rust\nlet a = 1;\nlet b = 2;\n```\n\nTail\n", "Para\n\n~~~\ncode\n~~~\n\nTail\n"] {
        let p = view(raw);
        let mid = p.visible.find("a = 1").or_else(|| p.visible.find("ode")).unwrap();
        for original in [(0, mid), (mid, 0)] {
            for cmd in ALL_CMDS {
                let r = p.delete_intent(raw, original, 0..mid, cmd, false);
                assert!(!matches!(r, Ok(Some(_))), "{raw:?} {cmd:?} must stay refused");
            }
        }
    }
}

#[test]
fn quote_rows_join_and_headings_delete_with_their_marker() {
    let raw = "> quote\n> more\n";
    let p = view(raw);
    let at = p.visible.find("more").unwrap();
    assert_eq!(planned(raw, (at, at), at - 1..at, StructuralEdit::Backspace), "> quotemore\n");
    assert_eq!(planned(raw, (at - 1, at - 1), at - 1..at, StructuralEdit::Delete), "> quotemore\n");
    let raw = "> **deep**\r\n> more\r\n";
    let p = view(raw);
    let at = p.visible.find("more").unwrap();
    assert_eq!(planned(raw, (at, at), at - 2..at, StructuralEdit::Backspace), "> **deep**more\r\n");
    let raw = "# Heading\n\nBody\n";
    assert_eq!(selected(raw, 0, "Heading".len()), "\n\nBody\n");
}
