// Real prior Rune event API regression: the default preview's public events lost
// authored text after the header column count, so they cannot certify raw edits.
use rune_markdown::{Event, Options, Parser, Tag, TagEnd};

#[test]
fn all_authored_body_cells_must_survive_edit_proof() {
    let source = "| A | B |\n| --- | --- |\n| one | two | hidden witness |\n";
    let mut body = false;
    let mut actual = Vec::new();
    for (event, range) in Parser::new_ext(source, Options::ENABLE_TABLES | Options::NO_TABLE_CELL_PADDING).into_offset_iter() {
        match event {
            Event::Start(Tag::TableRow) => body = true,
            Event::End(TagEnd::TableRow) => body = false,
            Event::Start(Tag::TableCell) if body => actual.push(source[range].trim()),
            _ => {}
        }
    }
    assert_eq!(actual, ["one", "two", "hidden witness"], "the published event-only shape is lossy");
}
