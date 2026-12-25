//! Regression coverage for #110 / #117 / #120 (edit-command layer).
use super::{Projection, StructuralEdit};

fn apply(
    raw: &str,
    sel: (usize, usize),
    cmd: StructuralEdit,
) -> (String, (usize, usize)) {
    let p = Projection::parse(raw).unwrap();
    let c = p
        .structural_edit(raw, sel, cmd)
        .unwrap_or_else(|e| panic!("{raw:?} {sel:?} {cmd:?}: {e:?}"))
        .unwrap_or_else(|| panic!("{raw:?} {sel:?} {cmd:?}: None"));
    assert_eq!(c.expected, raw);
    assert_eq!(c.source_before, p.source_selection(sel.0, sel.1).unwrap());
    (
        c.candidate,
        (
            c.next.to_display(c.source_after.0),
            c.next.to_display(c.source_after.1),
        ),
    )
}

fn delete(
    raw: &str,
    original: (usize, usize),
    range: std::ops::Range<usize>,
    cmd: StructuralEdit,
) -> String {
    let p = Projection::parse(raw).unwrap();
    let c = p
        .delete_intent(raw, original, range, cmd, original.0 == original.1)
        .unwrap_or_else(|e| panic!("{raw:?} {original:?}: {e:?}"))
        .unwrap_or_else(|| panic!("{raw:?} {original:?}: None"));
    assert_eq!(c.expected, raw);
    c.candidate
}

#[test]
fn issue_117_extra_blank_lines_trim_one_eol_before_join() {
    for (raw, want_after_one, want_join) in [
        (
            "First\n\n\nSecond\n",
            "First\n\nSecond\n",
            "FirstSecond\n",
        ),
        (
            "First\r\n\r\n\r\nSecond\r\n",
            "First\r\n\r\nSecond\r\n",
            "FirstSecond\r\n",
        ),
        (
            "First\n\n\n\nSecond\n",
            "First\n\n\nSecond\n",
            "FirstSecond\n",
        ),
    ] {
        let p = Projection::parse(raw).unwrap();
        let at = p.visible.find("Second").unwrap();
        let (got, _) = apply(raw, (at, at), StructuralEdit::Backspace);
        assert_eq!(got, want_after_one, "backspace trim {raw:?}");
        let end_first = p.visible.find("First").unwrap() + 5;
        let (got, _) = apply(raw, (end_first, end_first), StructuralEdit::Delete);
        assert_eq!(got, want_after_one, "delete trim {raw:?}");
        // Keep trimming until the ordinary separator remains, then join.
        let mut cur = want_after_one.to_owned();
        for _ in 0..8 {
            let p2 = Projection::parse(&cur).unwrap();
            let at2 = p2.visible.find("Second").unwrap();
            let (got, _) = apply(&cur, (at2, at2), StructuralEdit::Backspace);
            if got == want_join {
                cur = got;
                break;
            }
            assert_ne!(got, cur, "progress from {cur:?}");
            cur = got;
        }
        assert_eq!(cur, want_join, "eventually join from {want_after_one:?}");
    }
    // Extra blanks before a heading / list: trim, do not refuse.
    for (raw, needle, want) in [
        ("First\n\n\n# Hello\n", "Hello", "First\n\n# Hello\n"),
        ("First\n\n\n- item\n", "item", "First\n\n- item\n"),
    ] {
        let p = Projection::parse(raw).unwrap();
        let at = p.visible.find(needle).unwrap();
        let (got, _) = apply(raw, (at, at), StructuralEdit::Backspace);
        assert_eq!(got, want, "{raw:?}");
    }
}

#[test]
fn issue_120_backspace_unwraps_heading_quote_and_outdents_nested_list() {
    // Heading marker unwrap
    let raw = "Para\n\n# Hello\n";
    let p = Projection::parse(raw).unwrap();
    let at = p.visible.find("Hello").unwrap();
    let (got, after) = apply(raw, (at, at), StructuralEdit::Backspace);
    assert_eq!(got, "Para\n\nHello\n");
    assert_eq!(after, (at, at));

    // Quote marker unwrap at document start
    let raw = "> quoted text\n\nAfter\n";
    let p = Projection::parse(raw).unwrap();
    let at = p.visible.find("quoted").unwrap();
    let (got, _) = apply(raw, (at, at), StructuralEdit::Backspace);
    assert_eq!(got, "quoted text\n\nAfter\n");

    // Nested list item outdent
    let raw = "- parent\n  - child\n- next\n";
    let p = Projection::parse(raw).unwrap();
    let at = p.visible.find("child").unwrap();
    let (got, _) = apply(raw, (at, at), StructuralEdit::Backspace);
    assert_eq!(got, "- parent\n- child\n- next\n");

    // First top-level list item unwraps into a paragraph
    let raw = "- only\n";
    let p = Projection::parse(raw).unwrap();
    let at = p.visible.find("only").unwrap();
    let (got, _) = apply(raw, (at, at), StructuralEdit::Backspace);
    assert_eq!(got, "only\n");
}

#[test]
fn issue_110_mixed_select_all_and_plain_selection_delete_one_transaction() {
    // Plain in-paragraph selection still deletes through the shared intent.
    let raw = "Hello world\n";
    let p = Projection::parse(raw).unwrap();
    let s = p.visible.find("world").unwrap();
    assert_eq!(
        delete(raw, (s, s + 5), s..s + 5, StructuralEdit::Delete),
        "Hello \n"
    );

    // Mixed heading + list + paragraph select-all → empty source.
    let raw = "# Title\n\n- item\n\nPara\n";
    let p = Projection::parse(raw).unwrap();
    let end = p.visible.len();
    assert_eq!(
        delete(raw, (0, end), 0..end, StructuralEdit::Delete),
        ""
    );
    assert_eq!(
        delete(raw, (end, 0), 0..end, StructuralEdit::Cut),
        ""
    );

    // Whole bold run remains certified (regression from #125).
    let raw = "aa **bold** bb\n";
    let p = Projection::parse(raw).unwrap();
    let s = p.visible.find("bold").unwrap();
    assert_eq!(
        delete(raw, (s, s + 4), s..s + 4, StructuralEdit::Delete),
        "aa  bb\n"
    );
}

#[test]
fn issue_110_117_120_undo_is_one_source_transaction() {
    // Each accepted change is a single candidate splice: Undo restores by
    // reassigning the prior expected source (one Undo group at the app layer).
    let cases = [
        ("First\n\n\nSecond\n", "Second", StructuralEdit::Backspace),
        ("Para\n\n# Hello\n", "Hello", StructuralEdit::Backspace),
        ("> quoted\n", "quoted", StructuralEdit::Backspace),
    ];
    for (raw, needle, cmd) in cases {
        let p = Projection::parse(raw).unwrap();
        let at = p.visible.find(needle).unwrap();
        let c = p.structural_edit(raw, (at, at), cmd).unwrap().unwrap();
        assert_ne!(c.candidate, raw);
        assert_eq!(c.expected, raw);
        // Re-parse of the prior expected recovers the original projection.
        let restored = Projection::parse(&c.expected).unwrap();
        assert_eq!(restored.visible, p.visible);
    }
    let raw = "# Title\n\nPara\n";
    let p = Projection::parse(raw).unwrap();
    let end = p.visible.len();
    let c = p
        .delete_intent(raw, (0, end), 0..end, StructuralEdit::Delete, false)
        .unwrap()
        .unwrap();
    assert_eq!(c.expected, raw);
    assert_eq!(c.candidate, "");
}

#[test]
fn debug_delete_trim() {
    let raw = "First


Second
";
    let p = Projection::parse(raw).unwrap();
    let end_first = "First".len();
    println!("visible={:?} end_first={end_first}", p.visible);
    match p.structural_edit(raw, (end_first, end_first), StructuralEdit::Delete) {
        Ok(Some(c)) => println!("OK {:?}", c.candidate),
        Ok(None) => println!("NONE"),
        Err(e) => println!("ERR {e:?}"),
    }
}
