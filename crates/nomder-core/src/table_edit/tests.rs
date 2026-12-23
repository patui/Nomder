use super::*;

const SOURCE: &str = "A|B\n---|---\nx|y\n\nSecond block\n";

fn cell(start: usize, end: usize) -> RawCell {
    RawCell { raw: start..end, trimmed: start..end }
}

fn row(start: usize, stop: usize, cells: Vec<RawCell>) -> RawRow {
    RawRow { content: start..stop, line: start..stop + 1, leading_pipe: None, trailing_pipe: None, cells }
}

fn exact_fixture() -> RawTable {
    // Fixed literal coordinates, not a test splitter approximating Rune's actual grammar.
    RawTable {
        header: row(0, 3, vec![cell(0, 1), cell(2, 3)]),
        delimiter: row(4, 11, vec![cell(4, 7), cell(8, 11)]),
        rows: vec![row(12, 15, vec![cell(12, 13), cell(14, 15)])],
        alignment: vec![Alignment::Default, Alignment::Default],
    }
}

#[test]
fn malformed_or_ragged_proof_cannot_request_an_edit() {
    let limit = Limits { max_file_bytes: u32::MAX as usize, bom: false };
    let mut proof = exact_fixture();
    proof.rows[0].cells[0].raw.end = 15; // now overlaps its separator and another cell
    assert_eq!(plan(SOURCE, &proof, Action::DeleteRow(0), limit, |_| panic!("malformed proof accepted")), Err(Error::Unproved));
    let mut proof = exact_fixture();
    proof.rows[0].cells.pop();
    assert_eq!(plan(SOURCE, &proof, Action::DeleteRow(0), limit, |_| panic!("ragged proof accepted")), Err(Error::Ragged));
}

#[test]
fn no_op_and_budget_do_not_request_a_candidate_parse() {
    let available = Limits { max_file_bytes: SOURCE.len() + 3, bom: true };
    let fixture = exact_fixture();
    let no_op = Action::Align { column: 0, to: Alignment::Default, active: Row::Header };
    assert_eq!(plan(SOURCE, &fixture, no_op, available, |_| panic!("no-op parsed")), Ok(None));
    assert_eq!(plan(SOURCE, &fixture, Action::InsertRow(0), available, |_| panic!("oversize parsed")), Err(Error::FileTooLarge));
    assert_eq!(plan(SOURCE, &fixture, Action::DeleteRow(1), available, |_| panic!("bad row parsed")), Err(Error::Unavailable));
}

#[test]
fn candidate_proof_must_recheck_real_extent_and_alignment() {
    let fixture = exact_fixture();
    let limit = Limits { max_file_bytes: 4096, bom: false };
    let op = Action::Align { column: 1, to: Alignment::Right, active: Row::Body(0) };
    let verify = |s: &str| {
        assert_eq!(s, "A|B\n---|---:\nx|y\n\n", "only the bounded following physical line was sent");
        let mut proof = exact_fixture();
        proof.delimiter = row(4, 12, vec![cell(4, 7), cell(8, 12)]);
        proof.rows[0] = row(13, 16, vec![cell(13, 14), cell(15, 16)]);
        proof.alignment[1] = Alignment::Right;
        Some(proof)
    };
    assert_eq!(plan(SOURCE, &fixture, op, limit, |s| {
        let mut after = verify(s).unwrap();
        after.alignment[1] = Alignment::Left;
        Some(after)
    }), Err(Error::ChangedShape));
    let got = plan(SOURCE, &fixture, op, limit, verify).unwrap().unwrap();
    let (range, replacement) = got.guarded_replacement(SOURCE).unwrap();
    assert_eq!((range, replacement, got.caret), (8..11, "---:", 15));
    assert!(got.guarded_replacement(&SOURCE.replace("x|y", "x|z")).is_none());
    assert!(got.guarded_replacement(&SOURCE.replace("x|y\n\n", "x|y\n!\n")).is_none());
}
