//! Issue #52: the source editor viewport (`editor-scroll-{id}`) owns scrolling
//! because `CodeEditor` runs with `.internal_scroll(false)`, but it had no
//! scrollbar. Pure Editor mode therefore showed none, and Split mode only showed
//! the preview's. The editor now carries the same native scrollbar as the preview.
use crate::menu_tests::{Fixture, runtime, settle};
use crate::workspace::Mode;
use rune::{Key, KeyEvent, Mods, Runtime};

type Rt = Runtime<crate::workspace::State>;

fn long_document() -> String {
    let mut md = String::new();
    for i in 0..40 {
        md.push_str(&format!("# Section {i:02}\n\n"));
        for _ in 0..6 {
            md.push_str("Plain paragraph text between headings.\n\n");
        }
    }
    md
}

fn by_path(rt: &Rt, suffix: &str) -> Option<rune::ElementInfo> {
    rt.elements().into_iter().find(|e| e.path.ends_with(suffix) && !e.exiting)
}

/// Thumb rect of the scrollbar attached to viewport `key`, if that scrollbar exists.
fn thumb(rt: &Rt, key: &str) -> Option<[f32; 4]> {
    let area = format!("{key}-scroll-area");
    let bar = rt.elements().into_iter().find(|e| {
        e.path.ends_with(&format!("{area}/scroll-bar")) && !e.exiting
    })?;
    assert!(bar.rect[2] > 0. && bar.rect[3] > 0., "{key}: scrollbar track has no size: {:?}", bar.rect);
    let t = by_path(rt, &format!("{area}/scroll-bar/thumb-slot/thumb"))
        .unwrap_or_else(|| panic!("{key}: scrollbar without thumb"));
    assert!(t.rect[2] > 0. && t.rect[3] > 0., "{key}: thumb not visible: {:?}", t.rect);
    Some(t.rect)
}

fn offset(rt: &Rt, key: &str) -> f64 {
    rt.scroll_offset_f64(key).unwrap_or_else(|| panic!("missing {key}")).1
}

fn wheel(rt: &mut Rt, key: &str, dy: f32) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
    rt.wheel(x, y, dy);
    settle(rt);
}

fn active_id(rt: &Rt) -> u64 {
    rt.state.active_id().unwrap()
}

fn cmd_o_shift() -> KeyEvent {
    KeyEvent {
        key: Key::Command('o'),
        mods: Mods {
            cmd: true,
            ctrl: !cfg!(target_os = "macos"),
            logo: cfg!(target_os = "macos"),
            shift: true,
            ..Mods::default()
        },
    }
}

#[test]
fn pure_editor_mode_shows_the_native_scrollbar_and_tracks_scrolling() {
    let f = Fixture::new();
    let md = long_document();
    let mut rt = runtime(&[f.file("long.md", &md)]);
    rt.click("mode-editor");
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Editor);
    let key = format!("editor-scroll-{}", active_id(&rt));

    let top = thumb(&rt, &key).expect("pure Editor mode must render the editor scrollbar");
    assert!(offset(&rt, &key) < 1.);

    wheel(&mut rt, &key, -1500.);
    let scrolled = offset(&rt, &key);
    assert!(scrolled > 100., "wheel did not scroll the editor: {scrolled}");
    let moved = thumb(&rt, &key).expect("scrollbar stays mounted after scrolling");
    assert!(moved[1] > top[1] + 5., "thumb did not follow the scroll: {top:?} -> {moved:?}");

    // Dragging the thumb scrolls the editor further down.
    let (tx, ty) = (moved[0] + moved[2] / 2., moved[1] + moved[3] / 2.);
    rt.pointer_down(tx, ty);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(tx, ty + 120.);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(tx, ty + 120.);
    settle(&mut rt);
    let dragged = offset(&rt, &key);
    assert!(dragged > scrolled + 100., "thumb drag did not scroll: {scrolled} -> {dragged}");
    let dragged_thumb = thumb(&rt, &key).unwrap();
    assert!(dragged_thumb[1] > moved[1] + 5., "thumb did not move with the drag");

    // Editing keeps working and the source stays intact.
    rt.update(|s, _| {
        let d = s.active_doc_mut().unwrap();
        d.editor_mut().set_caret(0);
        d.editor_mut().insert("Intro\\n");
    });
    settle(&mut rt);
    assert!(rt.state.active_doc().unwrap().editor().text.starts_with("Intro\\n# Section 00"));
    assert!(thumb(&rt, &key).is_some(), "scrollbar lost after editing");
}

#[test]
fn split_mode_shows_scrollbars_on_both_editor_and_preview_panes() {
    let f = Fixture::new();
    let md = long_document();
    let mut rt = runtime(&[f.file("long-split.md", &md)]);
    rt.click("mode-split");
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Split);
    let id = active_id(&rt);
    let editor = format!("editor-scroll-{id}");
    let preview = format!("scroll-{id}");
    let editor_top = thumb(&rt, &editor).expect("Split editor pane must render its scrollbar");
    thumb(&rt, &preview).expect("Split preview pane keeps its scrollbar");

    // Wheel over the editor scrolls it and the preview follows (scroll sync).
    wheel(&mut rt, &editor, -1200.);
    let e = offset(&rt, &editor);
    let p = offset(&rt, &preview);
    assert!(e > 100. && p > 50., "split scroll sync broken: editor {e}, preview {p}");
    let editor_moved = thumb(&rt, &editor).unwrap();
    assert!(editor_moved[1] > editor_top[1] + 5., "editor thumb did not follow: {editor_top:?} -> {editor_moved:?}");

    // Switching Split -> Editor -> Split keeps the editor scrollbar.
    rt.click("mode-editor");
    settle(&mut rt);
    thumb(&rt, &editor).expect("Editor mode after Split keeps the scrollbar");
    rt.click("mode-split");
    settle(&mut rt);
    thumb(&rt, &editor).expect("Split after Editor keeps the editor scrollbar");
    assert_eq!(rt.state.active_doc().unwrap().editor().text, md);
}

#[test]
fn editor_scrollbar_does_not_break_split_outline_jumps() {
    let f = Fixture::new();
    let md = long_document();
    let mut rt = runtime(&[f.file("outline.md", &md)]);
    rt.click("mode-split");
    settle(&mut rt);
    rt.click("outline-direct");
    settle(&mut rt);
    let id = active_id(&rt);
    let editor = format!("editor-scroll-{id}");
    thumb(&rt, &editor).expect("editor scrollbar present with the Outline open");
    let before = thumb(&rt, &editor).unwrap();

    rt.key(cmd_o_shift());
    settle(&mut rt);
    rt.key(Key::Home.into());
    settle(&mut rt);
    for _ in 0..30 {
        rt.key(Key::Down.into());
        settle(&mut rt);
    }
    rt.key(Key::Enter.into());
    settle(&mut rt);
    rt.frame(1.25);
    let jumped = offset(&rt, &editor);
    let d = rt.state.active_doc().unwrap();
    let layout = d.scroll_sync.source.snapshot().expect("split source layout");
    let want = f64::from(layout.y_for_byte(d.outline[30].offset) + layout.pad_y());
    assert!(jumped > 100. && (jumped - want).abs() < 2., "outline jump: editor {jumped}, heading line {want}");
    let after = thumb(&rt, &editor).expect("editor scrollbar present after the Outline jump");
    assert!(after[1] > before[1] + 5., "thumb did not follow the Outline jump");
    assert_eq!(rt.state.active_doc().unwrap().editor().text, md);
}

#[test]
fn short_document_in_editor_mode_still_renders_without_errors() {
    let f = Fixture::new();
    let mut rt = runtime(&[f.file("short.md", "# Short\\n\\nOne paragraph.\\n")]);
    rt.click("mode-editor");
    settle(&mut rt);
    let key = format!("editor-scroll-{}", active_id(&rt));
    assert!(rt.find(&key).is_some());
    assert!(offset(&rt, &key) < 1.);
    // The wrapper must not change the editor viewport geometry.
    let area = by_path(&rt, &format!("{key}-scroll-area")).expect("scrollbar wrapper");
    let view = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key.as_str())).unwrap();
    assert_eq!(area.rect, view.rect, "scrollbar wrapper changed the editor viewport");
}

// Issue #167: hovering or dragging the thumb must not shrink it (Rune's native
// default `hover_width` is 4 px while the viewports set `width` to 8 px), and
// Live Edit must show the same native scrollbar as the other viewports.

fn live_key(rt: &Rt) -> String {
    let d = rt.state.active_doc().expect("active doc");
    let fm = d.live.as_ref().expect("live surface").field.model_id();
    format!("live-rows-scroll-{}-{fm}", d.id)
}

fn continuous_key(rt: &Rt) -> Option<String> {
    rt.elements()
        .into_iter()
        .filter(|e| !e.exiting)
        .filter_map(|e| e.key)
        .find(|k| k.starts_with("continuous-scroll-"))
}

/// Thumb width at rest, with the pointer over the thumb, and while dragging it.
fn thumb_widths(rt: &mut Rt, key: &str) -> (f32, f32, f32) {
    rt.pointer_move(4., 4.);
    settle(rt);
    let rest = thumb(rt, key).unwrap_or_else(|| panic!("{key}: no scrollbar"));
    let (cx, cy) = (rest[0] + rest[2] / 2., rest[1] + rest[3] / 2.);
    rt.pointer_move(cx, cy);
    settle(rt);
    let hover = thumb(rt, key).unwrap_or_else(|| panic!("{key}: scrollbar lost on hover"));
    rt.pointer_down(cx, cy);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(cx, cy + 30.);
    rt.frame(1.0 / 60.0);
    settle(rt);
    let drag = thumb(rt, key).unwrap_or_else(|| panic!("{key}: scrollbar lost while dragging"));
    rt.pointer_up(cx, cy + 30.);
    settle(rt);
    rt.pointer_move(4., 4.);
    settle(rt);
    (rest[2], hover[2], drag[2])
}

fn assert_no_hover_shrink(mode: &str, (rest, hover, drag): (f32, f32, f32)) {
    assert!(rest >= 8., "{mode}: thumb at rest is {rest} px, expected 8 px");
    assert!(hover >= 8., "{mode}: thumb shrank to {hover} px on hover (rest {rest} px)");
    assert!(drag >= 8., "{mode}: thumb shrank to {drag} px while dragging (rest {rest} px)");
    assert_eq!(hover, rest, "{mode}: hover changed the thumb width");
}

#[test]
fn hovering_the_scrollbar_thumb_does_not_shrink_it() {
    let f = Fixture::new();
    let md = long_document();
    let mut rt = runtime(&[f.file("hover.md", &md)]);
    let id = active_id(&rt);

    rt.click("mode-editor");
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Editor);
    assert_no_hover_shrink("Editor", thumb_widths(&mut rt, &format!("editor-scroll-{id}")));

    rt.click("mode-preview");
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Preview);
    let preview = continuous_key(&rt).unwrap_or_else(|| format!("scroll-{id}"));
    assert_no_hover_shrink("Preview", thumb_widths(&mut rt, &preview));

    rt.click("mode-split");
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Split);
    assert_no_hover_shrink("Split editor", thumb_widths(&mut rt, &format!("editor-scroll-{id}")));

    rt.click("mode-live");
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Live);
    let live = live_key(&rt);
    assert_no_hover_shrink("Live Edit", thumb_widths(&mut rt, &live));
}

#[test]
fn live_edit_mode_shows_the_native_scrollbar_and_tracks_scrolling() {
    let f = Fixture::new();
    let md = long_document();
    let mut rt = runtime(&[f.file("live-long.md", &md)]);
    rt.click("mode-live");
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Live);
    let key = live_key(&rt);

    let top = thumb(&rt, &key).expect("Live Edit mode must render the native scrollbar");
    assert!(top[2] >= 8., "Live Edit thumb width {} px", top[2]);
    let start = offset(&rt, &key);

    wheel(&mut rt, &key, -1500.);
    let scrolled = offset(&rt, &key);
    assert!(scrolled > start + 100., "wheel did not scroll Live Edit: {start} -> {scrolled}");
    let moved = thumb(&rt, &key).expect("Live Edit scrollbar stays mounted after scrolling");
    assert!(moved[1] > top[1] + 5., "Live Edit thumb did not follow the scroll: {top:?} -> {moved:?}");

    // Dragging the thumb scrolls Live Edit further down.
    let (tx, ty) = (moved[0] + moved[2] / 2., moved[1] + moved[3] / 2.);
    rt.pointer_down(tx, ty);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(tx, ty + 120.);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(tx, ty + 120.);
    settle(&mut rt);
    let dragged = offset(&rt, &key);
    assert!(dragged > scrolled + 100., "Live Edit thumb drag did not scroll: {scrolled} -> {dragged}");
    let dragged_thumb = thumb(&rt, &key).unwrap();
    assert!(dragged_thumb[1] > moved[1] + 5., "Live Edit thumb did not move with the drag");

    // The scrollbar wrapper must not change the Live Edit viewport geometry.
    let area = by_path(&rt, &format!("{key}-scroll-area")).expect("Live Edit scrollbar wrapper");
    let view = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key.as_str())).unwrap();
    assert_eq!(area.rect, view.rect, "scrollbar wrapper changed the Live Edit viewport");
    assert_eq!(rt.state.active_doc().unwrap().editor().text, md);
}

