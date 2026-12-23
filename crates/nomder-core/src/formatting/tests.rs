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
