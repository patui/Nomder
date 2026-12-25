//! #148: unified whole-object deletion in the core planner (no app table
//! resolver here; tables are covered by the app matrix).
use super::{Projection, StructuralEdit};

const CMDS: [StructuralEdit; 3] = [StructuralEdit::Delete, StructuralEdit::Backspace, StructuralEdit::Cut];

fn plan(raw: &str, original: (usize, usize), range: std::ops::Range<usize>, cmd: StructuralEdit) -> String {
    let p = Projection::parse(raw).unwrap();
    let ch = p
        .delete_intent(raw, original, range.clone(), cmd, false)
        .unwrap_or_else(|e| panic!("{raw:?} {original:?} {range:?} {cmd:?}: {e:?}"))
        .unwrap_or_else(|| panic!("{raw:?} {original:?} {range:?} {cmd:?}: none"));
    assert_eq!(ch.expected, raw);
    assert_eq!(ch.source_before, p.object_selection(original.0, original.1).unwrap());
    assert_eq!(ch.source_after.0, ch.source_after.1);
    assert_eq!(Projection::parse(&ch.candidate).unwrap().visible, ch.next.visible);
    ch.candidate
}
fn selected(raw: &str, a: usize, b: usize) -> String {
    let mut got: Option<String> = None;
    for original in [(a, b), (b, a)] {
        for cmd in CMDS {
            let out = plan(raw, original, a..b, cmd);
            if let Some(g) = &got {
                assert_eq!(&out, g);
            }
            got = Some(out);
        }
    }
    got.unwrap()
}

#[test]
fn inventory_lists_every_block_object_once() {
    let raw = "![a](i.png)\n\n---\n\n```\ncode\n```\n\n    indented\n\n<div>x</div>\n\n***\n";
    let p = Projection::parse(raw).unwrap();
    use super::boundary::ObjectKind as K;
    let kinds: Vec<K> = p.block_objects().iter().map(|o| o.kind).collect();
    assert_eq!(p.block_object_count(), 6, "{kinds:?}");
    for k in [K::Image, K::Rule, K::Code, K::IndentedCode, K::Html] {
        assert!(kinds.contains(&k), "{k:?} {kinds:?}");
    }
}

#[test]
fn thematic_break_and_image_rows_delete_by_selection_and_gesture() {
    for w in ["---", "***", "___", "![alt](img.png)"] {
        for crlf in [false, true] {
            let fix = |s: &str| if crlf { s.replace('\n', "\r\n") } else { s.to_owned() };
            let raw = fix(&format!("Para\n\n{w}\n\nTail\n"));
            let p = Projection::parse(&raw).unwrap();
            let n = if crlf { 2 } else { 1 };
            let at = 4 + 2 * n;
            assert_eq!(p.visible[at..].chars().next(), Some(if crlf { '\r' } else { '\n' }), "{raw:?} {:?}", p.visible);
            let one = fix("Para\n\n\nTail\n");
            assert_eq!(selected(&raw, at, at + n), one);
            assert_eq!(plan(&raw, (at + n, at + n), at..at + n, StructuralEdit::Backspace), one);
            assert_eq!(plan(&raw, (at - n, at - n), at - n..at, StructuralEdit::Delete), one);
            assert_eq!(plan(&raw, (at, at), at..at + n, StructuralEdit::Delete), one);
            assert_eq!(plan(&raw, (at, at), at - n..at, StructuralEdit::Backspace), one);
            assert_eq!(selected(&raw, at - n, at + n), fix("Para\n\nTail\n"));
            assert_eq!(selected(&raw, 0, p.visible.len()), "");
        }
    }
}

#[test]
fn code_html_and_indented_blocks_delete_when_wholly_selected_with_neighbours() {
    for (w, shown) in [("```rust\nlet a = 1;\n```", "let a = 1;"), ("    indented", "    indented"), ("<div>x</div>", "<div>x</div>")] {
        let raw = format!("Para\n\n{w}\n\nTail\n");
        let p = Projection::parse(&raw).unwrap();
        let s = p.visible.find(shown).unwrap();
        let e = s + shown.len();
        assert_eq!(selected(&raw, s, e + 1), "Para\n\n\nTail\n", "{raw:?}");
        assert_eq!(selected(&raw, s - 1, e + 1), "Para\n\nTail\n", "{raw:?}");
        assert_eq!(selected(&raw, 0, e + 1), "\nTail\n", "{raw:?}");
        assert_eq!(selected(&raw, s, p.visible.len()), "Para\n\n", "{raw:?}");
    }
}

#[test]
fn whole_heading_text_takes_its_marker_and_quote_rows_join() {
    assert_eq!(selected("# Heading\n\nBody\n", 0, 7), "\n\nBody\n");
    assert_eq!(selected("## **Bold** head\n\nBody\n", 0, 9), "\n\nBody\n");
    let raw = "> one\n> two\n";
    let p = Projection::parse(raw).unwrap();
    let at = p.visible.find("two").unwrap();
    assert_eq!(plan(raw, (at, at), at - 1..at, StructuralEdit::Backspace), "> onetwo\n");
    assert_eq!(plan(raw, (at - 1, at - 1), at - 1..at, StructuralEdit::Delete), "> onetwo\n");
}

#[test]
fn partial_crossings_into_code_stay_refused() {
    let raw = "Para\n\n```\nalpha\nbeta\n```\n\nTail\n";
    let p = Projection::parse(raw).unwrap();
    let mid = p.visible.find("pha").unwrap();
    for (a, b) in [(0, mid), (mid, p.visible.find("Tail").unwrap() + 2)] {
        for original in [(a, b), (b, a)] {
            for cmd in CMDS {
                assert!(!matches!(p.delete_intent(raw, original, a..b, cmd, false), Ok(Some(_))), "{a}..{b} {cmd:?}");
            }
        }
    }
}
