use super::*;
use Action::*;

fn apply(source: &str, anchor: usize, focus: usize, action: Action) -> (String, [usize; 2]) {
    let patch = plan(source, [anchor, focus], action).unwrap().unwrap();
    let mut output = source.to_owned();
    output.replace_range(patch.range, &patch.replacement);
    assert!(patch.selection.iter().all(|&at| output.is_char_boundary(at)));
    (output, patch.selection)
}

#[test]
fn inline_round_trip_keeps_unicode_reverse_selection_and_unrelated_bytes() {
    let raw = "Before café👨‍👩‍👦.\r\n";
    let at = raw.find("café").unwrap();
    let end = raw.find('.').unwrap();
    let (out, sel) = apply(raw, end, at, Bold);
    assert_eq!(out, "Before **café👨‍👩‍👦**.\r\n");
    assert_eq!(sel, [end + 2, at + 2]);
    let (out, sel) = apply(&out, sel[0], sel[1], Bold);
    assert_eq!(out, raw);
    assert_eq!(sel, [end, at]);
}

#[test]
fn heading_and_paragraph_touch_only_the_current_line() {
    let raw = "First\r\n\r\n  ## Source\r\n\r\nLast\r\n";
    let at = raw.find("Source").unwrap() + 2;
    let (out, caret) = apply(raw, at, at, Heading(3));
    assert_eq!(out, "First\r\n\r\n  ### Source\r\n\r\nLast\r\n");
    assert_eq!(caret, [at + 1; 2]);
    let (out, _) = apply(&out, caret[0], caret[1], Heading(0));
    assert_eq!(out, "First\r\n\r\n  Source\r\n\r\nLast\r\n");
    assert_eq!(apply("", 0, 0, Heading(1)), ("# ".into(), [2, 2]));
}

#[test]
fn list_excludes_unselected_next_line_and_preserves_mixed_line_endings() {
    let raw = "Alpha\r\n中文\n\nThird\r\n";
    let end = raw.find("\n\n").unwrap() + 1;
    let (out, selected) = apply(raw, 0, end, Number);
    assert_eq!(out, "1. Alpha\r\n2. 中文\n\nThird\r\n");
    assert_eq!(selected, [3, end + 6]);
    let (out, _) = apply(&out, selected[0], selected[1], Number);
    assert_eq!(out, raw);
}

#[test]
fn check_state_is_not_erased_and_a_simple_quote_toggles() {
    let raw = "- [x] Completed\n";
    assert_eq!(plan(raw, [7, 7], Task), Ok(None));
    assert!(plan(raw, [7, 7], Bullet).is_err());
    assert_eq!(apply("First\r\nSecond", 2, 12, Quote).0, "> First\r\n> Second");
    assert_eq!(apply("> Simple", 5, 5, Quote).0, "Simple");
    assert_eq!(apply("", 0, 0, Task), ("- [ ] ".into(), [6; 2]));
}

#[test]
fn code_uses_safe_longer_delimiters_and_unwraps_only_verified_runs() {
    let raw = "some `nested body here";
    let from = raw.find('`').unwrap();
    let end = raw.find(" here").unwrap();
    let (out, sel) = apply(raw, from, end, Code);
    assert_eq!(out, "some `` `nested body `` here");
    let (again, _) = apply(&out, sel[0], sel[1], Code);
    assert_eq!(again, raw);
}

#[test]
fn protected_names_links_and_multiline_inline_never_guess() {
    for (raw, word, action) in [
        ("\n\n```md\n\nbody\n```\n", "body", Heading(2)),
        ("\n> > nested\n", "nested", Quote),
        ("- parent\n  continuation\n", "continuation", Bullet),
        ("| A | B |\n| - | - |\n| token | cell |\n", "token", Bold),
        ("[name](https://example.test)", "example", Strike),
        ("A \\\\*token", "*token", Italic),
        ("Word\nAcross", "Word\nAcross", Bold),
        ("some\r\n", "\r", Bold),
    ] {
        let from = raw.find(word).unwrap();
        assert!(plan(raw, [from, from + word.len()], action).is_err(), "{raw:?}");
    }
    assert_eq!(plan("   ", [1, 1], Bold), Err(Rejection::SelectText));
    assert!(plan("é", [1, 2], Bold).is_err());
}

#[test]
fn programmatic_size_is_bounded_without_truncation() {
    let raw = "w".repeat(70_000);
    assert_eq!(plan(&raw, [0, raw.len()], Bold), Err(Rejection::TooLarge));
}

#[test]
fn neighboring_lazy_lines_and_deep_quote_markers_are_not_rewritten() {
    let raw = "Alpha\nOutside the selection\n";
    assert_eq!(plan(raw, [0, 5], Quote), Err(Rejection::Unsupported));
    let deep = format!("{}end", "> ".repeat(20_000));
    assert_eq!(plan(&deep, [deep.len()-1; 2], Quote), Err(Rejection::Unsupported));
}


#[test]
fn explicit_checked_task_preserves_markers_and_existing_state(){
    assert_eq!(apply("Plain",0,5,TaskChecked).0,"- [x] Plain");
    assert_eq!(apply("+ [ ] 中文",6,6,TaskChecked).0,"+ [x] 中文");
    assert_eq!(apply("* Todo",3,3,TaskChecked).0,"* [x] Todo");
    assert_eq!(plan("- [x] Done",[6,6],TaskChecked),Ok(None));
    assert!(plan("```

```",[4,4],TaskChecked).is_err());
}

fn apply_on_blank(source: &str, at: usize, action: Action, marker: &str) -> String {
    let patch = plan(source, [at, at], action).unwrap_or_else(|e| panic!("{source:?} at {at} {action:?}: {e:?}")).unwrap();
    let mut output = source.to_owned();
    output.replace_range(patch.range.clone(), &patch.replacement);
    assert_eq!(&output[patch.range.start..patch.range.start + marker.len()], marker, "{source:?} {action:?}");
    assert_eq!(&output[..patch.range.start], &source[..patch.range.start]);
    assert_eq!(&output[patch.range.start + patch.replacement.len()..], &source[patch.range.end..]);
    output
}

fn insert_marker_on_blank(source: &str, at: usize, marker: &str) -> String {
    let mut output = source.to_owned();
    output.insert_str(at, marker);
    output
}

#[test]
fn block_commands_insert_on_trailing_blank_lines_after_lists_and_quotes() {
    let cases = [
        ("- [x] 天气不错\n\n\n\n## 1. 目标与范围\n", "\n\n\n##"),
        ("- [x] Done\n- [ ] Next\n\n\n## Heading\n", "\n\n\n##"),
        ("- One\n- Two\n\n\n## Heading\n", "\n\n\n##"),
        ("1. One\n2. Two\n\n\nNext paragraph\n", "\n\n\nNext"),
        ("> Quote\n\n\n## Heading\n", "\n\n\n##"),
        ("- [x] 天气不错\r\n\r\n\r\n\r\n## 1. 目标与范围\r\n", "\r\n\r\n\r\n##"),
        ("**text**\n\n\n## Heading\n", "\n\n\n##"),
        ("**关联事项**\n\n\n---\n", "\n\n\n---"),
        ("First\n\nSecond\n", "\n\nSecond"),
        ("- One\n\n## Heading\n", "\n\n##"),
        ("**关联事项**\r\n\r\n\r\n---\r\n", "\r\n\r\n\r\n---"),
    ];
    for (source, needle) in cases {
        let at = source.find(needle).unwrap() + if source.contains("\r\n") { 2 } else { 1 };
        assert!(source[at..].starts_with('\n') || source[at..].starts_with("\r\n"), "{source:?} at {at}");
        assert_eq!(apply_on_blank(source, at, Task, "- [ ] "), insert_marker_on_blank(source, at, "- [ ] "), "{source:?}");
        assert_eq!(apply_on_blank(source, at, TaskChecked, "- [x] "), insert_marker_on_blank(source, at, "- [x] "), "{source:?}");
        assert_eq!(apply_on_blank(source, at, Bullet, "- "), insert_marker_on_blank(source, at, "- "), "{source:?}");
        assert_eq!(apply_on_blank(source, at, Number, "1. "), insert_marker_on_blank(source, at, "1. "), "{source:?}");
        assert_eq!(apply_on_blank(source, at, Quote, "> "), insert_marker_on_blank(source, at, "> "), "{source:?}");
        assert_eq!(plan_caret(source, at, Bold).unwrap().unwrap().replacement, "**text**", "{source:?}");
    }
}

#[test]
fn block_commands_still_refuse_interior_blanks_and_unsafe_contexts() {
    let interior = "- One\n\n- Two\n";
    let at = interior.find("\n\n- Two").unwrap() + 1;
    for action in [Task, TaskChecked, Bullet, Number, Quote] {
        assert_eq!(plan(interior, [at, at], action), Err(Rejection::Unsupported), "{action:?}");
    }
    assert_eq!(plan("Alpha\nOutside\n", [0, 5], Quote), Err(Rejection::Unsupported));
    assert_eq!(plan("Alpha\nOutside\n", [0, 5], Bullet), Err(Rejection::Unsupported));
    let table = "|a|b|\n|---|---|\n|1|2|\n";
    let table_at = table.find("|1|2|").unwrap() + 1;
    for (source, at) in [("```md\ninside\n\n", 13), (table, table_at)] {
        assert!(plan(source, [at, at], Task).is_err(), "{source:?} at {at}");
        assert!(plan(source, [at, at], TaskChecked).is_err(), "{source:?} at {at}");
    }
}

fn selected_line(source: &str) -> usize {
    source.rfind('\n').map_or(0, |i| i + 1)
}

#[test]
fn selection_including_block_markers_formats_only_the_line_content() {
    for (source, content, expected) in [
        ("- One\n- Two", "Two", "- One\n- **Two**"), ("- One\r\n- Two", "Two", "- One\r\n- **Two**"),
        ("+ Two", "Two", "+ **Two**"), ("* Two", "Two", "* **Two**"), ("1. Two", "Two", "1. **Two**"),
        ("1) Two", "Two", "1) **Two**"), ("- [ ] Two", "Two", "- [ ] **Two**"), ("- [x] Two", "Two", "- [x] **Two**"),
        ("- [~] Two", "Two", "- [~] **Two**"), ("> Quote", "Quote", "> **Quote**"), ("# Heading", "Heading", "# **Heading**"),
        ("  # Heading", "Heading", "  # **Heading**"), ("- Root\n  - Leaf", "Leaf", "- Root\n  - **Leaf**"),
        ("- Two more", "Two", "- **Two** more"), ("- Two ", "Two", "- **Two** "),
    ] {
        let line = selected_line(source);
        let end = if source == "- Two more" { source.find("Two").unwrap() + 3 } else { line + source[line..].trim_end().len() };
        for (anchor, focus) in [(line, end), (end, line)] {
            let patch = plan(source, [anchor, focus], Bold).unwrap_or_else(|e| panic!("{source:?} [{anchor},{focus}]: {e:?}")).unwrap();
            let mut out = source.to_owned();
            out.replace_range(patch.range.clone(), &patch.replacement);
            assert_eq!(out, expected, "{source:?} [{anchor},{focus}]");
            let [a, b] = patch.selection;
            assert_eq!(a > b, anchor > focus, "orientation {source:?}");
            assert_eq!(&out[a.min(b)..a.max(b)], content);
        }
        for (action, open, close) in [(Italic, "*", "*"), (Strike, "~~", "~~"), (Code, "`", "`")] {
            let patch = plan(source, [line, end], action).unwrap_or_else(|e| panic!("{source:?} {action:?}: {e:?}")).unwrap();
            let mut out = source.to_owned();
            out.replace_range(patch.range.clone(), &patch.replacement);
            assert_eq!(out, expected.replace("**Two**", &format!("{open}Two{close}")).replace("**Quote**", &format!("{open}Quote{close}"))
                .replace("**Heading**", &format!("{open}Heading{close}")).replace("**Leaf**", &format!("{open}Leaf{close}")), "{source:?} {action:?}");
        }
    }
}

#[test]
fn selection_of_only_the_block_marker_is_refused_without_changes() {
    for (source, a, b) in [("- One\n- Two", 6, 7), ("- One\n- Two", 7, 6), ("- One\n- Two", 6, 8),
        ("- [ ] Two", 0, 5), ("- [ ] Two", 0, 6), ("> Quote", 0, 1), ("> Quote", 0, 2), ("> Quote", 2, 0),
        ("# Heading", 0, 2), ("1. Two", 0, 3), ("- Root\n  - Leaf", 7, 10), ("- ", 0, 2),
        ("> > nested", 0, 10), ("> > nested", 0, 4), ("> > nested", 2, 4)] {
        assert_eq!(plan(source, [a, b], Bold), Err(Rejection::Unsupported), "{source:?} [{a},{b}]");
    }
    // Selecting just the separating space trims to nothing and asks for text, as before.
    assert_eq!(plan("- One\n- Two", [7, 8], Bold), Err(Rejection::SelectText));
    // Content inside an unrecognized container keeps its previous behavior.
    assert_eq!(apply("> > nested", 4, 10, Bold).0, "> > **nested**");
    // Selecting only the content still formats exactly that content.
    assert_eq!(apply("- One\n- Two", 8, 11, Bold).0, "- One\n- **Two**");
}
