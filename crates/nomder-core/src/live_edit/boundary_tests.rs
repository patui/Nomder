use super::*;
fn plan(raw: &str, selection: (usize, usize), cmd: StructuralEdit) -> StructuralChange {
    let p = Projection::parse(raw).unwrap();
    p.structural_edit(raw, selection, cmd)
        .unwrap_or_else(|e| panic!("{raw:?} {selection:?} {cmd:?}: {e:?}"))
        .expect("structural plan")
}
fn expected(
    raw: &str,
    sel: (usize, usize),
    cmd: StructuralEdit,
    want: &str,
    after: (usize, usize),
) {
    let p = Projection::parse(raw).unwrap();
    let c = plan(raw, sel, cmd);
    assert_eq!(c.expected, raw);
    assert_eq!(c.source_before, p.source_selection(sel.0, sel.1).unwrap());
    assert_eq!(c.candidate, want);
    assert_eq!(
        (
            c.next.to_display(c.source_after.0),
            c.next.to_display(c.source_after.1)
        ),
        after
    );
}
#[test]
fn paragraph_boundaries_are_one_logical_edit_in_both_directions() {
    for sep in ["\n", "\r\n"] {
        let raw = format!("Before中{sep}{sep}After文{sep}{sep}Tail{sep}");
        let want = format!("Before中After文{sep}{sep}Tail{sep}");
        let end = "Before中".len();
        let start = end + 2 * sep.len();
        expected(&raw, (end, end), StructuralEdit::Delete, &want, (end, end));
        expected(
            &raw,
            (start, start),
            StructuralEdit::Backspace,
            &want,
            (end, end),
        );
        let l = "Before".len();
        let r = start + "After".len();
        let want = format!("Before文{sep}{sep}Tail{sep}");
        for sel in [(l, r), (r, l)] {
            for cmd in [
                StructuralEdit::Cut,
                StructuralEdit::Backspace,
                StructuralEdit::Delete,
            ] {
                expected(&raw, sel, cmd, &want, (l, l));
            }
        }
    }
}
#[test]
fn peer_join_never_renumbers_or_retargets_duplicate_markers() {
    let raw = "009) 前👩‍💻\r\n010) 重复文\r\n011) 重复文\r\n\r\nTail";
    let want = "009) 前👩‍💻重复文\r\n011) 重复文\r\n\r\nTail";
    let end = "前👩‍💻".len();
    expected(raw, (end, end), StructuralEdit::Delete, want, (end, end));
    expected(
        raw,
        (end + 2, end + 2),
        StructuralEdit::Backspace,
        want,
        (end, end),
    );
}
#[test]
fn all_partial_peer_selections_keep_original_marker_spelling() {
    let (left, right, tail) = ("AA中👩‍💻", "文中BBBB", "文中BBBB");
    for (m1, m2, m3) in [
        ("- ", "- ", "- "),
        ("+ ", "+ ", "+ "),
        ("* ", "* ", "* "),
        ("009) ", "010) ", "011) "),
        ("2. ", "3. ", "4. "),
        ("- [X] ", "- [x] ", "- [ ] "),
        ("009) [ ] ", "010) [ ] ", "011) [X] "),
    ] {
        let raw = format!("{m1}{left}\r\n{m2}{right}\r\n{m3}{tail}\r\n");
        let p = Projection::parse(&raw).unwrap();
        assert_eq!(p.visible, format!("{left}\r\n{right}\r\n{tail}\r\n"));
        let start = left.len() + 2;
        for (l, _) in left.char_indices().skip(1) {
            for (r, _) in right.char_indices().skip(1) {
                let want = format!("{m1}{}{}\r\n{m3}{tail}\r\n", &left[..l], &right[r..]);
                for sel in [(l, start + r), (start + r, l)] {
                    expected(&raw, sel, StructuralEdit::Cut, &want, (l, l));
                }
            }
        }
    }
}
#[test]
fn only_the_following_marker_may_be_removed_not_adjacent_inline_syntax() {
    let raw = "- **Alpha** tail\r\n- [Beta](./target.md) next\r\n- untouched";
    let p = Projection::parse(raw).unwrap();
    let end = "Alpha tail".len();
    let want = "- **Alpha** tail[Beta](./target.md) next\r\n- untouched";
    expected(raw, (end, end), StructuralEdit::Delete, want, (end, end));
    let r = p.visible.find("Beta").unwrap() + 2;
    assert!(
        p.structural_edit(raw, (r, end - 2), StructuralEdit::Cut)
            .is_err()
    );
    let before = p.visible.find("Beta").unwrap();
    expected(
        raw,
        (before, before),
        StructuralEdit::Backspace,
        want,
        (end, end),
    );
}
#[test]
fn complete_sibling_subtrees_shift_by_the_parser_parent_marker_width_not_two_spaces() {
    let raw = "009) Parent\r\n\r\n010) [X] Alpha\r\n     - [ ] Child\r\n011) Beta  \r\n012) Beta  \r\n\r\nTail";
    let want = "009) Parent\r\n\r\n     010) [X] Alpha\r\n          - [ ] Child\r\n     011) Beta  \r\n012) Beta  \r\n\r\nTail";
    let p = Projection::parse(raw).unwrap();
    let l = p.visible.find("Alpha").unwrap();
    let r = p.visible.find("Beta  ").unwrap() + "Beta  ".len();
    for sel in [(r, l), (l, r)] {
        expected(raw, sel, StructuralEdit::Indent, want, sel);
        expected(want, sel, StructuralEdit::Outdent, raw, sel);
    }
}
#[test]
fn caret_moving_a_parent_moves_its_unselected_descendants_but_not_next_peer() {
    let raw = "- Pre\n- Parent\n  - Child\n    - Grand\n- Later\n";
    let want = "- Pre\n  - Parent\n    - Child\n      - Grand\n- Later\n";
    let p = Projection::parse(raw).unwrap();
    let caret = p.visible.find("Parent").unwrap() + 2;
    expected(
        raw,
        (caret, caret),
        StructuralEdit::Indent,
        want,
        (caret, caret),
    );
    expected(
        want,
        (caret, caret),
        StructuralEdit::Outdent,
        raw,
        (caret, caret),
    );
}
#[test]
fn refusing_outdent_never_adopts_unselected_followers_or_merges_wrong_root() {
    for (raw, needle, cmd) in [
        ("- First\n- Second", "First", StructuralEdit::Indent),
        ("- First\n- Second", "Second", StructuralEdit::Outdent),
        (
            "- Parent\n  - First\n  - Second\n- Tail",
            "First",
            StructuralEdit::Outdent,
        ),
        (
            "009) Parent\n     - Child\n010) Tail",
            "Child",
            StructuralEdit::Outdent,
        ),
    ] {
        let p = Projection::parse(raw).unwrap();
        let k = p.visible.find(needle).unwrap() + 1;
        assert!(p.structural_edit(raw, (k, k), cmd).is_err(), "{raw:?}");
    }
}
#[test]
fn incompatible_joins_and_hidden_raw_or_heading_boundaries_refuse() {
    for (raw, needle) in [
        ("- Parent\n  - Child\n- Tail", "Parent"),
        ("- A\n\n+ B\n", "A"),
        ("- A\n\n~~~md\nB\n~~~", "A"),
        ("# Head\n\nTail", "Head"),
        // "One\n\n\nThree" Delete-at-end is now #117 trim, not a refusal.
        ("One  \nTwo\n\nThree", "Two"),
    ] {
        let p = Projection::parse(raw).unwrap();
        let at = p.visible.find(needle).unwrap() + needle.len();
        assert!(
            p.structural_edit(raw, (at, at), StructuralEdit::Delete)
                .is_err(),
            "{raw:?}"
        );
    }
    let raw = "Before [Label](./secret.md) tail\n\n~~~\nRAW\n~~~\n";
    let p = Projection::parse(raw).unwrap();
    let a = p.visible.find("Label").unwrap() + 2;
    let b = p.visible.find("RAW").unwrap() + 2;
    for s in [(a, b), (b, a)] {
        assert!(p.structural_edit(raw, s, StructuralEdit::Cut).is_err());
        assert!(p.structural_edit(raw, s, StructuralEdit::Indent).is_err());
    }
}
#[test]
fn ordinary_native_character_input_and_plain_tab_remain_available() {
    let raw = "First\nSecond\n\n- **Body**\n- Other\n";
    let p = Projection::parse(raw).unwrap();
    for (offset, cmd) in [
        (2, StructuralEdit::Delete),
        (3, StructuralEdit::Backspace),
        (2, StructuralEdit::Indent),
        (p.visible.find("Body").unwrap() + 1, StructuralEdit::Delete),
    ] {
        assert!(
            p.structural_edit(raw, (offset, offset), cmd)
                .unwrap()
                .is_none(),
            "{offset}/{cmd:?}"
        );
    }
}
#[test]
fn parser_index_retains_physical_parent_identity_for_duplicate_labels() {
    let raw = "- Same\n  - Same\n    - Same\n  - Same\n- Same\n";
    let p = Projection::parse(raw).unwrap();
    let roots: Vec<_> = p
        .items
        .iter()
        .map(|it| (it.marker.start, it.parent, it.list))
        .collect();
    assert_eq!(
        roots,
        vec![
            (0, None, 0),
            (9, Some(0), 9),
            (20, Some(9), 20),
            (29, Some(0), 9),
            (36, None, 0)
        ]
    );
    assert_eq!(
        p.list_contexts().unwrap(),
        vec![
            ListContext {
                row: 0,
                group_row: 0,
                parent_row: None
            },
            ListContext {
                row: 1,
                group_row: 1,
                parent_row: Some(0)
            },
            ListContext {
                row: 2,
                group_row: 2,
                parent_row: Some(1)
            },
            ListContext {
                row: 3,
                group_row: 1,
                parent_row: Some(0)
            },
            ListContext {
                row: 4,
                group_row: 0,
                parent_row: None
            },
        ]
    );
    let c = p.structural_edit(
        &raw.replacen("Same", "diff", 1),
        (2, 2),
        StructuralEdit::Indent,
    );
    assert!(c.is_err());
}

#[test]
fn joining_tasks_never_discards_a_different_semantic_state_or_plain_category() {
    for (a, b) in [
        ("- [ ] Pending", "- [x] Done"),
        ("- [X] Done", "- [ ] Pending"),
        ("- Plain", "- [X] Done"),
        ("- [ ] Pending", "- Plain"),
    ] {
        let raw = format!("{a}\r\n{b}\r\n- Tail\r\n");
        let p = Projection::parse(&raw).unwrap();
        let end = p.visible.find("\r\n").unwrap();
        let start = end + 2;
        for (sel, cmd) in [
            ((end, end), StructuralEdit::Delete),
            ((start, start), StructuralEdit::Backspace),
            ((end - 1, start + 1), StructuralEdit::Cut),
            ((start + 1, end - 1), StructuralEdit::Cut),
        ] {
            assert!(
                p.structural_edit(&raw, sel, cmd).is_err(),
                "{raw:?}: {sel:?} {cmd:?}"
            );
        }
    }
}
#[test]
fn no_separator_non_one_ordered_nesting_refuses_instead_of_rewriting_source() {
    let raw = "009) Parent\r\n010) Alpha\r\n011) Tail\r\n";
    let p = Projection::parse(raw).unwrap();
    let at = p.visible.find("Alpha").unwrap() + 1;
    assert!(
        p.structural_edit(raw, (at, at), StructuralEdit::Indent)
            .is_err()
    );
}
#[test]
fn keep_multiple_selected_paragraphs_and_peers_exact_with_both_selection_directions() {
    for (raw, want, lneedle, rneedle) in [
        (
            "AlphaBeta\r\n\r\nMiddle\r\n\r\nGammaDelta\r\n\r\nOutside",
            "AlphaDelta\r\n\r\nOutside",
            "Alpha",
            "Gamma",
        ),
        (
            "- AlphaBeta\r\n- Middle\r\n- GammaDelta\r\n- Outside\r\n",
            "- AlphaDelta\r\n- Outside\r\n",
            "Alpha",
            "Gamma",
        ),
    ] {
        let p = Projection::parse(raw).unwrap();
        let l = p.visible.find(lneedle).unwrap() + lneedle.len();
        let r = p.visible.find(rneedle).unwrap() + rneedle.len();
        for sel in [(l, r), (r, l)] {
            expected(raw, sel, StructuralEdit::Cut, want, (l, l));
        }
    }
}

#[test]
fn crlf_midpoints_cannot_authorize_a_structural_command() {
    let raw = "- Alpha\r\n- Beta\r\n";
    let p = Projection::parse(raw).unwrap();
    let midpoint = p.visible.find("\r\n").unwrap() + 1;
    let hi = p.visible.find("Beta").unwrap() + 2;
    for (sel, cmd) in [
        ((midpoint, midpoint), StructuralEdit::Delete),
        ((midpoint, hi), StructuralEdit::Cut),
        ((hi, midpoint), StructuralEdit::Cut),
        ((hi, midpoint), StructuralEdit::Indent),
    ] {
        assert!(matches!(
            p.structural_edit(raw, sel, cmd),
            Err(Refusal::Boundary)
        ));
    }
}

#[test]
fn explicitly_selected_blank_lines_do_not_regress_plain_document_select_all() {
    for raw in ["First\r\n\r\nSecond\r\n", "\nFirst\n\nSecond\n\n"] {
        let p = Projection::parse(raw).unwrap();
        let full = (0, p.visible.len());
        assert!(
            p.structural_edit(raw, full, StructuralEdit::Delete)
                .unwrap()
                .is_none()
        );
        let change = p.plan(raw, full, "", 0).unwrap();
        let mut candidate = raw.to_owned();
        candidate.replace_range(change.source, &change.replacement);
        assert!(candidate.is_empty());
    }
    let raw = "AlphaBeta\r\n\r\n\r\nGammaDelta\r\n\r\nOutside";
    let p = Projection::parse(raw).unwrap();
    let l = p.visible.find("Alpha").unwrap() + 5;
    let r = p.visible.find("Gamma").unwrap() + 5;
    expected(
        raw,
        (r, l),
        StructuralEdit::Cut,
        "AlphaDelta\r\n\r\nOutside",
        (l, l),
    );
}

#[test]
fn checkbox_state_keeps_the_parser_list_layout_context_identical() {
    let raw = "009) Parent\r\n\r\n     010) [X] Child\r\n     011) [ ] Other\r\n012) Tail\r\n";
    let p = Projection::parse(raw).unwrap();
    let change = p.toggle_task(raw, 2).unwrap();
    assert_eq!(change.next.list_contexts(), p.list_contexts());
    assert_eq!(change.next.items, p.items);
    assert_eq!(change.next.roots, p.roots);
}
