//! App-level regressions: Space at the right edge of a concealed inline span
//! exits the span, later typing stays outside, and one Undo restores the source.
use crate::menu_tests::{Fixture, key, runtime, settle};
use crate::workspace::Mode;
use rune::{Key, KeyEvent, Mods};

fn undo(rt: &mut rune::Runtime<crate::workspace::State>) {
    rt.key(KeyEvent {
        key: Key::Command('z'),
        mods: Mods { ctrl: true, cmd: true, ..Mods::NONE },
    });
    settle(rt);
}

fn live(raw: &str, name: &str) -> (Fixture, rune::Runtime<crate::workspace::State>) {
    let f = Fixture::new();
    let p = f.file(name, raw);
    let mut rt = runtime(&[p]);
    rt.click("mode-live");
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Live);
    (f, rt)
}

fn caret(rt: &mut rune::Runtime<crate::workspace::State>, source: usize) {
    rt.update(|s, _| {
        let d = s.active_doc_mut().unwrap();
        d.editor_mut().set_selection(source, source);
        d.sync_live();
    });
    settle(rt);
}

fn text(rt: &rune::Runtime<crate::workspace::State>) -> String {
    rt.state.active_doc().unwrap().editor().text.clone()
}

fn pending(rt: &rune::Runtime<crate::workspace::State>) -> bool {
    rt.state.active_doc().unwrap().pending_live()
}

fn typed(rt: &mut rune::Runtime<crate::workspace::State>, s: &str) {
    for ch in s.chars() {
        key(rt, Key::Text(ch.to_string()));
        settle(rt);
    }
}

#[test]
fn space_at_inline_right_edge_exits_span_and_undoes_once() {
    for (i, (raw, edge, exited)) in [
        ("**天不错吧天气**\n", 20, "**天不错吧天气** "),
        ("__天不错吧天气__\n", 20, "__天不错吧天气__ "),
        ("*斜体*\n", 7, "*斜体* "),
        ("_斜体_\n", 7, "_斜体_ "),
        ("~~删除~~\n", 8, "~~删除~~ "),
        ("`code`\n", 5, "`code` "),
        ("[text](https://example.com)\n", 5, "[text](https://example.com) "),
        ("**[link](url)**\n", 7, "**[link](url)** "),
        ("[**b**](url)\n", 4, "[**b**](url) "),
    ]
    .into_iter()
    .enumerate()
    {
        let (_f, mut rt) = live(raw, &format!("inline-exit-{i}.md"));
        caret(&mut rt, edge);
        typed(&mut rt, " ");
        assert!(!pending(&rt), "{raw:?}: Space must not lock Live Edit");
        assert_eq!(text(&rt), format!("{exited}\n"), "{raw:?}");
        typed(&mut rt, "xy");
        assert!(!pending(&rt), "{raw:?}");
        assert_eq!(text(&rt), format!("{exited}xy\n"), "{raw:?}: later text stays outside");
        undo(&mut rt);
        undo(&mut rt);
        assert_eq!(text(&rt), format!("{exited}\n"), "{raw:?}");
        undo(&mut rt);
        assert_eq!(text(&rt), raw, "{raw:?}: one Undo restores the Space");
    }
}

#[test]
fn typing_inside_inline_span_is_unchanged() {
    let raw = "**天不错吧天气**\n";
    let (_f, mut rt) = live(raw, "inline-exit-middle.md");
    caret(&mut rt, 8);
    typed(&mut rt, " x");
    assert_eq!(text(&rt), "**天不 x错吧天气**\n");
    let (_f, mut rt) = live(raw, "inline-exit-letter.md");
    caret(&mut rt, 20);
    typed(&mut rt, "x");
    assert_eq!(text(&rt), "**天不错吧天气x**\n");
}
