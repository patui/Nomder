use super::*;

fn apply(source: &str, patch: Patch) -> String {
    let mut next = source.to_owned();
    next.replace_range(patch.range, &patch.replacement);
    next
}

#[test]
fn reference_is_one_exact_splice_and_escapes_literal_label_and_destination() {
    let source = "Before 文本 after\r\n\r\nUnchanged";
    let start = "Before ".len();
    let end = start + "文本".len();
    let target = Destination::parse("docs/A (B) & C.md").unwrap();
    let patch = reference(source, [end, start], Kind::Link, "A [B] *C* \\", &target).unwrap();
    assert_eq!(patch.range, start..end);
    assert!(patch.selection[0] > patch.selection[1]);
    assert_eq!(apply(source, patch),
        "Before [A \\[B\\] \\*C\\* \\\\](<docs/A (B) \\& C.md>) after\r\n\r\nUnchanged");
    let image = Destination::parse("https://example.test/a(b).png?x=1&y=2").unwrap();
    assert_eq!(apply("", reference("", [0, 0], Kind::Image, "", &image).unwrap()),
        "![](<https://example.test/a(b).png?x=1\\&y=2>)");
    assert_eq!(reference("", [0, 0], Kind::Link, "", &image), Err(Error::Label));
}

#[test]
fn refuses_hidden_authority_traversal_and_control_input() {
    for bad in [
        "", "http://example.test", "file:///etc/passwd", "javascript:open()", "//example.test/a",
        "C:/outside.png", "C:\\outside.png", "../outside.png", "inside/../outside.png",
        "./../outside.png", "inside//file.png", "/outside.png", "assets/a\nb.png", "https:///host",
        "https://user:secret@example.test/a", "https://@example.test/a", "https://example.test\\@elsewhere",
        "https://example.test/has space", "assets/a\u{202e}b.png",
    ] {
        assert!(Destination::parse(bad).is_err(), "accepted {bad:?}");
    }
    assert!(Destination::parse("./assets/A (1).png").is_ok());
    assert!(Destination::parse("https://example.test/图.png").is_ok());
}

/// Destinations parsed back by pulldown-cmark from the planned Markdown.
fn parsed_destinations(markdown: &str) -> Vec<String> {
    Parser::new_ext(markdown, options())
        .filter_map(|event| match event {
            Event::Start(Tag::Link { dest_url, .. }) | Event::Start(Tag::Image { dest_url, .. }) => {
                Some(dest_url.into_string())
            }
            _ => None,
        })
        .collect()
}

#[test]
fn local_paths_reject_fragment_and_percent_characters_but_https_keeps_them() {
    for bad in [
        "note#1.md", "docs/note#1.md", "./x#.md", "#anchor.md", "assets/图#1.png",
        "100%done.md", "a%20b.md", "docs/50%.png", "%E5%9B%BE.png",
    ] {
        assert_eq!(Destination::parse(bad), Err(Error::Destination), "accepted {bad:?}");
    }
    for good in [
        "https://example.test/page#section", "https://example.test/a%20b.png?x=1#top",
        "https://example.test/#", "docs/A (B) & C.md", "Photo One.png", "inside logo.png",
        "图 片/照片 (1).png", "[draft] v1.2.md", "a&copy;b.md", "trail.", "dir /a.md",
    ] {
        assert!(Destination::parse(good).is_ok(), "rejected {good:?}");
    }
    assert!(Destination::parse("https://example.test/page#section").unwrap().local().is_none());
}

#[test]
fn inserted_local_destinations_round_trip_through_pulldown_cmark() {
    for dest in [
        "docs/A (B) & C.md", "Photo One.png", "[draft] v1.2.md", "a&copy;b.md", "a&b.md",
        "图 片/照片 (1).png", "a)b.md", "note.md", "./assets/A (1).png",
    ] {
        let destination = Destination::parse(dest).unwrap();
        for kind in [Kind::Link, Kind::Image] {
            let patch = reference("", [0, 0], kind, "t", &destination).unwrap();
            assert_eq!(parsed_destinations(&patch.replacement), [dest], "{}", patch.replacement);
        }
    }
    for dest in ["https://example.test/page#section", "https://example.test/a%20b.png"] {
        let destination = Destination::parse(dest).unwrap();
        let patch = reference("", [0, 0], Kind::Link, "t", &destination).unwrap();
        assert_eq!(parsed_destinations(&patch.replacement), [dest], "{}", patch.replacement);
    }
}

#[test]
fn existing_code_html_and_syntax_are_unchanged() {
    let dest = Destination::parse("https://example.test/path").unwrap();
    for (source, needle) in [
        ("```md\ninside\n```", "inside"),
        ("```\ninside", "inside"),
        ("    inside", "inside"),
        ("prefix `inside` suffix", "inside"),
        ("<script>\ninside\n</script>", "inside"),
        ("before <span>inside\ncontinued</span> after", "continued"),
        ("[inside](old.md)", "inside"),
        ("![inside](old.png)", "inside"),
        ("**inside**", "inside"),
        ("| A | B |\n| --- | --- |\n| inside | B |", "inside"),
    ] {
        let start = source.find(needle).unwrap();
        let end = start + needle.len();
        for selection in [[start + 1, start + 1], [end, start]] {
            assert_eq!(reference(source, selection, Kind::Link, "Other", &dest),
                Err(Error::Context), "at {selection:?} in {source:?}");
        }
    }
    assert_eq!(reference("```\ninside", [10, 10], Kind::Link, "Other", &dest), Err(Error::Context));
    assert_eq!(reference("before\r\nafter", [1, 11], Kind::Link, "Other", &dest), Err(Error::Context));
    assert_eq!(reference("文", [1, 1], Kind::Link, "Other", &dest), Err(Error::Context));
}

#[test]
fn thematic_rule_is_top_level_and_preserves_eol_and_neighbour_sections() {
    let source = "First\r\n\r\nLast\r\n";
    let patch = rule(source, [7, 7]).unwrap();
    assert_eq!(patch.range, 7..7);
    assert_eq!(patch.selection, [14, 14]);
    assert_eq!(apply(source, patch), "First\r\n\r\n---\r\n\r\nLast\r\n");
    assert_eq!(apply("", rule("", [0, 0]).unwrap()), "---\n");
    assert_eq!(rule("ordinary text", [4, 4]), Err(Error::BlankLine));
    assert_eq!(rule("```\n\n```", [4, 4]), Err(Error::Context));
    assert_eq!(rule("> quote\n>\n> more", [9, 9]), Err(Error::BlankLine));
    assert_eq!(rule("Title\n-----", [6, 11]), Err(Error::BlankLine));
}

#[test]
fn bounds_are_checked_without_rewriting_the_document() {
    let dest = Destination::parse("https://example.test").unwrap();
    let oversized = "x".repeat(MAX_COMMAND_SOURCE_BYTES + 1);
    assert_eq!(reference(&oversized, [0, 0], Kind::Link, "Label", &dest), Err(Error::TooLarge));
    assert_eq!(rule(&oversized, [0, 0]), Err(Error::TooLarge));
    assert_eq!(reference("abc", [0, 3], Kind::Image, "one\ntwo", &dest), Err(Error::Label));
}


#[test]
fn verified_block_templates_keep_neighbors_and_select_editable_placeholder(){
    let source="First\r\n\r\nLast\r\n";
    for (kind,marker) in [(BlockTemplate::Code,"code"),(BlockTemplate::Math,"x^2"),(BlockTemplate::Mermaid,"Start"),(BlockTemplate::Table,"Column 1")]{
        let patch=template(source,[7,7],kind).unwrap();
        let selection=patch.selection;
        let after=apply(source,patch);
        assert!(after.starts_with("First\r\n\r\n")&&after.ends_with("\r\n\r\nLast\r\n"),"{after:?}");
        assert_eq!(&after[selection[0]..selection[1]],marker);
        assert!(!after.replace("\r\n","").contains('\n'));
        assert_eq!(template("```\n\n```",[4,4],kind),Err(Error::Context));
        assert_eq!(template("ordinary",[2,2],kind),Err(Error::BlankLine));
        assert!(template("",[0,0],kind).is_ok(),"{kind:?}");
    }
}

#[test]
fn table_grid_builds_header_delimiter_and_body_rows() {
    let patch = table_grid("", [0, 0], 6, 4).unwrap();
    let after = apply("", patch.clone());
    assert_eq!(after, "|  |  |  |  |  |  |\n|---|---|---|---|---|---|\n|  |  |  |  |  |  |\n|  |  |  |  |  |  |\n|  |  |  |  |  |  |\n");
    assert_eq!(patch.selection, [2, 2]);
    // One row is a valid GFM table: header plus delimiter only.
    let one = apply("", table_grid("", [0, 0], 2, 1).unwrap());
    assert_eq!(one, "|  |  |\n|---|---|\n");
    let two = apply("", table_grid("", [0, 0], 2, 2).unwrap());
    assert_eq!(two, "|  |  |\n|---|---|\n|  |  |\n");
    for (cols, rows) in [(0, 2), (2, 0), (21, 2), (2, 21)] {
        assert_eq!(table_grid("", [0, 0], cols, rows), Err(Error::Context));
    }
    assert!(table_grid("", [0, 0], 20, 20).is_ok());
}

#[test]
fn table_grid_on_blank_line_keeps_neighbors_and_crlf() {
    let source = "First\r\n\r\nLast\r\n";
    let patch = table_grid(source, [7, 7], 3, 2).unwrap();
    let selection = patch.selection;
    let after = apply(source, patch);
    assert_eq!(after, "First\r\n\r\n|  |  |  |\r\n|---|---|---|\r\n|  |  |  |\r\n\r\nLast\r\n");
    assert_eq!(&after[selection[0]..selection[0] + 1], " ");
    assert_eq!(&after[selection[0] - 2..selection[0]], "| ");
}

#[test]
fn table_grid_mid_line_splits_with_blank_lines_around_the_table() {
    let source = "Hello world\n";
    let at = "Hello".len();
    let patch = table_grid(source, [at, at], 2, 2).unwrap();
    let selection = patch.selection;
    let after = apply(source, patch);
    assert_eq!(after, "Hello\n\n|  |  |\n|---|---|\n|  |  |\n\n world\n");
    assert_eq!(&after[selection[0] - 2..selection[0] + 1], "|  ");
}

#[test]
fn table_grid_at_line_edges_separates_adjacent_text() {
    // Start of a paragraph line: blank line before, blank line after.
    let source = "Intro\nBody text\nOutro\n";
    let at = "Intro\n".len();
    let after = apply(source, table_grid(source, [at, at], 1, 3).unwrap());
    assert_eq!(after, "Intro\n\n|  |\n|---|\n|  |\n|  |\n\nBody text\nOutro\n");
    // End of a line.
    let at = "Intro".len();
    let after = apply(source, table_grid(source, [at, at], 2, 2).unwrap());
    assert_eq!(after, "Intro\n\n|  |  |\n|---|---|\n|  |  |\n\nBody text\nOutro\n");
    // End of document without trailing newline.
    let source = "Tail";
    let after = apply(source, table_grid(source, [4, 4], 2, 2).unwrap());
    assert_eq!(after, "Tail\n\n|  |  |\n|---|---|\n|  |  |\n");
    // Between blank lines nothing extra is added.
    let source = "A\n\n\n\nB\n";
    let after = apply(source, table_grid(source, [3, 3], 2, 2).unwrap());
    assert_eq!(after, "A\n\n|  |  |\n|---|---|\n|  |  |\n\n\nB\n");
}

#[test]
fn table_grid_replaces_a_selection_and_refuses_protected_contexts() {
    let source = "Keep remove me\n";
    let after = apply(source, table_grid(source, [5, 14], 2, 2).unwrap());
    assert_eq!(after, "Keep \n\n|  |  |\n|---|---|\n|  |  |\n");
    assert_eq!(table_grid("\u{60}\u{60}\u{60}\ncode\n\u{60}\u{60}\u{60}\n", [6, 6], 2, 2), Err(Error::Context));
    let table = "| a | b |\n| --- | --- |\n| c | d |\n";
    assert_eq!(table_grid(table, [3, 3], 2, 2), Err(Error::Context));
    assert_eq!(table_grid("Use \u{60}x\u{60} here", [6, 6], 2, 2), Err(Error::Context));
    // Lists and quotes are refused rather than split.
    assert_eq!(table_grid("- item\n", [3, 3], 2, 2), Err(Error::Context));
    assert_eq!(table_grid("> quoted\n", [4, 4], 2, 2), Err(Error::Context));
}
