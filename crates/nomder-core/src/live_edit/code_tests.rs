use super::*;

fn raw_with(body: &str, eol: &str) -> String {
    format!(
        "Before{eol}{eol}~~~~ rust extra  {eol}{body}{eol}~~~~~~  {eol}{eol}- [ ] Same{eol}- [X] Same{eol}"
    )
}
fn code(p: &Projection) -> &CodeBlock {
    assert_eq!(
        p.code_blocks.len(),
        1,
        "unexpected code fallback: {:?}",
        p.raw_blocks
    );
    &p.code_blocks[0]
}
fn native(
    raw: &str,
    sel: (usize, usize),
    replacement: &str,
) -> Result<(String, Projection), Refusal> {
    let p = Projection::parse(raw)?;
    let (a, b) = (sel.0.min(sel.1), sel.0.max(sel.1));
    let mut display = p.visible.clone();
    display.replace_range(a..b, replacement);
    let change = p.plan(raw, sel, &display, a + replacement.len())?;
    assert!(change.exact_code);
    let mut want = raw.to_owned();
    want.replace_range(change.source, &change.replacement);
    assert_eq!(change.next.visible, display);
    Ok((want, change.next))
}
fn action(raw: &str, sel: (usize, usize), cmd: StructuralEdit) -> StructuralChange {
    let p = Projection::parse(raw).unwrap();
    let c = p
        .structural_edit(raw, sel, cmd)
        .unwrap()
        .expect("code key was not handled");
    assert_eq!(c.expected, raw);
    let vis = (
        c.next.to_display(c.source_after.0),
        c.next.to_display(c.source_after.1),
    );
    assert_eq!(c.next.source_selection(vis.0, vis.1), Ok(c.source_after));
    c
}

#[test]
fn proof_fence_spelling_and_literal_body_exact_utf8_crlf() {
    for eol in ["\n", "\r\n"] {
        let body = format!(
            "  中文👩🏽‍💻 e\u{301}\\* &amp; **literal**  {eol}\t- [x] raw{eol}| a | b |{eol}{eol}"
        );
        let raw = raw_with(&body, eol);
        let p = Projection::parse(&raw).unwrap();
        let c = code(&p);
        assert_eq!(&raw[c.body.clone()], body);
        assert_eq!(&p.visible[c.visible.clone()], body);
        assert_eq!(&raw[c.opener.clone()], format!("~~~~ rust extra  {eol}"));
        assert_eq!(&raw[c.closer.clone()], format!("{eol}~~~~~~  "));
        assert_eq!(c.language, "rust");
        assert_eq!(
            p.lines.len(),
            2,
            "literal code list must not produce controls"
        );
        assert_eq!(p.lines[0].row - p.lines[0].display_row, 2);
        assert_eq!(p.lines[1].row - p.lines[1].display_row, 2);
        assert!(
            !p.runs
                .iter()
                .any(|r| r.range.start >= c.visible.start && r.range.end <= c.visible.end)
        );
        for (i, _) in body.char_indices().chain([(body.len(), '\0')]) {
            assert_eq!(p.caret(c.visible.start + i), Ok(c.body.start + i));
            assert_eq!(p.to_display(c.body.start + i), c.visible.start + i);
        }
    }
}

#[test]
fn unsupported_fences_stay_exact_raw() {
    for raw in [
        "```rust\ntext",
        "```rust\ntext\n``\n",
        "```rust\n```\n",
        "  ```rust\n  text\n  ```\n",
        "```rust\ntext\n ```\n",
        "> ```rust\n> text\n> ```",
        "    unmarked code\n",
        "```rust\rtext\r```\r",
        "`````\ntext\n````",
    ] {
        let p = Projection::parse(raw).unwrap();
        assert!(p.code_blocks.is_empty(), "{raw:?}");
        assert_eq!(p.visible, raw, "{raw:?}");
        assert!(!p.raw_blocks.is_empty(), "{raw:?}");
    }
}

#[test]
fn edit_every_unicode_scalar_edge_preserves_fences_and_duplicate_tasks() {
    for body in ["aaaa", "中中", "a👩🏽‍💻e\u{301}", "A\r\nB"] {
        let raw = raw_with(body, "\r\n");
        let p = Projection::parse(&raw).unwrap();
        let c = code(&p);
        let edges = body
            .char_indices()
            .map(|(p, _)| p)
            .chain([body.len()])
            .filter(|&i| boundary::valid_endpoint(body, i))
            .collect::<Vec<_>>();
        for &a in &edges {
            for &b in &edges {
                let (want, next) =
                    native(&raw, (c.visible.start + a, c.visible.start + b), "界").unwrap();
                let mut expected = raw.clone();
                expected.replace_range(c.body.start + a.min(b)..c.body.start + a.max(b), "界");
                assert_eq!(want, expected, "{body:?}/{a}->{b}");
                assert_eq!(next.lines.len(), 2);
                assert_eq!(code(&next).language, c.language);
            }
        }
    }
}

#[test]
fn empty_authored_body_caret_remains_a_real_target_and_can_be_deleted_to() {
    let raw = raw_with("", "\r\n");
    let p = Projection::parse(&raw).unwrap();
    let c = code(&p);
    assert!(c.visible.is_empty());
    assert_eq!(p.caret(c.visible.start), Ok(c.body.start));
    let (changed, next) = native(&raw, (c.visible.start, c.visible.start), "new").unwrap();
    let grown = code(&next);
    assert_eq!(changed, raw_with("new", "\r\n"));
    let (restored, empty) = native(&changed, (grown.visible.end, grown.visible.start), "").unwrap();
    assert_eq!(restored, raw);
    assert!(code(&empty).body.is_empty());
    for raw in ["```\n\n```", "```\r\n\r\n```\r\n"] {
        let p = Projection::parse(raw).unwrap();
        let c = code(&p);
        assert_eq!(c.body.start, c.body.end);
        let (changed, next) = native(raw, (0, 0), "A").unwrap();
        assert_eq!(&next.visible[code(&next).visible.clone()], "A");
        assert!(changed.contains("A"));
    }
}

#[test]
fn mixed_eol_enter_uses_reserved_body_terminator_not_visible_closing_separator() {
    let raw = "Before\r\n\r\n```txt\r\nfirst\n  最后\r\n````  \n\nAfter\r\n";
    let p = Projection::parse(raw).unwrap();
    let c = code(&p);
    assert_eq!(p.visible, "Before\r\n\r\nfirst\n  最后\n\nAfter\r\n");
    let op = action(raw, (c.visible.end, c.visible.end), StructuralEdit::Enter);
    assert_eq!(op.candidate, raw.replace("最后\r\n", "最后\r\n  \r\n"));
    let op = action(
        raw,
        (c.visible.start + 5, c.visible.start + 5),
        StructuralEdit::Enter,
    );
    assert_eq!(op.candidate, raw.replace("first\n", "first\n\n"));
}

#[test]
fn code_enter_tab_outdent_preserve_crlf_and_direction_not_markdown_lists() {
    let raw = raw_with("- item\r\n    tail", "\r\n");
    let p = Projection::parse(&raw).unwrap();
    let c = code(&p);
    let pos = c.visible.start + 6;
    let enter = action(&raw, (pos, pos), StructuralEdit::Enter);
    assert_eq!(enter.candidate, raw_with("- item\r\n\r\n    tail", "\r\n"));
    let at = enter.next.to_display(enter.source_after.1);
    let tab = action(&enter.candidate, (at, at), StructuralEdit::Indent);
    assert_eq!(
        tab.candidate,
        raw_with("- item\r\n    \r\n    tail", "\r\n")
    );
    let caret = tab.next.to_display(tab.source_after.1);
    let out = action(&tab.candidate, (caret, caret), StructuralEdit::Outdent);
    assert_eq!(out.candidate, enter.candidate);
    let raw = raw_with("alpha\r\nbeta\r\ngamma", "\r\n");
    let p = Projection::parse(&raw).unwrap();
    let c = code(&p);
    for (a, b) in [(0, 9), (9, 0), (1, 11), (11, 1)] {
        let op = action(
            &raw,
            (c.visible.start + a, c.visible.start + b),
            StructuralEdit::Indent,
        );
        let cp = code(&op.next);
        let (x, y) = (
            op.next.to_display(op.source_after.0),
            op.next.to_display(op.source_after.1),
        );
        assert_eq!(x > y, a > b);
        assert!(cp.visible.start <= x.min(y) && x.max(y) <= cp.visible.end);
        let undo = action(&op.candidate, (x, y), StructuralEdit::Outdent);
        assert_eq!(undo.candidate, raw);
    }
    let raw = raw_with("  {}", "\r\n");
    let p = Projection::parse(&raw).unwrap();
    let c = code(&p);
    let op = action(
        &raw,
        (c.visible.start + 3, c.visible.start + 3),
        StructuralEdit::Enter,
    );
    assert_eq!(op.candidate, raw_with("  {\r\n      \r\n  }", "\r\n"));
}

#[test]
fn fence_injection_and_cross_boundary_commands_never_acquire_source_permission() {
    let raw = raw_with("Alpha\r\nBeta", "\r\n");
    let p = Projection::parse(&raw).unwrap();
    let c = code(&p);
    for text in ["~~~~\r\n", "~~~~~~  \n", "~~~\r\n~~~~\r\n"] {
        assert!(
            native(&raw, (c.visible.start, c.visible.start), text).is_err(),
            "{text:?}"
        );
    }
    for sel in [
        (c.visible.start - 1, c.visible.start + 1),
        (c.visible.end - 1, c.visible.end + 2),
        (c.visible.end + 2, c.visible.start - 1),
    ] {
        for cmd in [
            StructuralEdit::Cut,
            StructuralEdit::Delete,
            StructuralEdit::Backspace,
            StructuralEdit::Enter,
            StructuralEdit::Indent,
        ] {
            assert!(
                p.structural_edit(&raw, sel, cmd).is_err(),
                "{sel:?}/{cmd:?}"
            );
        }
        let a = sel.0.min(sel.1);
        let b = sel.0.max(sel.1);
        let mut view = p.visible.clone();
        view.replace_range(a..b, "x");
        assert!(p.plan(&raw, sel, &view, a + 1).is_err());
    }
    assert!(
        p.structural_edit(
            &raw,
            (c.visible.start, c.visible.start),
            StructuralEdit::Backspace
        )
        .is_err()
    );
    assert!(
        p.structural_edit(&raw, (c.visible.end, c.visible.end), StructuralEdit::Delete)
            .is_err()
    );
}

#[test]
fn display_rows_never_address_duplicate_task_source_identity_after_code_edit() {
    let raw = raw_with("Alpha\r\nBeta", "\r\n");
    let p = Projection::parse(&raw).unwrap();
    let c = code(&p);
    let most = action(&raw, (c.visible.end, c.visible.end), StructuralEdit::Enter);
    let before = &p.lines;
    let after = &most.next.lines;
    assert_eq!(after.len(), 2);
    assert_eq!(after[0].row, before[0].row + 1);
    assert_eq!(after[0].display_row, before[0].display_row + 1);
    assert_eq!(after[1].row, after[1].display_row + 2);
    // Source identity, not the field display ordinal.
    let change = most
        .next
        .toggle_task(&most.candidate, after[1].row)
        .unwrap();
    let mut want = most.candidate.clone();
    want.replace_range(change.source, &change.replacement);
    assert_eq!(want, most.candidate.replace("- [X] Same", "- [ ] Same"));
    assert_eq!(change.next.code_blocks, most.next.code_blocks);
    assert_eq!(change.next.lines[0], after[0]);
    assert!(matches!(
        change.next.lines[1].kind,
        LineKind::Task { checked: false, .. }
    ));
}

#[test]
fn unrelated_structure_and_plain_edits_retain_exact_code_certificate() {
    let raw = "- A\n- B\n\n```rs\n- literal\n```\n\nTail\n";
    let p = Projection::parse(raw).unwrap();
    let c = code(&p);
    let joined = p
        .structural_edit(raw, (1, 1), StructuralEdit::Delete)
        .unwrap()
        .unwrap();
    assert_eq!(joined.candidate, "- AB\n\n```rs\n- literal\n```\n\nTail\n");
    assert_eq!(
        &joined.next.visible[code(&joined.next).visible.clone()],
        "- literal"
    );
    let at = p.visible.find("Tail").unwrap() + 1;
    let mut v = p.visible.clone();
    v.insert(at, 'X');
    let change = p.plan(raw, (at, at), &v, at + 1).unwrap();
    assert!(!change.exact_code);
    assert_eq!(code(&change.next).opener, c.opener);
}
