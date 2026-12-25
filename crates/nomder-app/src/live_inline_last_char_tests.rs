use crate::menu_tests::{Fixture, key, runtime, settle};
use rune::{Key, KeyEvent, Mods};

const CMD: Mods = Mods { ctrl: true, cmd: true, shift: false, alt: false, logo: false };
const SHIFT: Mods = Mods { shift: true, ctrl: false, cmd: false, alt: false, logo: false };

fn live(raw: &str) -> (Fixture, rune::Runtime<crate::workspace::State>) {
    let f = Fixture::new();
    let p = f.file("l.md", raw);
    let mut rt = runtime(&[p]);
    rt.click("mode-live");
    settle(&mut rt);
    (f, rt)
}
fn caret_src(rt: &mut rune::Runtime<crate::workspace::State>, n: usize) {
    rt.update(|s, _| {
        let d = s.active_doc_mut().unwrap();
        d.editor_mut().set_selection(n, n);
        d.sync_live();
    });
    settle(rt);
}
fn src(rt: &rune::Runtime<crate::workspace::State>) -> String {
    rt.state.active_doc().unwrap().editor().text.clone()
}
fn vis(rt: &rune::Runtime<crate::workspace::State>) -> String {
    rt.state.active_doc().unwrap().live.as_ref().map(|l| l.view.visible.clone()).unwrap_or_default()
}

fn erase(raw: &str, k: Key, from_start: bool) -> Result<String, String> {
    let (_f, mut rt) = live(raw);
    if from_start { caret_src(&mut rt, 0); } else { caret_src(&mut rt, raw.len()); }
    for _ in 0..40 {
        if vis(&rt).trim().is_empty() { return Ok(src(&rt)); }
        let before = src(&rt);
        key(&mut rt, k.clone());
        settle(&mut rt);
        if !rt.state.status.is_empty() {
            return Err(format!("refused at {before:?}: {}", rt.state.status));
        }
        if src(&rt) == before {
            return Err(format!("stuck at {before:?} vis {:?}", vis(&rt)));
        }
    }
    Err(format!("did not empty {raw:?}, last {:?}", src(&rt)))
}

const CASES: &[&str] = &[
    "**text**", "*text*", "__text__", "_text_", "~~text~~", "`code`", "[text](https://example.com)",
    "**中**", "a **t** b", "**t** b", "*t* b", "~~t~~ b", "`t` b", "[t](u) b", "***t*** b",
    "***天气***", "**_天气_**", "**~~天气~~**", "[**天气**](https://example.com)", "[***天气***](url)", "**`code`**", "*_天气_*",
    "# t\n", "## t\n", "# **t**\n", "## ***标题***\n", "# t\n\n后文",
    "> **引用**", "> text", "> > text", "> > ", "> - item",
    "- **条目**", "- a\n  - subitem", "- a\n  - [ ] subtask", "1. a\n   1. b", "- [ ] ***天气***",
    "> ", "- ", "1. ", "- [ ] ", "# ", "天***",
];

#[test]
fn live_backspace_empties_inline_block_and_nested_constructs() {
    let mut failed = Vec::new();
    for raw in CASES {
        if let Err(e) = erase(raw, Key::Backspace, false) { failed.push(format!("{raw:?}: {e}")); }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn live_delete_empties_inline_block_and_nested_constructs() {
    let mut failed = Vec::new();
    for raw in CASES {
        if let Err(e) = erase(raw, Key::Delete, true) { failed.push(format!("{raw:?}: {e}")); }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn selecting_the_last_visible_character_removes_nested_delimiters_and_undoes_once() {
    let cases = ["***天气***", "**_天气_**", "**~~天气~~**", "[**天气**](https://example.com)", "[***天气***](url)", "**`code`**", "## ***标题***\n", "> **引用**", "- **条目**", "**text**"];
    for raw in cases {
        let (_f, mut rt) = live(raw);
        caret_src(&mut rt, raw.len());
        for _ in 0..12 {
            if vis(&rt).trim_end_matches(['\n', '\r']).chars().count() <= 1 { break; }
            key(&mut rt, Key::Backspace);
            settle(&mut rt);
            assert!(rt.state.status.is_empty(), "{raw:?} {}", rt.state.status);
        }
        let before = src(&rt);
        key(&mut rt, Key::End);
        settle(&mut rt);
        rt.key(KeyEvent { key: Key::Left, mods: SHIFT });
        settle(&mut rt);
        key(&mut rt, Key::Backspace);
        settle(&mut rt);
        assert!(rt.state.status.is_empty(), "selection delete refused {raw:?}: {}", rt.state.status);
        assert!(vis(&rt).trim().is_empty(), "{raw:?} left {:?}", src(&rt));
        assert!(!src(&rt).contains("**") && !src(&rt).contains("~~") && !src(&rt).contains('`'), "stray markers {raw:?} -> {:?}", src(&rt));
        rt.key(KeyEvent { key: Key::Command('z'), mods: CMD });
        settle(&mut rt);
        assert_eq!(src(&rt), before, "undo {raw:?}");
    }
}

#[test]
fn cut_of_nested_inline_content_removes_concealed_delimiters() {
    for raw in ["***天气***", "**~~天气~~**", "[***天气***](url)", "**`code`**"] {
        let (_f, mut rt) = live(raw);
        let board = rune::clipboard::memory();
        rt.use_clipboard(&board);
        rt.key(KeyEvent { key: Key::Command('a'), mods: CMD });
        settle(&mut rt);
        rt.key(KeyEvent { key: Key::Command('x'), mods: CMD });
        settle(&mut rt);
        assert!(rt.state.status.is_empty(), "cut refused {raw:?}: {}", rt.state.status);
        assert_eq!(src(&rt), "", "cut {raw:?}");
    }
}

#[test]
fn toolbar_prefix_and_inline_inserts_backspace_immediately() {
    for name in ["format-bold", "format-italic", "format-strike", "format-code", "format-bullet", "format-number", "format-task", "format-quote"] {
        let (_f, mut rt) = live("");
        rt.click(name);
        settle(&mut rt);
        assert!(!src(&rt).is_empty(), "{name} inserted nothing");
        for _ in 0..8 {
            if src(&rt).is_empty() { break; }
            let before = src(&rt);
            key(&mut rt, Key::Backspace);
            settle(&mut rt);
            assert!(rt.state.status.is_empty(), "{name} refused at {before:?}: {}", rt.state.status);
            assert_ne!(src(&rt), before, "{name} stuck at {before:?}");
        }
        assert!(src(&rt).is_empty(), "{name} left {:?}", src(&rt));
    }
    for name in ["format-heading-h1", "format-heading-h2"] {
        let (_f, mut rt) = live("");
        rt.click("format-heading-trigger");
        settle(&mut rt);
        rt.click(name);
        settle(&mut rt);
        assert!(!src(&rt).is_empty(), "{name} inserted nothing");
        for _ in 0..6 {
            if src(&rt).is_empty() { break; }
            let before = src(&rt);
            key(&mut rt, Key::Backspace);
            settle(&mut rt);
            assert!(rt.state.status.is_empty(), "{name} refused at {before:?}: {}", rt.state.status);
        }
        assert!(src(&rt).is_empty(), "{name} left {:?}", src(&rt));
    }
}

#[test]
fn table_cell_backspace_removes_last_bold_character_and_markers() {
    let raw = "| **ab** | c |\n| --- | --- |\n| d | e |\n";
    let (_f, mut rt) = live(raw);
    rt.update(|s, tx| {
        let d = s.active_doc().unwrap();
        let view = &d.live.as_ref().unwrap().view;
        let addr = nomder_core::live_edit::CellAddress {
            table_start: view.tables[0].source.start,
            row: nomder_core::table_edit::Row::Header,
            column: 0,
        };
        let target = crate::workspace::live_edit::InputTarget::bind(d).unwrap();
        s.activate_live_cell(target, addr, tx);
    });
    settle(&mut rt);
    key(&mut rt, Key::Backspace);
    settle(&mut rt);
    assert_eq!(src(&rt), "| **a** | c |\n| --- | --- |\n| d | e |\n");
    key(&mut rt, Key::Backspace);
    settle(&mut rt);
    assert!(rt.state.status.is_empty(), "{}", rt.state.status);
    assert_eq!(src(&rt), "|  | c |\n| --- | --- |\n| d | e |\n");
}
