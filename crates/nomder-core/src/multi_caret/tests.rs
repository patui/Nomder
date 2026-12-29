use super::*;
use std::time::Instant;

#[test]
fn normal_multi_caret_insert_backspace_delete_and_single_undo() {
    let orig = "alpha beta gamma";
    let sels = SelectionSet::new(
        orig,
        Selection::caret(0),
        [Selection::caret(6), Selection::caret(11)],
    )
    .unwrap();

    let res = plan_insert(orig, &sels, "*", EditGuards::OPEN).unwrap();
    assert_eq!(res.text, "*alpha *beta *gamma");
    assert_eq!(
        res.selections.selections(),
        &[Selection::caret(1), Selection::caret(8), Selection::caret(14)]
    );

    // Backspace removes the three inserted '*' atomically and restores exact original bytes & carets.
    let back = plan_backspace(&res.text, &res.selections, EditGuards::OPEN).unwrap();
    assert_eq!(back.text, orig);
    assert_eq!(back.selections, sels);

    // Forward delete removes first letter of each word.
    let fwd = plan_delete_forward(&back.text, &back.selections, EditGuards::OPEN).unwrap();
    assert_eq!(fwd.text, "lpha eta amma");
    assert_eq!(
        fwd.selections.selections(),
        &[Selection::caret(0), Selection::caret(5), Selection::caret(9)]
    );
}

#[test]
fn overlapping_duplicate_empty_and_abutting_selections_normalize_deterministically() {
    let src = "abcdefghij";
    // Duplicate collapsed carets merge; collapsed caret inside non-empty range is absorbed;
    // overlapping ranges merge; abutting non-empty ranges stay distinct.
    let sels = SelectionSet::new(
        src,
        Selection::selection(5, 2), // reversed primary covering 2..5
        [
            Selection::selection(0, 2), // abuts 2..5 -> stays distinct
            Selection::caret(3),        // inside 2..5 -> absorbed
            Selection::selection(4, 7), // overlaps 2..5 -> merges into 7..2 (primary reversed)
            Selection::caret(9),
            Selection::caret(9),        // duplicate -> merges
        ],
    )
    .unwrap();

    assert_eq!(
        sels.selections(),
        &[
            Selection::selection(0, 2),
            Selection::selection(7, 2),
            Selection::caret(9),
        ]
    );
    assert_eq!(sels.primary(), Selection::selection(7, 2));
    assert_eq!(sels.primary_index(), 1);
}

#[test]
fn reversed_selections_cjk_emoji_and_crlf_preserve_exact_bytes() {
    let src = "你好\r\n世界\r\n👨‍👩‍👧‍👦🎉";
    let line2 = src.find("世界").unwrap();
    let line3 = src.find("👨‍👩‍👧‍👦").unwrap();
    let sels = SelectionSet::new(
        src,
        Selection::selection(line2 + "世界".len(), line2), // reversed CJK selection
        [
            Selection::selection("你好".len(), 0), // reversed CJK selection
            Selection::caret(line3 + "👨‍👩‍👧‍👦".len()), // collapsed after ZWJ family emoji
        ],
    )
    .unwrap();

    // Backspace deletes both selected CJK words and the entire ZWJ emoji cluster cleanly.
    let res = plan_backspace(src, &sels, EditGuards::OPEN).unwrap();
    assert_eq!(res.text, "\r\n\r\n🎉");
    assert_eq!(res.selections.len(), 3);

    // Mid-CRLF offset is atomically rejected.
    assert_eq!(
        SelectionSet::new(src, Selection::caret("你好".len() + 1), []),
        Err(BatchRejectReason::MidCrlfBoundary)
    );
    // Mid-UTF-8 byte offset is atomically rejected.
    assert_eq!(
        SelectionSet::new(src, Selection::caret(1), []),
        Err(BatchRejectReason::NonCharBoundary)
    );
}

#[test]
fn multiline_paste_distributes_when_line_count_matches_and_broadcasts_otherwise() {
    let src = "a\r\nb\r\nc";
    let b_pos = src.find('b').unwrap();
    let c_pos = src.find('c').unwrap();
    let sels = SelectionSet::new(
        src,
        Selection::caret(1),
        [Selection::caret(b_pos + 1), Selection::caret(c_pos + 1)],
    )
    .unwrap();

    // 3 lines for 3 carets -> 1:1 distribution.
    let dist = plan_paste(src, &sels, "1\n2\n3", EditGuards::OPEN).unwrap();
    assert_eq!(dist.text, "a1\r\nb2\r\nc3");

    // 2 lines for 3 carets -> full clipboard broadcast at every caret with CRLF normalized.
    let broad = plan_paste(src, &sels, "X\nY", EditGuards::OPEN).unwrap();
    assert_eq!(broad.text, "aX\r\nY\r\nbX\r\nY\r\ncX\r\nY");
}

#[test]
fn indent_and_outdent_deduplicate_shared_lines_in_lists_and_fences() {
    let src = "```rust\n- one\n- two\n```";
    let l1 = src.find("- one").unwrap();
    let l2 = src.find("- two").unwrap();
    // Two carets on the same line "- one", one caret on "- two".
    let sels = SelectionSet::new(
        src,
        Selection::caret(l1 + 2),
        [Selection::caret(l1 + 5), Selection::caret(l2 + 2)],
    )
    .unwrap();

    let ind = plan_indent(src, &sels, "  ", EditGuards::OPEN).unwrap();
    assert_eq!(ind.text, "```rust\n  - one\n  - two\n```");

    let out = plan_outdent(&ind.text, &ind.selections, 2, EditGuards::OPEN).unwrap();
    assert_eq!(out.text, src);
    assert_eq!(out.selections, sels);
}

#[test]
fn unsafe_batches_and_guards_reject_atomically_with_zero_partial_mutation() {
    let src = "hello\r\nworld";
    let sels = SelectionSet::new(src, Selection::caret(0), [Selection::caret(7)]).unwrap();

    // Overlapping edits rejected atomically.
    let overlap = [TextEdit::new(0, 4, "A"), TextEdit::new(2, 5, "B")];
    assert_eq!(
        apply_batch(src, &sels, &overlap, EditGuards::OPEN),
        Err(BatchRejectReason::OverlappingEdits)
    );

    // Out-of-bounds rejected atomically.
    let oob = [TextEdit::new(0, 1, "A"), TextEdit::new(0, 999, "B")];
    assert_eq!(
        apply_batch(src, &sels, &oob, EditGuards::OPEN),
        Err(BatchRejectReason::OutOfBounds)
    );

    // Mid-CRLF rejected atomically.
    let crlf = [TextEdit::new(0, 1, "A"), TextEdit::new(6, 7, "B")];
    assert_eq!(
        apply_batch(src, &sels, &crlf, EditGuards::OPEN),
        Err(BatchRejectReason::MidCrlfBoundary)
    );

    // Read-only, IME composing, and guarded states rejected atomically.
    let valid = [TextEdit::new(0, 0, "X")];
    assert_eq!(
        apply_batch(src, &sels, &valid, EditGuards { read_only: true, ..EditGuards::OPEN }),
        Err(BatchRejectReason::ReadOnly)
    );
    assert_eq!(
        apply_batch(src, &sels, &valid, EditGuards { composing: true, ..EditGuards::OPEN }),
        Err(BatchRejectReason::Composing)
    );
    assert_eq!(
        apply_batch(src, &sels, &valid, EditGuards { guarded: true, ..EditGuards::OPEN }),
        Err(BatchRejectReason::Guarded)
    );
}

#[test]
fn add_next_occurrence_vertical_carets_and_collapse_work_cleanly() {
    let src = "foo bar\nfoo baz\nfoo qux";
    let sels = SelectionSet::new(src, Selection::caret(1), []).unwrap();

    // First call selects word "foo" under primary caret.
    let s1 = add_next_occurrence(src, &sels).unwrap().unwrap();
    assert_eq!(s1.selections(), &[Selection::selection(0, 3)]);

    // Second and third calls add the remaining two "foo" occurrences.
    let s2 = add_next_occurrence(src, &s1).unwrap().unwrap();
    assert_eq!(s2.len(), 2);
    let s3 = add_next_occurrence(src, &s2).unwrap().unwrap();
    assert_eq!(s3.len(), 3);
    // Fourth call finds no new occurrence.
    assert!(add_next_occurrence(src, &s3).unwrap().is_none());

    // Collapse returns only primary.
    let collapsed = s3.collapse_to_primary();
    assert_eq!(collapsed.len(), 1);
    assert_eq!(collapsed.primary(), Selection::selection(0, 3));

    // Vertical carets above/below.
    let mid = SelectionSet::new(src, Selection::caret(10), []).unwrap(); // line 2, col 2
    let up = add_caret_above(src, &mid).unwrap().unwrap();
    assert_eq!(up.selections(), &[Selection::caret(2), Selection::caret(10)]);
    let down = add_caret_below(src, &up).unwrap().unwrap();
    assert_eq!(
        down.selections(),
        &[Selection::caret(2), Selection::caret(10), Selection::caret(18)]
    );
}

#[test]
fn stress_100_and_1000_carets_complete_with_bounded_cost() {
    for count in [100usize, 1000usize] {
        let mut src = String::with_capacity(count * 12);
        let mut offsets = Vec::with_capacity(count);
        for i in 0..count {
            offsets.push(src.len());
            src.push_str(&format!("item_{i:04}\n"));
        }

        let sels = SelectionSet::new(
            &src,
            Selection::caret(offsets[0]),
            offsets[1..].iter().map(|&o| Selection::caret(o)),
        )
        .unwrap();
        assert_eq!(sels.len(), count);

        let t0 = Instant::now();
        let inserted = plan_insert(&src, &sels, "- ", EditGuards::OPEN).unwrap();
        let elapsed = t0.elapsed();
        assert_eq!(inserted.selections.len(), count);
        assert!(inserted.text.starts_with("- item_0000\n- item_0001\n"));
        // Bounded cost: even 1000 carets in debug mode must finish well under 250ms.
        assert!(
            elapsed.as_millis() < 250,
            "{count}-caret insert took {}ms (expected < 250ms)",
            elapsed.as_millis()
        );

        let out = plan_outdent(&inserted.text, &inserted.selections, 2, EditGuards::OPEN).unwrap();
        assert_eq!(out.selections.len(), count);
    }
}
