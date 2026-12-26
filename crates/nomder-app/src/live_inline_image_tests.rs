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

const TINY_RED_PNG: &[u8] = &[
    0x89,0x50,0x4e,0x47,0x0d,0x0a,0x1a,0x0a,0x00,0x00,0x00,0x0d,0x49,0x48,0x44,0x52,
    0x00,0x00,0x00,0x01,0x00,0x00,0x00,0x01,0x08,0x02,0x00,0x00,0x00,0x90,0x77,0x53,
    0xde,0x00,0x00,0x00,0x0c,0x49,0x44,0x41,0x54,0x08,0xd7,0x63,0xf8,0xcf,0xc0,0x00,
    0x00,0x03,0x01,0x01,0x00,0x18,0xdd,0x8d,0xb0,0x00,0x00,0x00,0x00,0x49,0x45,0x4e,
    0x44,0xae,0x42,0x60,0x82,
];

#[test]
fn live_edit_renders_reference_angle_bracket_duplicate_alt_and_empty_alt_images() {
    let f = Fixture::new();
    for (name, doc, expected_images) in [
        (
            "Ref.md",
            "Reference ![diagram][logo] after.\n\n[logo]: assets/pic.png\n",
            1usize,
        ),
        (
            "CaseA.md",
            "Before\n![Photo One](<assets/Photo One-3092d624.png>)\n![Photo One](<assets/Photo One-e2aa0688.png>)\nAfter\n",
            2usize,
        ),
        (
            "CaseB.md",
            "Before\n![](assets/pasted-3092d624.png)\nAfter\n",
            1usize,
        ),
    ] {
        let p = f.file(name, doc);
        let assets = p.parent().unwrap().join("assets");
        std::fs::create_dir_all(&assets).unwrap();
        std::fs::write(assets.join("pic.png"), TINY_RED_PNG).unwrap();
        std::fs::write(assets.join("Photo One-3092d624.png"), TINY_RED_PNG).unwrap();
        std::fs::write(assets.join("Photo One-e2aa0688.png"), TINY_RED_PNG).unwrap();
        std::fs::write(assets.join("pasted-3092d624.png"), TINY_RED_PNG).unwrap();

        let mut rt = runtime(std::slice::from_ref(&p));
        live(&mut rt);
        for _ in 0..15 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            settle(&mut rt);
            let imgs = rt.instances.iter().filter(|q| q.params[1] == rune::render::KIND_IMAGE).count();
            if imgs == expected_images {
                break;
            }
        }
        let d = rt.state.active_doc().unwrap();
        let l = d.live.as_ref().unwrap();
        assert_eq!(l.view.inline_images.len(), expected_images, "{name}: {:?}", l.view.inline_images);
        assert_eq!(pill_ranges(&rt).len(), expected_images, "{name}");
        let imgs = rt.instances.iter().filter(|q| q.params[1] == rune::render::KIND_IMAGE).count();
        assert_eq!(imgs, expected_images, "{name}: expected {expected_images} rendered KIND_IMAGE instances");
        assert_eq!(text(&rt), doc, "{name}: source bytes must stay exact");
    }

    // Backspace + Undo on reference-style image removes only the image spelling
    let ref_doc = "Reference ![diagram][logo] after.\n\n[logo]: assets/pic.png\n";
    let p = f.file("RefDelete.md", ref_doc);
    let mut rt = runtime(std::slice::from_ref(&p));
    rt.use_clipboard(&rune::clipboard::memory());
    live(&mut rt);
    let (start, end) = pill_ranges(&rt)[0];
    select(&mut rt, end, end);
    rt.key(KeyEvent::from(Key::Backspace));
    settle(&mut rt);
    assert_eq!(text(&rt), "Reference  after.\n\n[logo]: assets/pic.png\n");
    assert!(pill_ranges(&rt).is_empty());
    rt.key(KeyEvent { key: Key::Command('z'), mods: rune::Mods { ctrl: true, cmd: true, ..rune::Mods::NONE } });
    settle(&mut rt);
    assert_eq!(text(&rt), ref_doc);
    assert_eq!(pill_ranges(&rt), vec![(start, end)]);
}
