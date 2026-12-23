// Uses the real Rune parser's before/after raw table adapter, never a fixture scanner.
#[path = "../../crates/nomder-core/src/table_edit.rs"]
mod table_edit;

use rune_markdown::{Options, RawTableLimits, RawTableSource, root_table_source_at};
use table_edit::*;

const LIMITS: Limits = Limits { max_file_bytes: 16 * 1024 * 1024, bom: false };
const OPTIONS: Options = Options::from_bits_truncate(
    Options::ENABLE_TABLES.bits() | Options::TABLES_INTERRUPT_PARAGRAPH.bits() | Options::NO_TABLE_CELL_PADDING.bits()
);

fn raw(source: &str, at: usize) -> Option<RawTable> {
    let RawTableSource { header, delimiter, rows, alignment } = root_table_source_at(
        source, at, OPTIONS, 1024, RawTableLimits {
            bytes: MAX_TABLE_BYTES, rows: MAX_ROWS, columns: MAX_COLUMNS, cells: MAX_CELLS,
        },
    )?;
    let convert = |x: rune_markdown::RawTableRow| RawRow {
        content: x.content, line: x.line, leading_pipe: x.leading_pipe, trailing_pipe: x.trailing_pipe,
        cells: x.cells.into_iter().map(|c| RawCell { raw: c.raw, trimmed: c.trimmed }).collect(),
    };
    Some(RawTable {
        header: convert(header), delimiter: convert(delimiter), rows: rows.into_iter().map(convert).collect(),
        alignment: alignment.into_iter().map(|a| match a {
            rune_markdown::Alignment::None => Alignment::Default,
            rune_markdown::Alignment::Left => Alignment::Left,
            rune_markdown::Alignment::Center => Alignment::Center,
            rune_markdown::Alignment::Right => Alignment::Right,
        }).collect(),
    })
}

fn apply(src: &str, at: usize, action: Action, lim: Limits) -> (String, PlannedEdit) {
    let table = raw(src, at).unwrap_or_else(|| panic!("no top-level table at {at}: {src:?}"));
    let result = plan(src, &table, action, lim, |s| raw(s, 0))
        .unwrap_or_else(|err| panic!("{err:?} applying {action:?}: {src:?}")).unwrap();
    let (range, replacement) = result.guarded_replacement(src).unwrap();
    let mut new = src.to_owned();
    new.replace_range(range, replacement);
    // Reverify in the full resulting document, including original left context.
    let fresh = raw(&new, table.header.line.start).expect("unexpected loss of full-document proof");
    let cursor_cell = match result.row { Row::Header => &fresh.header, Row::Body(i) => &fresh.rows[i] };
    assert_eq!(result.caret, cursor_cell.cells[result.column].trimmed.start);
    (new, result)
}

#[test]
fn raw_proof_does_not_drop_authored_extras_or_synthesize_missing_cells() {
    let source = "| A | B |\n| --- | --- |\n| one | two | hidden witness |\n| short |\n";
    let t = raw(source, 0).unwrap();
    assert_eq!(t.rows.iter().map(|r| r.cells.len()).collect::<Vec<_>>(), [3, 1]);
    assert_eq!(&source[t.rows[0].cells[2].trimmed.clone()], "hidden witness");
    assert_eq!(plan(source, &t, Action::DeleteRow(0), LIMITS, |_| panic!("ragged accepted")), Err(Error::Ragged));
    assert_eq!(plan(source, &t, Action::InsertColumn { at: 2, active: Row::Header }, LIMITS, |_| panic!("extras accepted")), Err(Error::Ragged));
}

#[test]
fn physical_structure_does_not_confuse_containers_and_handles_real_interruption() {
    for s in [
        "```md\n| A | B |\n| --- | --- |\n```\n",
        "> | A | B |\n> | --- | --- |\n> | Foo | Bar |\n",
        "- | A | B |\n  | --- | --- |\n  | Foo | Bar |\n",
        "<div>\n| A | B |\n| --- | --- |\n</div>\n",
    ] {
        assert!(raw(s, s.find("| A").unwrap()).is_none(), "{s:?}");
    }
    let s = "Preamble before the table is not a row.\n  | A | B |\n  | --- | --- |\n  | Foo | Bar |\n\n# End\n";
    let at = s.find("| A").unwrap();
    let proof = raw(s, at).unwrap();
    assert_eq!(&s[proof.header.line.clone()], "  | A | B |\n");
    assert_eq!(&s[proof.delimiter.line.clone()], "  | --- | --- |\n");
    assert_eq!(apply(s, at, Action::InsertRow(1), LIMITS).0,
        s.replace("  | Foo | Bar |\n", "  | Foo | Bar |\n  | | |\n"));
}

#[test]
fn crlf_bom_unicode_backticks_and_escaped_pipes_remain_exact() {
    let s = concat!(
        "# Front\r\n\r\n",
        "| Name |  Func | Note\t|\r\n",
        "| :--- | ----: | :--: |\r\n",
        "| α \\| β | `x\\|y` |  tail |\r\n",
        "|  | **中🧪** | [Link](https://example.test) |\r\n",
        "\r\n# untouched\r\n"
    );
    let at = s.find("| Name").unwrap();
    let t = raw(s, at).unwrap();
    assert_eq!(&s[t.rows[0].cells[0].trimmed.clone()], "α \\| β");
    assert_eq!(&s[t.rows[0].cells[1].trimmed.clone()], "`x\\|y`");
    let limits = Limits { bom: true, ..LIMITS }; // BOM belongs to the document, not this logical source.
    let action = Action::InsertColumn { at: 1, active: Row::Body(1) };
    let inserted = concat!(
        "# Front\r\n\r\n",
        "| Name | |  Func | Note\t|\r\n",
        "| :--- | --- | ----: | :--: |\r\n",
        "| α \\| β | | `x\\|y` |  tail |\r\n",
        "|  | | **中🧪** | [Link](https://example.test) |\r\n",
        "\r\n# untouched\r\n"
    );
    let (got, step) = apply(s, at, action, limits);
    assert_eq!(got, inserted);
    assert!(!got.starts_with('\u{feff}'));
    assert_eq!(step.row, Row::Body(1));
    assert!(step.guarded_replacement(&s.replace("α", "θ")).is_none());
    assert_eq!(apply(&got, at, Action::DeleteColumn { column: 1, active: Row::Body(1) }, limits).0, s);
    for (alignment, delim) in [
        (Alignment::Default, "----"),
        (Alignment::Left, ":----"),
        (Alignment::Center, ":----:"),
    ] {
        let after = apply(s, at, Action::Align { column: 1, to: alignment, active: Row::Body(0) }, limits).0;
        assert_eq!(after, s.replace("----:", delim));
        let back = apply(&after, at, Action::Align { column: 1, to: Alignment::Right, active: Row::Body(0) }, limits).0;
        assert_eq!(back, s);
    }
}

#[test]
fn no_outer_pipes_gain_only_the_structural_marker_necessary_at_an_edge() {
    let s = "A | B \n--- | :---:\n x | y \n\n# next\n";
    for (action, expected) in [
        (Action::InsertColumn { at: 0, active: Row::Header }, "| |A | B \n| --- |--- | :---:\n | |x | y \n\n# next\n"),
        (Action::InsertColumn { at: 2, active: Row::Header }, "A | B | |\n--- | :---:| --- |\n x | y | |\n\n# next\n"),
        (Action::DeleteColumn { column: 0, active: Row::Header }, "| B \n| :---:\n | y \n\n# next\n"),
        (Action::DeleteColumn { column: 1, active: Row::Header }, "A |\n--- |\n x |\n\n# next\n"),
    ] {
        assert_eq!(apply(s, 0, action, LIMITS).0, expected, "{action:?}");
    }
}

#[test]
fn empty_body_and_exact_eof_newline_are_preserved() {
    let s = "| A |\r\n| :-- |";
    let (new, step) = apply(s, 0, Action::InsertRow(0), LIMITS);
    assert_eq!(new, "| A |\r\n| :-- |\r\n| |");
    assert_eq!(step.row, Row::Body(0));
    assert_eq!(apply(&new, 0, Action::DeleteRow(0), LIMITS).0, s);
    let t = raw(s, 0).unwrap();
    assert_eq!(plan(s, &t, Action::DeleteColumn { column: 0, active: Row::Header }, LIMITS, |_| panic!("deleting last column")), Err(Error::Unavailable));
    let s = "| A | B |\r\n| -- | -- |\n| old | EOL |\r\n\r\n# next\n";
    let inserted = apply(s, 0, Action::InsertRow(0), LIMITS).0;
    assert_eq!(inserted, s.replace("| old", "| | |\r\n| old"));
    assert_eq!(apply(&inserted, 0, Action::DeleteRow(0), LIMITS).0, s);
}

#[test]
fn explicit_empty_and_backslash_prefixed_pipe_behavior_come_from_the_parser() {
    let escaped = concat!("| A | B |\n| --- | --- |\n", "| ", r"a\\|b", " | |\n");
    let t = raw(escaped, 0).unwrap();
    assert_eq!(&escaped[t.rows[0].cells[0].trimmed.clone()], r"a\\|b");
    assert!(t.rows[0].cells[1].trimmed.is_empty());
    let updated = apply(escaped, 0, Action::InsertRow(0), LIMITS).0;
    assert!(updated.contains(r"a\\|b"));
    let unescaped = "| A | B |\n| --- | --- |\n| `a|b` | untouched |\n";
    let proof = raw(unescaped, 0).unwrap();
    assert_eq!(proof.rows[0].cells.len(), 3);
    assert_eq!(plan(unescaped, &proof, Action::DeleteRow(0), LIMITS, |_| panic!("unproved row accepted")), Err(Error::Ragged));
}

#[test]
fn cap_and_long_unverified_context_fail_closed() {
    let s = "| A | B |\n| --- | --- |\n| x | y |\n";
    let proof = raw(s, 0).unwrap();
    let limit = Limits { max_file_bytes: s.len() + 3, bom: true };
    assert_eq!(plan(s, &proof, Action::InsertColumn { at: 1, active: Row::Header }, limit, |_| panic!("over budget")), Err(Error::FileTooLarge));
    let s = format!("{s}# {}", "x".repeat(20_000));
    let proof = raw(&s, 0).unwrap();
    assert_eq!(plan(&s, &proof, Action::InsertRow(1), LIMITS, |_| panic!("over context budget")), Err(Error::Budget));
    let cap = RawTableLimits { bytes: 10, rows: 1, columns: 2, cells: 6 };
    assert!(root_table_source_at(&s, 0, OPTIONS, 1024, cap).is_none());
}

#[test]
fn deterministic_shape_matrix_preserves_original_surviving_bytes() {
    for cols in 1..=7 {
        for rows in 0..=8 {
            let mut s = "|".to_owned();
            for c in 0..cols { s.push_str(&format!(" h{c} |")); }
            s.push_str("\r\n|");
            for _ in 0..cols { s.push_str(" --- |"); }
            s.push_str("\r\n");
            for r in 0..rows {
                s.push('|');
                for c in 0..cols { s.push_str(&format!(" `🧪{r}-{c}\\|\u{03b2}` |")); }
                s.push_str("\r\n");
            }
            s.push_str("\r\n# neighbor\r\n");
            for at in 0..=rows {
                let (insert, _) = apply(&s, 0, Action::InsertRow(at), LIMITS);
                assert_eq!(apply(&insert, 0, Action::DeleteRow(at), LIMITS).0, s);
            }
            for at in 0..=cols {
                let (insert, _) = apply(&s, 0, Action::InsertColumn { at, active: Row::Header }, LIMITS);
                assert_eq!(apply(&insert, 0, Action::DeleteColumn { column: at, active: Row::Header }, LIMITS).0, s);
            }
        }
    }
}

#[test]
fn an_unstripped_bom_and_an_escaped_new_boundary_cannot_mutate_source() {
    let src = "| A | B\n| --- | ---\n| x | trailing \\";
    let action = Action::InsertColumn { at: 2, active: Row::Body(0) };
    let proof = raw(src, 0).unwrap();
    assert_eq!(plan(src, &proof, action, LIMITS, |s| raw(s, 0)), Err(Error::ChangedShape));
    // The parser may classify a raw BOM as part of the first header cell. Never authorize
    // removing it; the normal loader strips it and carries encoding separately.
    let unstripped = "\u{feff}A | B\n--- | ---\nx | y";
    let proof = raw(unstripped, 0).unwrap();
    assert_eq!(plan(unstripped, &proof, action, Limits { bom: true, ..LIMITS }, |_| {
        panic!("an unstripped BOM reached the candidate parser")
    }), Err(Error::Unproved));
}

#[test]
fn adjacent_moves_keep_physical_endings_escape_bytes_and_alignment() {
    let src = "| A | B |\r\n| :--- | ----: |\n| p \\| | x |\r\n| q | `y\\|y` |";
    let (swapped, at) = apply(src, 0, Action::MoveRow { from: 1, to: 0, column: 1 }, LIMITS);
    assert_eq!(swapped, "| A | B |\r\n| :--- | ----: |\n| q | `y\\|y` |\r\n| p \\| | x |");
    assert_eq!(at.row, Row::Body(0));
    assert_eq!(at.column, 1);
    assert_eq!(apply(&swapped, 0, Action::MoveRow { from: 0, to: 1, column: 1 }, LIMITS).0, src);
    let (moved, keep_row) = apply(src, 0, Action::MoveColumn { from: 0, to: 1, active: Row::Body(1) }, LIMITS);
    assert_eq!(moved, "| B | A |\r\n| ----: | :--- |\n| x | p \\| |\r\n| `y\\|y` | q |");
    assert_eq!(keep_row.row, Row::Body(1));
    assert_eq!(keep_row.column, 1);
    assert_eq!(apply(&moved, 0, Action::MoveColumn { from: 1, to: 0, active: Row::Body(1) }, LIMITS).0, src);
}

#[test]
fn moves_without_changes_or_through_hidden_cells_are_not_editable() {
    let src = "| A | A |\n| --- | --- |\n| X | X |\n| X | X |\n";
    let t = raw(src, 0).unwrap();
    for action in [
        Action::MoveColumn { from: 0, to: 1, active: Row::Header },
        Action::MoveRow { from: 0, to: 1, column: 0 },
    ] {
        assert_eq!(plan(src, &t, action, LIMITS, |_| panic!("no-op reparsed")), Ok(None));
    }
    assert_eq!(plan(src, &t, Action::MoveRow { from: 0, to: 2, column: 0 }, LIMITS,
        |_| panic!("out-of-bounds move")), Err(Error::Unavailable));
    let ragged = src.replace("| X | X |\n", "| X | X | hidden |\n");
    let t = raw(&ragged, 0).unwrap();
    assert_eq!(plan(&ragged, &t, Action::MoveColumn { from: 0, to: 1, active: Row::Header }, LIMITS,
        |_| panic!("hidden source must not be moved")), Err(Error::Ragged));
}
