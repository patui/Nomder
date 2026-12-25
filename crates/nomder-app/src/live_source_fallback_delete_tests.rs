//! Raw-source fallback blocks in Live Edit accept Backspace, Delete,
//! selection deletion and Cut as literal Markdown edits.
use crate::menu_tests::{Fixture, key, runtime, settle};
use rune::{Key, KeyEvent, Mods};

const CMD: Mods = Mods { ctrl: true, cmd: true, shift: false, alt: false, logo: false };

const USER_REPRO: &str = "- 模型是否支持自动检测或夹杂，以卡 0a![Untitled](assets/Untitled-0f2db0f5.jpg)对已加载模型的能力核对为\n";
const IMAGE: &str = "![Untitled](assets/Untitled-0f2db0f5.jpg)";

fn live(raw: &str) -> (Fixture, rune::Runtime<crate::workspace::State>) {
    let f = Fixture::new();
    let p = f.file("l.md", raw);
    let mut rt = runtime(&[p]);
    rt.click("mode-live");
    settle(&mut rt);
    (f, rt)
}
fn select_src(rt: &mut rune::Runtime<crate::workspace::State>, a: usize, b: usize) {
    rt.update(|s, _| {
        let d = s.active_doc_mut().unwrap();
        d.editor_mut().set_selection(a, b);
        d.sync_live();
    });
    settle(rt);
}
fn src(rt: &rune::Runtime<crate::workspace::State>) -> String {
    rt.state.active_doc().unwrap().editor().text.clone()
}
fn raw_kinds(rt: &rune::Runtime<crate::workspace::State>) -> usize {
    rt.state.active_doc().unwrap().live.as_ref().map(|l| l.view.raw_blocks.len()).unwrap_or(0)
}
fn undo(rt: &mut rune::Runtime<crate::workspace::State>) {
    rt.key(KeyEvent { key: Key::Command('z'), mods: CMD });
    settle(rt);
}
fn cut(rt: &mut rune::Runtime<crate::workspace::State>) -> String {
    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);
    rt.key(KeyEvent { key: Key::Command('x'), mods: CMD });
    settle(rt);
    board.text().map(|t| t.to_string()).unwrap_or_default()
}
fn assert_ok(rt: &rune::Runtime<crate::workspace::State>, what: &str) {
    assert!(
        !rt.state.status.contains("Cannot safely delete"),
        "{what}: refused with {:?}",
        rt.state.status
    );
    assert!(rt.state.status.is_empty(), "{what}: status {:?}", rt.state.status);
}

#[test]
fn user_repro_backspace_and_delete_beside_the_inline_image_are_literal() {
    let img_end = USER_REPRO.find(IMAGE).unwrap() + IMAGE.len();
    let (_f, mut rt) = live(USER_REPRO);
    // #160: the repro is rich Live Edit and paints the inline image over its
    // spelling. The painted image is atomic, so Backspace right after it
    // removes the whole image reference.
    assert_eq!(raw_kinds(&rt), 0, "repro renders as rich Live Edit");
    assert_eq!(rt.state.active_doc().unwrap().live.as_ref().unwrap().view.inline_images.len(), 1);
    select_src(&mut rt, img_end, img_end);
    key(&mut rt, Key::Backspace);
    settle(&mut rt);
    assert_ok(&rt, "Backspace after image");
    assert_eq!(src(&rt), USER_REPRO.replace(IMAGE, ""));
    undo(&mut rt);
    assert_eq!(src(&rt), USER_REPRO);

    let img = USER_REPRO.find(IMAGE).unwrap();
    select_src(&mut rt, img, img);
    key(&mut rt, Key::Delete);
    settle(&mut rt);
    assert_ok(&rt, "Delete at image start");
    assert_eq!(src(&rt), USER_REPRO.replace(IMAGE, ""));
    undo(&mut rt);
    assert_eq!(src(&rt), USER_REPRO);
}

#[test]
fn user_repro_selection_delete_and_cut_of_the_image_syntax() {
    let img = USER_REPRO.find(IMAGE).unwrap();
    let img_end = img + IMAGE.len();
    let without = USER_REPRO.replace(IMAGE, "");
    for k in [Key::Backspace, Key::Delete] {
        let (_f, mut rt) = live(USER_REPRO);
        select_src(&mut rt, img, img_end);
        key(&mut rt, k.clone());
        settle(&mut rt);
        assert_ok(&rt, &format!("selection {k:?} of image syntax"));
        assert_eq!(src(&rt), without);
        assert_eq!(raw_kinds(&rt), 0);
        undo(&mut rt);
        assert_eq!(src(&rt), USER_REPRO);
    }
    let (_f, mut rt) = live(USER_REPRO);
    select_src(&mut rt, img_end, img);
    let copied = cut(&mut rt);
    assert_ok(&rt, "Cut of image syntax");
    assert_eq!(src(&rt), without);
    assert_eq!(copied, IMAGE);
    undo(&mut rt);
    assert_eq!(src(&rt), USER_REPRO);

    // Selection across surrounding text and the image.
    let (a, b) = (img - "0a".len(), img_end + "对".len());
    let (_f, mut rt) = live(USER_REPRO);
    select_src(&mut rt, a, b);
    key(&mut rt, Key::Backspace);
    settle(&mut rt);
    assert_ok(&rt, "selection across text and image");
    assert_eq!(src(&rt), format!("{}{}", &USER_REPRO[..a], &USER_REPRO[b..]));
    undo(&mut rt);
    assert_eq!(src(&rt), USER_REPRO);
}

#[test]
fn user_repro_repeated_backspace_from_the_end_empties_the_block_without_refusal() {
    let (_f, mut rt) = live(USER_REPRO);
    let end = USER_REPRO.trim_end().len();
    select_src(&mut rt, end, end);
    for _ in 0..80 {
        if src(&rt).trim().is_empty() {
            break;
        }
        let before = src(&rt);
        key(&mut rt, Key::Backspace);
        settle(&mut rt);
        assert_ok(&rt, &format!("repeated Backspace at {before:?}"));
        assert_ne!(src(&rt), before, "stuck at {before:?}");
    }
    assert!(src(&rt).trim().is_empty(), "left {:?}", src(&rt));
}

const KINDS: &[&str] = &[
    "> - nested ![a](b.png) text\n",
    "text <b>html</b> end\n",
    "<div>\nblock\n</div>\n",
    "- item <span>x</span> y\n",
    "see [text][ref] here\n\n[ref]: http://x\n",
    "see ![alt][ref] here\n\n[ref]: b.png\n",
    "note[^1] here\n\n[^1]: foot\n",
    "math $x^2$ inline\n",
    "- item $x$ y\n",
    "| a | b |\n|---|---|\n| ![i](x.png) | d |\n",
    "```\nunclosed code\n",
    "> quote\nlazy ![a](b.png)\n",
    "- item\n\n    indented code\n",
    "[ref]: /url \"title\"\n",
];

#[test]
fn every_fallback_kind_deletes_backward_and_forward_through_the_block() {
    for raw in KINDS {
        for (k, from_start) in [(Key::Backspace, false), (Key::Delete, true)] {
            let (_f, mut rt) = live(raw);
            assert!(raw_kinds(&rt) > 0, "{raw:?} is not a raw-source fallback");
            let block_end = rt.state.active_doc().unwrap().live.as_ref().unwrap().view.raw_blocks[0].range.end;
            let block_start = rt.state.active_doc().unwrap().live.as_ref().unwrap().view.raw_blocks[0].range.start;
            // Keep going while the document still shows a raw-source fallback.
            for _ in 0..60 {
                if raw_kinds(&rt) == 0 || src(&rt).trim().is_empty() { break; }
                let before = src(&rt);
                // Literal edits can split one raw block into prose plus a
                // remaining raw block; keep the caret inside a raw block.
                let (bs, be) = {
                    let b = &rt.state.active_doc().unwrap().live.as_ref().unwrap().view.raw_blocks[0];
                    (b.range.start, b.range.end)
                };
                if from_start { select_src(&mut rt, bs, bs); } else { select_src(&mut rt, be, be); }
                key(&mut rt, k.clone());
                settle(&mut rt);
                assert_ok(&rt, &format!("{raw:?} {k:?} at {before:?}"));
                assert_ne!(src(&rt), before, "{raw:?} {k:?} stuck at {before:?}");
            }
        }
    }
}

#[test]
fn every_fallback_kind_selection_delete_and_cut_inside_the_block() {
    for raw in KINDS {
        let (_f, mut rt) = live(raw);
        let (bs, be) = {
            let l = rt.state.active_doc().unwrap().live.as_ref().unwrap();
            let b = &l.view.raw_blocks[0];
            (b.range.start, b.range.end)
        };
        // Select the whole raw block text.
        select_src(&mut rt, bs, be);
        key(&mut rt, Key::Backspace);
        settle(&mut rt);
        assert_ok(&rt, &format!("{raw:?} select whole block + Backspace"));
        assert!(!src(&rt).contains(&raw[bs..be]), "{raw:?} left {:?}", src(&rt));
        undo(&mut rt);
        assert_eq!(src(&rt), *raw, "undo {raw:?}");

        // Select an interior slice.
        let mid = raw[bs..be].char_indices().nth(2).map(|(i, _)| bs + i).unwrap_or(bs);
        let mid2 = raw[mid..be].char_indices().nth(3).map(|(i, _)| mid + i).unwrap_or(be);
        if mid < mid2 {
            select_src(&mut rt, mid, mid2);
            let copied = cut(&mut rt);
            assert_ok(&rt, &format!("{raw:?} cut interior"));
            assert_eq!(src(&rt), format!("{}{}", &raw[..mid], &raw[mid2..]), "cut {raw:?}");
            assert_eq!(copied, raw[mid..mid2], "clipboard {raw:?}");
            undo(&mut rt);
            assert_eq!(src(&rt), *raw, "undo cut {raw:?}");
        }
    }
}
