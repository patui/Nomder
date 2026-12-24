use crate::{
    menu_tests::{Fixture, runtime, settle},
    workspace::Mode,
};
use rune::{FileDialogKind, Key, KeyEvent, Mods};
use std::fs;

fn focused(rt: &rune::Runtime<crate::workspace::State>) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|node| node.focused)
        .and_then(|node| node.key)
}
fn cmd_o(shift: bool) -> KeyEvent {
    KeyEvent {
        key: Key::Command('o'),
        mods: Mods {
            cmd: true,
            ctrl: !cfg!(target_os = "macos"),
            logo: cfg!(target_os = "macos"),
            shift,
            ..Mods::default()
        },
    }
}

#[test]
fn ordinary_open_still_requests_one_picker_but_shift_opens_and_focuses_outline() {
    let f = Fixture::new();
    let path = f.file(
        "headings.md",
        "# First anchor\n\nContent before the end.\n\n# Tail anchor",
    );
    let bytes = fs::read(&path).unwrap();
    let mut rt = runtime(std::slice::from_ref(&path));
    rt.click("mode-editor");
    settle(&mut rt);
    rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_caret(4));
    let id = rt.state.active_id().unwrap();

    rt.key(cmd_o(false));
    settle(&mut rt);
    assert_eq!(rt.file_dialog().unwrap().0, FileDialogKind::Open);
    rt.key(cmd_o(true));
    settle(&mut rt);
    assert!(
        !rt.state.outline,
        "the pending file picker owns keyboard input"
    );
    assert_eq!(rt.file_dialog().unwrap().0, FileDialogKind::Open);
    rt.resolve_file_dialog(None).unwrap();
    settle(&mut rt);
    assert!(rt.file_dialog().is_none());

    rt.key(cmd_o(true));
    settle(&mut rt);
    assert!(
        rt.file_dialog().is_none(),
        "Shift shortcut opened the file picker"
    );
    assert!(rt.state.outline);
    assert_eq!(rt.state.active_id(), Some(id));
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Split);
    assert_eq!(rt.state.active_doc().unwrap().editor().focus, 4);
    let first = format!("toc-{id}-0");
    assert!(focused(&rt).is_some_and(|key| key.ends_with(&first)));
    rt.key(cmd_o(true));
    settle(&mut rt);
    assert!(rt.state.outline, "focusing twice must not hide the outline");
    assert!(focused(&rt).is_some_and(|key| key.ends_with(&first)));
    rt.key(Key::Escape.into());
    settle(&mut rt);
    assert!(
        rt.state.outline,
        "Esc returns focus without closing the sidebar"
    );
    assert!(focused(&rt).is_some_and(|key| key.ends_with("input")));
    assert_eq!(rt.state.active_doc().unwrap().editor().focus, 4);
    assert_eq!(fs::read(path).unwrap(), bytes);
}

#[test]
fn outline_toolbar_is_direct_and_toggles_without_opening_more() {
    let f = Fixture::new();
    let path = f.file("headings.md", "# First anchor\n\n# Tail anchor");
    let mut rt = runtime(&[path]);
    assert!(
        rt.find("outline-direct").is_some(),
        "missing direct outline control"
    );
    rt.click("outline-direct");
    settle(&mut rt);
    assert!(rt.state.outline && !rt.state.menu);
    rt.click("outline-direct");
    settle(&mut rt);
    assert!(!rt.state.outline && !rt.state.menu);
}

#[test]
fn outline_shortcut_on_an_empty_workspace_does_not_fall_through_to_open() {
    let mut rt = runtime(&[]);
    rt.update(|s, _| s.close(0));
    settle(&mut rt);
    rt.key(cmd_o(true));
    settle(&mut rt);
    assert!(
        rt.file_dialog().is_none(),
        "outline shortcut must not open a native dialog"
    );
    assert!(!rt.state.outline);
}

#[test]
fn outline_altgr_and_open_modal_do_not_dispatch_another_command() {
    let f = Fixture::new();
    let path = f.file("headings.md", "# Heading");
    let mut rt = runtime(&[path]);
    let mut alt = cmd_o(true);
    alt.mods.alt = true;
    rt.key(alt);
    settle(&mut rt);
    assert!(rt.file_dialog().is_none() && !rt.state.outline);
    let mut logo_or_ctrl = cmd_o(true);
    logo_or_ctrl.mods.ctrl = true;
    logo_or_ctrl.mods.logo = true;
    rt.key(logo_or_ctrl);
    settle(&mut rt);
    assert!(rt.file_dialog().is_none() && !rt.state.outline);

    rt.update(|s, tx| crate::ui::settings::open(s, tx));
    settle(&mut rt);
    rt.key(cmd_o(true));
    settle(&mut rt);
    assert!(rt.state.settings.is_open() && !rt.state.outline);
    assert!(rt.file_dialog().is_none());
    rt.key(Key::Escape.into());
    settle(&mut rt);
    assert!(!rt.state.settings.is_open());

    rt.update(|s, _| s.pending_close = Some(crate::workspace::Close::Window));
    rt.key(cmd_o(true));
    settle(&mut rt);
    assert!(!rt.state.outline && rt.state.pending_close.is_some());
    assert!(rt.file_dialog().is_none());
    rt.key(Key::Escape.into());
    settle(&mut rt);
    rt.update(|s, tx| s.save(tx, true));
    settle(&mut rt);
    assert_eq!(rt.file_dialog().unwrap().0, FileDialogKind::Save);
    rt.key(cmd_o(true));
    settle(&mut rt);
    assert!(!rt.state.outline);
    assert_eq!(rt.file_dialog().unwrap().0, FileDialogKind::Save);
    rt.resolve_file_dialog(None).unwrap();
}

#[test]
fn outline_empty_message_outside_settings_is_keyboard_focusable() {
    let f = Fixture::new();
    let path = f.file("plain.md", "Just an ordinary paragraph.");
    let mut rt = runtime(&[path]);
    let id = rt.state.active_id().unwrap();
    rt.key(cmd_o(true));
    settle(&mut rt);
    assert!(rt.state.outline && rt.file_dialog().is_none());
    assert!(focused(&rt).is_some_and(|name| name.ends_with(&format!("outline-empty-{id}"))));
    rt.key(Key::Escape.into());
    settle(&mut rt);
    assert!(focused(&rt).is_some_and(|name| name.ends_with(&format!("scroll-{id}"))));
}

#[test]
fn arrow_navigation_and_enter_reveal_a_formatted_tail_in_a_virtual_outline() {
    let f = Fixture::new();
    let mut markdown = String::new();
    for i in 0..305 {
        markdown.push_str(&format!("# Chapter {i:03}\n\n"));
        markdown.push_str(&"Section text that keeps chunks far apart. ".repeat(6));
        markdown.push_str("\n\n");
    }
    let path = f.file("many-headings.md", &markdown);
    let mut rt = runtime(std::slice::from_ref(&path));
    let id = rt.state.active_id().unwrap();
    assert!(rt.state.active_doc().unwrap().preview_key().is_some());
    let end = format!("toc-{id}-304");
    assert!(
        rt.find(&end).is_none(),
        "tail row should initially be virtual"
    );
    rt.key(cmd_o(true));
    settle(&mut rt);
    assert!(focused(&rt).is_some_and(|key| key.ends_with(&format!("toc-{id}-0"))));
    rt.key(Key::Down.into());
    settle(&mut rt);
    assert!(focused(&rt).is_some_and(|key| key.ends_with(&format!("toc-{id}-1"))));
    rt.key(Key::End.into());
    settle(&mut rt);
    rt.frame(1.25);
    assert!(
        focused(&rt).is_some_and(|key| key.ends_with(&end)),
        "{:?}",
        focused(&rt)
    );
    rt.key(Key::Enter.into());
    settle(&mut rt);
    rt.frame(1.25);
    let nodes = rt.elements();
    let rect = |key: String| {
        nodes
            .iter()
            .find(|e| e.key.as_deref() == Some(key.as_str()))
            .expect(&key)
            .rect
    };
    let [_, top, _, height] = rect(format!("scroll-{id}"));
    let [_, y, _, _] = rect(format!("heading-{id}-304"));
    assert!(
        (top - 1. ..top + height).contains(&y),
        "tail heading Y={y}, viewport={top}..{}",
        top + height
    );
    assert_eq!(fs::read_to_string(path).unwrap(), markdown);
}

#[test]
fn narrow_light_and_dark_split_keep_outline_and_both_panes_reachable() {
    let f = Fixture::new();
    let path = f.file("narrow.md", "# First heading at minimum width");
    for dark in [false, true] {
        use crate::workspace::State;
        use nomder_core::window_geometry::MIN_SIZE;
        let mut rt = crate::app::build()
            .with_state(State::default())
            .headless_runtime(MIN_SIZE, rune::Env::new(false, 1.0));
        rt.update(|s, _| {
            s.open(std::slice::from_ref(&path));
            s.dark = dark;
        });
        rt.frame(0.);
        rt.click("mode-editor");
        settle(&mut rt);
        rt.click("outline-direct");
        settle(&mut rt);
        let id = rt.state.active_id().unwrap();
        assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Split);
        let nodes = rt.elements();
        let find = |key: &str| {
            nodes
                .iter()
                .find(|el| el.key.as_deref() == Some(key))
                .unwrap()
                .rect
        };
        for key in [
            "outline-direct",
            "more",
            "input",
            &format!("scroll-{id}"),
            &format!("toc-{id}-0"),
        ] {
            let [x, _, width, _] = find(key);
            assert!(
                x >= 0. && width > 0. && x + width <= MIN_SIZE.0 + 1.,
                "{key} at x={x}, width={width}"
            );
        }
    }
}

#[test]
fn literal_read_only_pages_disable_outline_without_opening_a_picker() {
    use std::io::Write;
    let f = Fixture::new();
    let path = f.file("literal.md", "");
    let mut out = fs::File::create(&path).unwrap();
    for _ in 0..257 {
        out.write_all(&[b'x'; 65_536]).unwrap();
    }
    drop(out);
    let mut rt = runtime(&[path]);
    assert!(rt.state.active_doc().unwrap().literal_page());
    rt.key(cmd_o(true));
    settle(&mut rt);
    assert!(rt.file_dialog().is_none() && !rt.state.outline);
    rt.click("outline-direct");
    settle(&mut rt);
    assert!(!rt.state.outline);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Preview);
}

/// Focus Outline row `index` with the keyboard and activate it with Enter.
fn outline_goto(rt: &mut rune::Runtime<crate::workspace::State>, id: u64, index: usize) {
    rt.key(cmd_o(true));
    settle(rt);
    rt.key(Key::Home.into());
    settle(rt);
    for _ in 0..index {
        rt.key(Key::Down.into());
        settle(rt);
    }
    assert!(focused(rt).is_some_and(|key| key.ends_with(&format!("toc-{id}-{index}"))), "{:?}", focused(rt));
    rt.key(Key::Enter.into());
    settle(rt);
    rt.frame(1.25);
}

fn pane_offsets(rt: &rune::Runtime<crate::workspace::State>, id: u64) -> [f64; 2] {
    [format!("scroll-{id}"), format!("editor-scroll-{id}")]
        .map(|key| rt.scroll_offset_f64(&key).unwrap_or_else(|| panic!("missing {key}")).1)
}

fn editor_heading_top(rt: &rune::Runtime<crate::workspace::State>, index: usize) -> f64 {
    let d = rt.state.active_doc().unwrap();
    let byte = d.outline[index].offset;
    let layout = d.scroll_sync.source.snapshot().expect("split source layout");
    f64::from(layout.y_for_byte(byte) + layout.pad_y())
}

fn long_document(newline: &str, paragraph: &str) -> String {
    let mut markdown = String::new();
    for i in 0..40 {
        markdown.push_str(&format!("# Section {i:02}{newline}{newline}"));
        for _ in 0..6 {
            markdown.push_str(paragraph);
            markdown.push_str(&format!("{newline}{newline}"));
        }
    }
    markdown
}

#[test]
fn split_outline_navigation_scrolls_the_editor_to_the_heading_source_line() {
    let cases = [
        ("ascii.md", long_document("\n", "Plain paragraph text between headings.")),
        (
            "cjk-crlf.md",
            long_document(
                "\r\n",
                &"这是一段很长的中文段落，用来让编辑器里的源码行自动换行，检验换行后的定位是否准确。".repeat(4),
            ),
        ),
    ];
    for (name, markdown) in cases {
        for click in [false, true] {
            let f = Fixture::new();
            let path = f.file(name, &markdown);
            let mut rt = runtime(std::slice::from_ref(&path));
            rt.click("mode-split");
            settle(&mut rt);
            rt.click("outline-direct");
            settle(&mut rt);
            let id = rt.state.active_id().unwrap();
            assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Split, "{name}");
            let before = pane_offsets(&rt, id);
            assert!(before[0] < 1. && before[1] < 1., "{name}: {before:?}");
            if click {
                // Row 3 is visible without scrolling the Outline list.
                rt.click(&format!("toc-{id}-3"));
                settle(&mut rt);
                rt.frame(1.25);
                outline_back_to_top_check(&rt, id, name);
            }
            outline_goto(&mut rt, id, 30);
            let after = pane_offsets(&rt, id);
            assert!(after[0] > 100., "{name}: preview did not jump: {after:?}");
            let want = editor_heading_top(&rt, 30);
            assert!(want > 100., "{name}: heading source should be below the top");
            assert!(
                (after[1] - want).abs() < 2.,
                "{name} click={click}: editor offset {}, expected heading line {want}",
                after[1]
            );
            assert!(rt.state.active_doc().unwrap().scroll_sync.outline_reveal.is_none());
            // Programmatic jumps must not echo between the panes afterwards.
            for _ in 0..30 {
                rt.frame(1.0 / 60.0);
            }
            let settled = pane_offsets(&rt, id);
            assert!((settled[0] - after[0]).abs() < 0.5 && (settled[1] - after[1]).abs() < 0.5, "{name}: {after:?} -> {settled:?}");

            // Jumping back to the first heading returns the editor to the top.
            outline_goto(&mut rt, id, 0);
            let top = pane_offsets(&rt, id);
            let want_top = editor_heading_top(&rt, 0);
            assert!(top[0] < 40. && (top[1] - want_top).abs() < 2., "{name}: {top:?}, heading line {want_top}");
            let d = rt.state.active_doc().unwrap();
            assert_eq!(d.editor().text, markdown, "{name}: source text changed");
            assert_eq!(fs::read_to_string(&path).unwrap(), markdown);
        }
    }
}

fn outline_back_to_top_check(rt: &rune::Runtime<crate::workspace::State>, id: u64, name: &str) {
    let after = pane_offsets(rt, id);
    let want = editor_heading_top(rt, 3);
    assert!(after[0] > 10., "{name}: preview did not move on click: {after:?}");
    assert!((after[1] - want).abs() < 2., "{name} click: editor offset {}, expected {want}", after[1]);
}

#[test]
fn split_outline_navigation_moves_the_editor_in_a_windowed_preview() {
    let f = Fixture::new();
    let mut markdown = String::new();
    for i in 0..305 {
        markdown.push_str(&format!("# Chapter {i:03}\n\n"));
        markdown.push_str(&"Section text that keeps chunks far apart. ".repeat(6));
        markdown.push_str("\n\n");
    }
    let path = f.file("many-headings-split.md", &markdown);
    let mut rt = runtime(std::slice::from_ref(&path));
    rt.click("mode-split");
    settle(&mut rt);
    rt.click("outline-direct");
    settle(&mut rt);
    let id = rt.state.active_id().unwrap();
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Split);
    assert!(rt.state.active_doc().unwrap().preview_key().is_some(), "expected windowed preview");
    outline_goto(&mut rt, id, 200);
    let after = pane_offsets(&rt, id);
    let want = editor_heading_top(&rt, 200);
    assert!(after[0] > 100., "windowed preview did not jump: {after:?}");
    assert!((after[1] - want).abs() < 2., "windowed split editor offset {}, expected {want}", after[1]);
    assert_eq!(rt.state.active_doc().unwrap().editor().text, markdown);
}

#[test]
fn preview_only_outline_navigation_leaves_the_editor_position_alone() {
    let f = Fixture::new();
    let markdown = long_document("\n", "Plain paragraph text between headings.");
    let path = f.file("preview-only.md", &markdown);
    let mut rt = runtime(std::slice::from_ref(&path));
    rt.click("mode-split");
    settle(&mut rt);
    let id = rt.state.active_id().unwrap();
    rt.click("outline-direct");
    settle(&mut rt);
    outline_goto(&mut rt, id, 30);
    let split = pane_offsets(&rt, id);
    assert!(split[1] > 100., "{split:?}");
    outline_goto(&mut rt, id, 10);
    let moved = pane_offsets(&rt, id);
    assert!(moved[1] > 1. && moved[1] < split[1], "{moved:?}");

    rt.click("mode-preview");
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Preview);
    if !rt.state.outline {
        rt.click("outline-direct");
        settle(&mut rt);
    }
    let preview_before = rt.scroll_offset_f64(&format!("scroll-{id}")).unwrap().1;
    outline_goto(&mut rt, id, 35);
    let preview_after = rt.scroll_offset_f64(&format!("scroll-{id}")).unwrap().1;
    assert!(preview_after > preview_before + 100., "preview {preview_before} -> {preview_after}");
    assert!(rt.state.active_doc().unwrap().scroll_sync.outline_reveal.is_none());

    rt.click("mode-split");
    settle(&mut rt);
    rt.frame(1.25);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Split);
    assert_eq!(rt.state.active_doc().unwrap().editor().text, markdown);
}

/// Vertical distance from the preview viewport's top edge to heading `index`,
/// or `None` when the heading is not mounted.
fn heading_rel_top(rt: &rune::Runtime<crate::workspace::State>, id: u64, index: usize) -> Option<f32> {
    let nodes = rt.elements();
    let rect = |key: String| {
        nodes
            .iter()
            .find(|e| e.key.as_deref() == Some(key.as_str()))
            .map(|e| e.rect)
    };
    let [_, top, _, _] = rect(format!("scroll-{id}"))?;
    rect(format!("heading-{id}-{index}")).map(|[_, y, _, _]| y - top)
}

fn preview_viewport_height(rt: &rune::Runtime<crate::workspace::State>, id: u64) -> f32 {
    rt.elements()
        .iter()
        .find(|e| e.key.as_deref() == Some(format!("scroll-{id}").as_str()))
        .expect("preview viewport")
        .rect[3]
}

fn settle_frames(rt: &mut rune::Runtime<crate::workspace::State>) {
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
}

fn assert_near_top(rt: &rune::Runtime<crate::workspace::State>, id: u64, index: usize, what: &str) {
    let rel = heading_rel_top(rt, id, index).unwrap_or_else(|| panic!("{what}: heading {index} not mounted"));
    let margin = crate::ui::preview::HEADING_TOP_MARGIN;
    assert!(
        (rel - margin).abs() < 2.,
        "{what}: heading {index} is {rel} pt below the preview top, expected {margin}"
    );
}

fn preview_with_outline(path: &std::path::Path) -> (rune::Runtime<crate::workspace::State>, u64) {
    let mut rt = runtime(std::slice::from_ref(&path.to_path_buf()));
    rt.click("mode-preview");
    settle(&mut rt);
    if !rt.state.outline {
        rt.click("outline-direct");
        settle(&mut rt);
    }
    let id = rt.state.active_id().unwrap();
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Preview);
    (rt, id)
}

#[test]
fn outline_jumps_place_the_heading_near_the_preview_top() {
    let f = Fixture::new();
    let markdown = long_document("\n", "Plain paragraph text between headings.");
    let path = f.file("top-align.md", &markdown);
    let (mut rt, id) = preview_with_outline(&path);
    assert!(rt.state.active_doc().unwrap().preview_key().is_none(), "expected ordinary preview");
    let height = preview_viewport_height(&rt, id);

    // Down to a heading far below the viewport.
    outline_goto(&mut rt, id, 25);
    assert_near_top(&rt, id, 25, "downward jump");
    let down = rt.scroll_offset_f64(&format!("scroll-{id}")).unwrap().1;

    // Up to a heading above the viewport.
    outline_goto(&mut rt, id, 8);
    assert_near_top(&rt, id, 8, "upward jump");

    // A heading already visible in the middle of the viewport moves to the top margin.
    let visible = (9..25)
        .find(|&i| heading_rel_top(&rt, id, i).is_some_and(|rel| rel > height * 0.3 && rel < height * 0.9))
        .expect("a heading visible mid-viewport");
    rt.click(&format!("toc-{id}-{visible}"));
    settle(&mut rt);
    rt.frame(1.25);
    assert_near_top(&rt, id, visible, "mid-viewport jump");

    // Back to the first heading, which sits below the content's top padding and so
    // also lands at the top margin.
    outline_goto(&mut rt, id, 0);
    assert_near_top(&rt, id, 0, "first heading");

    // The last heading cannot reach the top; the view clamps at the end and keeps it visible.
    outline_goto(&mut rt, id, 39);
    let rel = heading_rel_top(&rt, id, 39).expect("last heading mounted");
    assert!(rel >= -1. && rel < height, "last heading rel {rel}, height {height}");
    assert!(down > 100.);
    settle_frames(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().editor().text, markdown);
}

#[test]
fn outline_jumps_place_the_heading_near_the_top_of_a_windowed_preview() {
    let f = Fixture::new();
    let mut markdown = String::new();
    for i in 0..305 {
        markdown.push_str(&format!("# Chapter {i:03}\n\n"));
        markdown.push_str(&"Section text that keeps chunks far apart. ".repeat(6));
        markdown.push_str("\n\n");
    }
    let path = f.file("top-align-windowed.md", &markdown);
    let (mut rt, id) = preview_with_outline(&path);
    assert!(rt.state.active_doc().unwrap().preview_key().is_some(), "expected windowed preview");
    outline_goto(&mut rt, id, 200);
    assert_near_top(&rt, id, 200, "windowed downward jump");
    outline_goto(&mut rt, id, 150);
    assert_near_top(&rt, id, 150, "windowed upward jump");
    outline_goto(&mut rt, id, 304);
    let height = preview_viewport_height(&rt, id);
    let rel = heading_rel_top(&rt, id, 304).expect("tail heading mounted");
    assert!(rel >= -1. && rel < height, "tail heading rel {rel}, height {height}");
}

#[test]
fn split_outline_jumps_top_align_both_preview_and_editor() {
    let f = Fixture::new();
    let markdown = long_document("\n", "Plain paragraph text between headings.");
    let path = f.file("top-align-split.md", &markdown);
    let mut rt = runtime(std::slice::from_ref(&path));
    rt.click("mode-split");
    settle(&mut rt);
    rt.click("outline-direct");
    settle(&mut rt);
    let id = rt.state.active_id().unwrap();
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Split);
    for index in [30, 12, 31] {
        outline_goto(&mut rt, id, index);
        assert_near_top(&rt, id, index, "split preview");
        let after = pane_offsets(&rt, id);
        let want = editor_heading_top(&rt, index);
        assert!((after[1] - want).abs() < 2., "split editor offset {}, expected {want}", after[1]);
        settle_frames(&mut rt);
        let settled = pane_offsets(&rt, id);
        assert!(
            (settled[0] - after[0]).abs() < 0.5 && (settled[1] - after[1]).abs() < 0.5,
            "panes moved after settling: {after:?} -> {settled:?}"
        );
        assert_near_top(&rt, id, index, "split preview after settling");
    }
    assert_eq!(rt.state.active_doc().unwrap().editor().text, markdown);
}

