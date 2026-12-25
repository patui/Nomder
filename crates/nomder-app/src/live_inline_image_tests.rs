//! #160: Live Edit paints inline images in paragraphs, list items and quotes,
//! and keeps deletion/Undo exact around them.
use crate::menu_tests::{Fixture, runtime, settle};
use crate::workspace::live_edit::InputTarget;
use rune::{Key, KeyEvent, Mark};

fn live(rt: &mut rune::Runtime<crate::workspace::State>) {
    rt.click("mode-live");
    settle(rt);
}
fn text(rt: &rune::Runtime<crate::workspace::State>) -> String {
    rt.state.active_doc().unwrap().editor().text.clone()
}
fn pill_ranges(rt: &rune::Runtime<crate::workspace::State>) -> Vec<(usize, usize)> {
    rt.state.active_doc().unwrap().live.as_ref().unwrap().field.marks().iter()
        .filter(|m| matches!(&m.mark, Mark::Pill(id) if id.starts_with("live-inline-image-")))
        .map(|m| (m.start, m.end)).collect()
}
fn select(rt: &mut rune::Runtime<crate::workspace::State>, a: usize, b: usize) {
    rt.update(|s, _| {
        let target = InputTarget::bind(s.active_doc().unwrap()).unwrap();
        s.active_doc_mut().unwrap().live.as_mut().unwrap().field.set_selection(a, b);
        s.live_selection(target);
    });
    settle(rt);
}

#[test]
fn live_edit_marks_inline_images_in_paragraph_list_and_quote() {
    let f = Fixture::new();
    let doc = "Paragraph text ![Untitled](assets/a.png) after text.\n\n- 模型 0a![Untitled](assets/a.png)对已加载\n- ![Untitled](assets/a.png)\n\n> quote ![Untitled](./assets/a.png) end\n\n![Untitled](assets/a.png)\n";
    let path = f.file("Inline.md", doc);
    let mut rt = runtime(std::slice::from_ref(&path));
    live(&mut rt);
    let d = rt.state.active_doc().unwrap();
    let l = d.live.as_ref().unwrap();
    assert_eq!(l.view.inline_images.len(), 4, "{:?}", l.view.inline_images);
    assert_eq!(l.view.images.len(), 1, "standalone image keeps its block widget");
    assert!(l.view.raw_blocks.is_empty(), "{:?}", l.view.raw_blocks);
    let pills = pill_ranges(&rt);
    assert_eq!(pills.len(), 4);
    for (i, (a, b)) in l.view.inline_images.iter().zip(&pills) {
        assert_eq!((i.display.start, i.display.end), (*a, *b));
        assert!(l.field.text[i.display.clone()].starts_with("!["));
    }
    assert_eq!(l.field.text, l.view.visible);
}

#[test]
fn live_edit_backspace_after_inline_image_removes_whole_image_with_one_undo() {
    let f = Fixture::new();
    let doc = "- 模型 0a![Untitled](assets/a.png)对已加载\n";
    let path = f.file("ListImage.md", doc);
    let mut rt = runtime(std::slice::from_ref(&path));
    rt.use_clipboard(&rune::clipboard::memory());
    live(&mut rt);
    let (start, end) = pill_ranges(&rt)[0];
    select(&mut rt, end, end);
    rt.key(KeyEvent::from(Key::Backspace));
    settle(&mut rt);
    let after = "- 模型 0a对已加载\n";
    assert_eq!(text(&rt), after);
    assert!(rt.state.status.is_empty(), "{:?}", rt.state.status);
    assert!(pill_ranges(&rt).is_empty());
    rt.key(KeyEvent { key: Key::Command('z'), mods: rune::Mods { ctrl: true, cmd: true, ..rune::Mods::NONE } });
    settle(&mut rt);
    assert_eq!(text(&rt), doc);
    assert_eq!(pill_ranges(&rt), vec![(start, end)]);

    // Text after the image deletes one character at a time, without refusal.
    let visible_end = rt.state.active_doc().unwrap().live.as_ref().unwrap().field.text.trim_end().len();
    select(&mut rt, visible_end, visible_end);
    rt.key(KeyEvent::from(Key::Backspace));
    settle(&mut rt);
    assert_eq!(text(&rt), "- 模型 0a![Untitled](assets/a.png)对已加\n");
    assert!(rt.state.status.is_empty(), "{:?}", rt.state.status);
    assert_eq!(pill_ranges(&rt).len(), 1);
}
