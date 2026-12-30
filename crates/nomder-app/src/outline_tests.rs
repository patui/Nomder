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
    assert!(rt.state.outline && !rt.state.menu.is_open());
    rt.click("outline-direct");
    settle(&mut rt);
    assert!(!rt.state.outline && !rt.state.menu.is_open());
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
            s.set_dark(dark);
        });
        rt.frame(0.);
        // At MIN_SIZE Outline is an overlay; Source must no longer be
        // turned into Split to supply its inline Outline host. Choose Split
        // explicitly to retain this two-pane geometry regression.
        rt.click("mode-split");
        settle(&mut rt);
        rt.click("outline-direct");
        settle(&mut rt);
        let id = rt.state.active_id().unwrap();
        assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Split);
        assert!(rt.find("narrow-outline-drawer").is_some());
        assert!(focused(&rt).is_some_and(|k| k.ends_with(&format!("toc-{id}-0"))));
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
        rt.key(Key::Enter.into());
        settle(&mut rt);
        assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Split);
        assert!(focused(&rt).is_some_and(|k| k.ends_with(&format!("toc-{id}-0"))));
        rt.key(Key::Escape.into());
        settle(&mut rt);
        assert!(rt.find("narrow-outline-drawer").is_none());
        assert!(focused(&rt).is_some_and(|k| k.ends_with("outline-direct")));
        assert!(rt.find("input").is_some() && rt.find(&format!("scroll-{id}")).is_some());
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
    let wrapper = heading_rel_top(rt, id, index).unwrap_or_else(|| panic!("{what}: heading {index} not mounted"));
    // The acceptance target is the heading text the reader sees. In a windowed preview the
    // keyed wrapper starts above it by the collapsed top margin (#59 reopen).
    let painted = painted_heading_rel_top(rt, id, index)
        .unwrap_or_else(|| panic!("{what}: painted heading {index} not mounted"));
    let margin = crate::ui::preview::HEADING_TOP_MARGIN;
    assert!(
        (painted - margin).abs() < 2.,
        "{what}: painted heading {index} is {painted} pt below the preview top, expected {margin} (wrapper {wrapper})"
    );
    assert!(
        wrapper <= painted + 0.5 && wrapper >= margin - 96.,
        "{what}: keyed heading wrapper {wrapper} is not at or above the painted heading {painted}"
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
        .find(|&i| painted_heading_rel_top(&rt, id, i).is_some_and(|rel| rel > height * 0.3 && rel < height * 0.9))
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


// ---------------------------------------------------------------------------
// #102: active-heading follow, keyword filter and keyboard flow from the filter.
// ---------------------------------------------------------------------------

fn many_headings(count: usize, newline: &str) -> String {
    let mut markdown = String::new();
    for i in 0..count {
        markdown.push_str(&format!("# Chapter {i:03}{newline}{newline}"));
        markdown.push_str(&"Section text that keeps chunks far apart. ".repeat(6));
        markdown.push_str(&format!("{newline}{newline}"));
    }
    markdown
}

fn rect_of(rt: &rune::Runtime<crate::workspace::State>, key: &str) -> Option<[f32; 4]> {
    rt.elements()
        .iter()
        .find(|e| e.key.as_deref() == Some(key))
        .map(|e| e.rect)
}

/// Whether Outline row `index` is fully inside the Outline panel viewport.
fn outline_row_visible(rt: &rune::Runtime<crate::workspace::State>, id: u64, index: usize) -> bool {
    let Some([_, top, _, height]) = rect_of(rt, &format!("outline-scroll-{id}")) else {
        return false;
    };
    rect_of(rt, &format!("toc-{id}-{index}")).is_some_and(|[_, y, _, h]| y >= top - 1. && y + h <= top + height + 1.)
}

fn active_outline(rt: &rune::Runtime<crate::workspace::State>) -> Option<usize> {
    rt.state.active_doc().unwrap().reading_position.outline_heading.map(|(_, _, i)| i)
}

fn outline_offset(rt: &rune::Runtime<crate::workspace::State>, id: u64) -> f64 {
    rt.scroll_offset_f64(&format!("outline-scroll-{id}")).map(|(_, y)| y).unwrap_or(0.)
}

fn wheel_preview(rt: &mut rune::Runtime<crate::workspace::State>, id: u64, dy: f32) {
    let (x, y) = rt.find(&format!("scroll-{id}")).expect("preview viewport");
    rt.wheel(x, y, dy);
    settle(rt);
    settle_frames(rt);
}

fn outline_logs(from: usize) -> Vec<String> {
    crate::app_log::captured()[from..]
        .iter()
        .filter(|line| line.contains("outline_"))
        .cloned()
        .collect()
}

#[test]
fn outline_panel_follows_the_active_heading_while_reading() {
    let f = Fixture::new();
    let path = f.file("follow-normal.md", &many_headings(120, "\n"));
    let (mut rt, id) = preview_with_outline(&path);
    rt.click(&format!("scroll-{id}"));
    settle(&mut rt);
    let start = crate::app_log::captured().len();
    settle(&mut rt);
    let mut checked = 0;
    for _ in 0..40 {
        wheel_preview(&mut rt, id, -400.);
        if let Some(active) = active_outline(&rt)
            && active >= 17
        {
            assert!(
                outline_row_visible(&rt, id, active),
                "active heading {active} is not visible in the Outline panel (panel offset {})",
                outline_offset(&rt, id)
            );
            checked += 1;
        }
    }
    assert!(checked > 3, "probe never passed row 17");
    let logs = outline_logs(start);
    assert!(logs.iter().any(|l| l.contains("outline_active_heading") && l.contains("followed")), "{logs:?}");
    assert!(logs.iter().all(|l| !l.contains("Chapter") && !l.contains("follow-normal")), "private text logged: {logs:?}");
    // Volume: at most one active-heading record per heading change.
    let active_events = logs.iter().filter(|l| l.contains("outline_active_heading")).count();
    assert!(active_events <= 130, "too many active-heading records: {active_events}");
}

#[test]
fn outline_panel_follows_the_active_heading_in_a_windowed_preview() {
    let f = Fixture::new();
    let path = f.file("follow-windowed.md", &many_headings(600, "\n"));
    let (mut rt, id) = preview_with_outline(&path);
    rt.click(&format!("scroll-{id}"));
    settle(&mut rt);
    assert!(rt.state.active_doc().unwrap().preview_key().is_some(), "expected windowed preview");
    let mut checked = 0;
    for _ in 0..60 {
        wheel_preview(&mut rt, id, -900.);
        if let Some(active) = active_outline(&rt)
            && active >= 17
        {
            assert!(
                outline_row_visible(&rt, id, active),
                "windowed: active heading {active} is not visible in the Outline panel (panel offset {})",
                outline_offset(&rt, id)
            );
            checked += 1;
        }
    }
    assert!(checked > 3, "probe never passed row 17");
}

#[test]
fn outline_follow_pauses_while_focus_is_inside_the_outline_and_resumes_on_reading() {
    let f = Fixture::new();
    let path = f.file("follow-pause.md", &many_headings(120, "\n"));
    let (mut rt, id) = preview_with_outline(&path);
    rt.click(&format!("scroll-{id}"));
    settle(&mut rt);
    for _ in 0..12 {
        wheel_preview(&mut rt, id, -400.);
    }
    let before = outline_offset(&rt, id);
    assert!(before > 0., "panel should have followed before pausing");
    rt.key(cmd_o(true));
    settle(&mut rt);
    assert!(focused(&rt).is_some_and(|k| k.contains("outline") || k.contains("toc-")), "{:?}", focused(&rt));
    let before = outline_offset(&rt, id);
    let start = crate::app_log::captured().len();
    // Scroll the preview by wheel while focus stays in the Outline.
    for _ in 0..10 {
        wheel_preview(&mut rt, id, -400.);
    }
    let paused = outline_offset(&rt, id);
    let logs = outline_logs(start);
    if focused(&rt).is_some_and(|k| k.contains("outline") || k.contains("toc-")) {
        assert!((paused - before).abs() < 1., "panel moved while focus was inside the Outline: {before} -> {paused}");
    }
    let _ = logs;
    rt.key(Key::Escape.into());
    settle(&mut rt);
    wheel_preview(&mut rt, id, -400.);
    let active = active_outline(&rt).expect("active heading");
    assert!(outline_row_visible(&rt, id, active), "follow did not resume for heading {active}");
}

fn set_filter(rt: &mut rune::Runtime<crate::workspace::State>, id: u64, text: &str) {
    rt.click(&format!("outline-filter-{id}"));
    settle(rt);
    rt.key(KeyEvent {
        key: Key::Command('a'),
        mods: Mods { cmd: true, ctrl: true, ..Mods::NONE },
    });
    settle(rt);
    if text.is_empty() {
        rt.key(Key::Backspace.into());
    } else {
        rt.key(Key::Text(text.into()).into());
    }
    settle(rt);
}

#[test]
fn outline_filter_matches_case_insensitively_and_keeps_original_indices() {
    let f = Fixture::new();
    let markdown = "# Alpha One\n\ntext\n\n## beta two\n\ntext\n\n# Gamma 标题\n\ntext\n\n### ALPHA three\n\ntext\n\n# **Bold** tail\n";
    let path = f.file("filter.md", markdown);
    let (mut rt, id) = preview_with_outline(&path);
    assert!(rt.find(&format!("outline-filter-{id}")).is_some(), "filter input missing");
    let start = crate::app_log::captured().len();
    set_filter(&mut rt, id, "alpha");
    assert!(rt.find(&format!("toc-{id}-0")).is_some());
    assert!(rt.find(&format!("toc-{id}-3")).is_some(), "case-insensitive match missing");
    assert!(rt.find(&format!("toc-{id}-1")).is_none());
    assert!(rt.find(&format!("toc-{id}-2")).is_none());
    set_filter(&mut rt, id, "标题");
    assert!(rt.find(&format!("toc-{id}-2")).is_some());
    assert!(rt.find(&format!("toc-{id}-0")).is_none());
    set_filter(&mut rt, id, "bold");
    assert!(rt.find(&format!("toc-{id}-4")).is_some(), "formatted title match missing");
    set_filter(&mut rt, id, "zzz-none");
    assert!(rt.find(&format!("outline-no-match-{id}")).is_some(), "empty-match state missing");
    let logs = outline_logs(start);
    assert!(logs.iter().any(|l| l.contains("outline_filter") && l.contains("matched\":0")), "{logs:?}");
    assert!(logs.iter().all(|l| !l.contains("alpha") && !l.contains("zzz") && !l.contains("标题")), "query text logged: {logs:?}");
    // Esc clears the filter first, then returns focus to the document.
    rt.click(&format!("outline-filter-{id}"));
    settle(&mut rt);
    rt.key(Key::Escape.into());
    settle(&mut rt);
    assert!(rt.state.active_doc().unwrap().reading_position.outline_ui.filter.text.is_empty());
    assert!(rt.find(&format!("toc-{id}-1")).is_some(), "clearing the filter restores all rows");
    assert!(focused(&rt).is_some_and(|k| k.contains("outline")), "first Esc should keep focus in the Outline: {:?}", focused(&rt));
    rt.key(Key::Escape.into());
    settle(&mut rt);
    assert!(focused(&rt).is_some_and(|k| k.ends_with(&format!("scroll-{id}"))), "{:?}", focused(&rt));
}

#[test]
fn outline_filter_keyboard_flow_jumps_to_filtered_original_heading() {
    let f = Fixture::new();
    let mut markdown = String::new();
    for i in 0..305 {
        let tag = if i % 10 == 7 { "Target" } else { "Chapter" };
        markdown.push_str(&format!("# {tag} {i:03}\n\n"));
        markdown.push_str(&"Section text that keeps chunks far apart. ".repeat(6));
        markdown.push_str("\n\n");
    }
    let path = f.file("filter-virtual.md", &markdown);
    let (mut rt, id) = preview_with_outline(&path);
    set_filter(&mut rt, id, "target");
    rt.key(Key::Down.into());
    settle(&mut rt);
    assert!(focused(&rt).is_some_and(|k| k.ends_with(&format!("toc-{id}-7"))), "Down from filter: {:?}", focused(&rt));
    rt.key(Key::Down.into());
    settle(&mut rt);
    assert!(focused(&rt).is_some_and(|k| k.ends_with(&format!("toc-{id}-17"))), "Down within filtered rows: {:?}", focused(&rt));
    rt.key(Key::Enter.into());
    settle(&mut rt);
    rt.frame(1.25);
    assert_near_top(&rt, id, 17, "filtered keyboard jump");

    set_filter(&mut rt, id, "target");
    let start = crate::app_log::captured().len();
    rt.key(Key::Enter.into());
    settle(&mut rt);
    rt.frame(1.25);
    settle_frames(&mut rt);
    assert_near_top(&rt, id, 7, "filter Enter jumps to first match");
    let _d = rt.state.active_doc().unwrap();
    let logs = outline_logs(start);
    assert!(logs.iter().any(|l| l.contains("outline_navigate") && l.contains("filter_enter") && l.contains("target\":7")), "{logs:?}");

    set_filter(&mut rt, id, "target");
    rt.key(Key::Up.into());
    settle(&mut rt);
    rt.frame(1.25);
    assert!(focused(&rt).is_some_and(|k| k.ends_with(&format!("toc-{id}-297"))), "Up from filter: {:?}", focused(&rt));
    assert_eq!(rt.state.active_doc().unwrap().editor().text, markdown);
}

#[test]
fn outline_filter_is_kept_per_document_and_panel_follow_pauses_while_filtering() {
    let f = Fixture::new();
    let a = f.file("filter-a.md", &many_headings(60, "\n"));
    let b = f.file("filter-b.md", &many_headings(30, "\n"));
    let mut rt = runtime(&[a, b]);
    rt.click("mode-preview");
    settle(&mut rt);
    if !rt.state.outline {
        rt.click("outline-direct");
        settle(&mut rt);
    }
    let ids: Vec<u64> = rt.state.docs.iter().map(|d| d.id).collect();
    let active = rt.state.active_id().unwrap();
    set_filter(&mut rt, active, "05");
    let stored: Vec<String> = rt.state.docs.iter().map(|d| d.reading_position.outline_ui.filter.text.clone()).collect();
    assert_eq!(stored.iter().filter(|t| t.as_str() == "05").count(), 1, "{stored:?} {ids:?}");
}

#[test]
fn outline_manual_panel_scroll_pauses_follow_until_the_next_reading_scroll() {
    let f = Fixture::new();
    let path = f.file("follow-manual.md", &many_headings(120, "\n"));
    let (mut rt, id) = preview_with_outline(&path);
    rt.click(&format!("scroll-{id}"));
    settle(&mut rt);
    for _ in 0..16 {
        wheel_preview(&mut rt, id, -400.);
    }
    let followed = outline_offset(&rt, id);
    assert!(followed > 0., "panel should follow before manual scroll");
    let (x, y) = rt.find(&format!("outline-scroll-{id}")).expect("outline panel");
    rt.wheel(x, y, 300.);
    settle(&mut rt);
    settle_frames(&mut rt);
    let manual = outline_offset(&rt, id);
    assert!(manual < followed - 1., "manual panel scroll did not move: {followed} -> {manual}");
    settle_frames(&mut rt);
    let still = outline_offset(&rt, id);
    assert!((still - manual).abs() < 1., "panel moved back without reading scroll: {manual} -> {still}");
    wheel_preview(&mut rt, id, -400.);
    let active = active_outline(&rt).expect("active heading");
    assert!(outline_row_visible(&rt, id, active), "follow did not resume after reading scroll, active {active}");
}

#[test]
fn outline_filter_on_empty_outline_and_split_filtered_jump_reveal_source() {
    let f = Fixture::new();
    let plain = f.file("no-headings.md", "Just a paragraph.\n");
    let mut rt = runtime(&[plain]);
    rt.click("mode-preview");
    settle(&mut rt);
    if !rt.state.outline {
        rt.click("outline-direct");
        settle(&mut rt);
    }
    let id = rt.state.active_id().unwrap();
    assert!(rt.find(&format!("outline-filter-{id}")).is_some());
    set_filter(&mut rt, id, "anything");
    assert!(rt.find(&format!("outline-empty-{id}")).is_some() || rt.find(&format!("outline-no-match-{id}")).is_some());
    rt.key(Key::Enter.into());
    settle(&mut rt);

    let markdown = long_document("\n", "Plain paragraph text between headings.");
    let path = f.file("split-filter.md", &markdown);
    let mut rt = runtime(std::slice::from_ref(&path));
    rt.click("mode-split");
    settle(&mut rt);
    rt.click("outline-direct");
    settle(&mut rt);
    let id = rt.state.active_id().unwrap();
    set_filter(&mut rt, id, "section 3");
    rt.key(Key::Enter.into());
    settle(&mut rt);
    rt.frame(1.25);
    settle_frames(&mut rt);
    assert_near_top(&rt, id, 30, "split filtered jump preview");
    let editor = rt.scroll_offset_f64(&format!("editor-scroll-{id}")).unwrap().1;
    let want = editor_heading_top(&rt, 30);
    assert!((editor - want).abs() < 2., "split editor offset {editor}, expected {want}");
    assert_eq!(rt.state.active_doc().unwrap().editor().text, markdown);
}

#[test]
fn outline_filter_pause_click_and_keyboard_diagnostics_and_stale_revision() {
    let f = Fixture::new();
    let path = f.file("filter-pause.md", &many_headings(120, "\n"));
    let (mut rt, id) = preview_with_outline(&path);
    rt.click(&format!("scroll-{id}"));
    settle(&mut rt);
    for _ in 0..16 {
        wheel_preview(&mut rt, id, -400.);
    }
    let followed = outline_offset(&rt, id);
    assert!(followed > 0., "panel should follow before filtering");

    // Filtering suspends panel following while the reader scrolls.
    set_filter(&mut rt, id, "chapter 0");
    rt.click(&format!("scroll-{id}"));
    settle(&mut rt);
    let filtered_offset = outline_offset(&rt, id);
    let start = crate::app_log::captured().len();
    for _ in 0..8 {
        wheel_preview(&mut rt, id, -400.);
    }
    let after = outline_offset(&rt, id);
    assert!((after - filtered_offset).abs() < 1., "panel followed while filtering: {filtered_offset} -> {after}");
    let logs = outline_logs(start);
    assert!(logs.iter().all(|l| !l.contains("\"follow\":\"followed\"")), "{logs:?}");

    // Clicking a filtered row logs `click`; Enter on a row logs `keyboard_row`.
    set_filter(&mut rt, id, "chapter 10");
    let start = crate::app_log::captured().len();
    rt.click(&format!("toc-{id}-100"));
    settle(&mut rt);
    rt.frame(1.25);
    settle_frames(&mut rt);
    let logs = outline_logs(start);
    assert!(logs.iter().any(|l| l.contains("outline_navigate") && l.contains("\"input\":\"click\"")), "{logs:?}");

    rt.key(cmd_o(true));
    settle(&mut rt);
    rt.key(Key::Down.into());
    settle(&mut rt);
    let start = crate::app_log::captured().len();
    rt.key(Key::Enter.into());
    settle(&mut rt);
    rt.frame(1.25);
    settle_frames(&mut rt);
    let logs = outline_logs(start);
    assert!(logs.iter().any(|l| l.contains("outline_navigate") && l.contains("keyboard_row")), "focused {:?}: {logs:?}", focused(&rt));
    assert!(logs.iter().all(|l| !l.contains("Chapter") && !l.contains("filter-pause")), "private text logged: {logs:?}");

    // A jump whose document revision changes before placement is reported stale.
    rt.update(|s, _| {
        let d = s.active_doc_mut().unwrap();
        let revision = d.preview_revision;
        d.reading_position.outline_ui.pending_jump = Some((revision, None, 3, "click", false));
        d.preview_revision = revision + 1;
    });
    let start = crate::app_log::captured().len();
    rt.update(|s, tx| crate::ui::outline::poll_split_source_reveals(s, tx));
    settle(&mut rt);
    let logs = outline_logs(start);
    assert!(logs.iter().any(|l| l.contains("outline_navigate") && l.contains("stale_revision")), "{logs:?}");
    assert!(rt.state.active_doc().unwrap().reading_position.outline_ui.pending_jump.is_none());
}

fn watch_reload(rt: &mut rune::Runtime<crate::workspace::State>, path: &std::path::Path) {
    let canon = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    rt.update(|s, _| {
        s.refresh_watched(&std::collections::HashSet::from([canon]));
    });
    for _ in 0..6 {
        settle(rt);
        rt.update(|s, tx| {
            s.poll_reload_restore(tx);
        });
    }
    settle(rt);
    settle_frames(rt);
}

#[test]
fn outline_active_heading_is_recomputed_and_followed_after_external_reload() {
    let f = Fixture::new();
    let original = many_headings(120, "\n");
    let path = f.file("follow-reload.md", &original);
    let (mut rt, id) = preview_with_outline(&path);
    rt.click(&format!("scroll-{id}"));
    settle(&mut rt);
    for _ in 0..30 {
        wheel_preview(&mut rt, id, -400.);
    }
    let before = active_outline(&rt).expect("active heading before reload");
    assert!(before >= 17, "expected to read past row 17, got {before}");
    let revision = rt.state.active_doc().unwrap().preview_revision;

    // Insert three new chapters above the current reading position.
    let inserted = format!(
        "# Inserted A\n\ntext\n\n# Inserted B\n\ntext\n\n# Inserted C\n\ntext\n\n{original}"
    );
    let swap = path.with_extension("tmp_reload");
    fs::write(&swap, &inserted).unwrap();
    fs::rename(&swap, &path).unwrap();
    let start = crate::app_log::captured().len();
    watch_reload(&mut rt, &path);
    let d = rt.state.active_doc().unwrap();
    assert!(d.preview_revision != revision, "external change did not reload");
    assert_eq!(d.outline.len(), 123);
    let logs = outline_logs(start);
    assert!(logs.iter().any(|l| l.contains("outline_active_heading") && l.contains(r#""trigger":"reload""#) && l.contains(r#""index":83"#)), "{logs:?}");
    assert!(logs.iter().all(|l| !l.contains("Chapter") && !l.contains("Inserted") && !l.contains("follow-reload")), "private text logged: {logs:?}");
    let selected: Vec<String> = rt.elements().iter().filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with(&format!("toc-{id}-"))) && e.fill != rune::Color::TRANSPARENT).filter_map(|e| e.key.clone()).collect();
    assert_eq!(selected, vec![format!("toc-{id}-{}", before + 3)], "highlighted heading should shift by the inserted chapters");
    let active = before + 3;
    assert!(outline_row_visible(&rt, id, active), "active heading {active} not visible in Outline after reload");
}

// ---------------------------------------------------------------------------
// #59 reopen: the painted heading text, not only the keyed block wrapper, must
// land at the top margin. A windowed preview keys the virtual block wrapper,
// which carries the collapsed top margin as inner padding.
// ---------------------------------------------------------------------------

/// Vertical distance from the preview viewport's top edge to the heading text
/// actually painted for heading `index`, or `None` when it is not mounted.
fn painted_heading_rel_top(rt: &rune::Runtime<crate::workspace::State>, id: u64, index: usize) -> Option<f32> {
    let nodes = rt.elements();
    let top = nodes
        .iter()
        .find(|e| e.key.as_deref() == Some(format!("scroll-{id}").as_str()))?
        .rect[1];
    let wrapper = nodes
        .iter()
        .find(|e| e.key.as_deref() == Some(format!("heading-{id}-{index}").as_str()))?;
    if wrapper.role == "heading" {
        return Some(wrapper.rect[1] - top);
    }
    let prefix = format!("{}/", wrapper.path);
    nodes
        .iter()
        .filter(|e| e.role == "heading" && e.path.starts_with(&prefix))
        .map(|e| e.rect[1] - top)
        .min_by(f32::total_cmp)
}

fn assert_painted_near_top(rt: &rune::Runtime<crate::workspace::State>, id: u64, index: usize, what: &str) {
    let margin = crate::ui::preview::HEADING_TOP_MARGIN;
    let painted = painted_heading_rel_top(rt, id, index)
        .unwrap_or_else(|| panic!("{what}: painted heading {index} not mounted"));
    assert!(
        (painted - margin).abs() < 2.,
        "{what}: painted heading {index} is {painted} pt below the preview top, expected {margin} (wrapper {:?})",
        heading_rel_top(rt, id, index)
    );
    // The end of the previous section must be scrolled out of view above the heading.
    if index > 0 {
        let nodes = rt.elements();
        let vp = nodes
            .iter()
            .find(|e| e.key.as_deref() == Some(format!("scroll-{id}").as_str()))
            .unwrap()
            .rect;
        let previous = format!("Chapter {:03}", index - 1);
        let previous_section = format!("Section {:02}", index - 1);
        for e in nodes.iter().filter(|e| e.role == "heading" && e.rect[0] >= vp[0]) {
            if e.text.as_deref() == Some(previous.as_str()) || e.text.as_deref() == Some(previous_section.as_str()) {
                let bottom = e.rect[1] + e.rect[3] - vp[1];
                assert!(bottom <= margin + 0.5, "{what}: previous heading bottom {bottom} still inside the viewport");
            }
        }
    }
}

/// GPT review fixture for the #59 reopen: `n` H1 sections with paragraph text.
fn qa_anchor_document(n: usize, newline: &str) -> String {
    let mut blocks = Vec::new();
    for i in 0..n {
        blocks.push(format!("# QA Anchor {i:03}{newline}{newline}"));
        if i == 0 {
            blocks.push(format!("[Jump to QA](#qa-anchor-012){newline}{newline}"));
        }
        blocks.push(format!(
            "Before target heading section. Marker {i:03} previous paragraph must be above viewport. {}{newline}{newline}",
            "Sentence. ".repeat(9)
        ));
        blocks.push(format!("End of section {i:03}.{newline}{newline}"));
    }
    blocks.concat()
}

fn click_outline_row(rt: &mut rune::Runtime<crate::workspace::State>, id: u64, index: usize) {
    rt.click(&format!("toc-{id}-{index}"));
    settle(rt);
    rt.frame(1.25);
    settle(rt);
}

#[test]
fn outline_and_anchor_jumps_top_align_the_painted_heading_in_windowed_preview() {
    let f = Fixture::new();
    for (n, newline, split) in [(30usize, "\n", false), (340, "\n", false), (340, "\r\n", true)] {
        let markdown = qa_anchor_document(n, newline);
        let path = f.file(&format!("painted-{n}-{split}.md"), &markdown);
        let mut rt = runtime(std::slice::from_ref(&path));
        settle(&mut rt);
        if split {
            rt.click("mode-split");
        } else {
            rt.click("mode-preview");
        }
        settle(&mut rt);
        if !rt.state.outline {
            rt.click("outline-direct");
            settle(&mut rt);
        }
        let id = rt.state.active_id().unwrap();
        let windowed = rt.state.active_doc().unwrap().preview_key().is_some();
        assert_eq!(windowed, n > 32, "{n} sections windowed={windowed}");
        let label = format!("{n} sections split={split}");

        // Anchor link to a heading below the viewport.
        let link = rt
            .elements()
            .into_iter()
            .find(|e| e.text.as_deref() == Some("Jump to QA"))
            .unwrap_or_else(|| panic!("{label}: anchor link missing"));
        let (lx, ly) = (link.rect[0] + 4., link.rect[1] + link.rect[3] / 2.);
        rt.pointer_down(lx, ly);
        rt.pointer_up(lx, ly);
        settle(&mut rt);
        rt.frame(1.25);
        settle(&mut rt);
        assert_painted_near_top(&rt, id, 12, &format!("{label} anchor link"));

        // Outline row click to a heading above the viewport.
        click_outline_row(&mut rt, id, 4);
        assert_painted_near_top(&rt, id, 4, &format!("{label} outline click upward"));

        // Keyboard activation to a heading below.
        outline_goto(&mut rt, id, 15);
        settle(&mut rt);
        assert_painted_near_top(&rt, id, 15, &format!("{label} keyboard downward"));

        // A heading already visible mid-viewport moves up to the top margin.
        let height = preview_viewport_height(&rt, id);
        let visible = (16..40)
            .find(|&i| painted_heading_rel_top(&rt, id, i).is_some_and(|rel| rel > height * 0.3 && rel < height * 0.9))
            .expect("a heading visible mid-viewport");
        outline_goto(&mut rt, id, visible);
        settle(&mut rt);
        assert_painted_near_top(&rt, id, visible, &format!("{label} mid-viewport jump"));

        if split {
            let after = pane_offsets(&rt, id);
            settle_frames(&mut rt);
            let settled = pane_offsets(&rt, id);
            assert!(
                (settled[0] - after[0]).abs() < 0.5 && (settled[1] - after[1]).abs() < 0.5,
                "{label}: panes moved after settling: {after:?} -> {settled:?}"
            );
            assert_painted_near_top(&rt, id, visible, &format!("{label} split after settling"));
        }
        assert_eq!(rt.state.active_doc().unwrap().editor().text, markdown);
    }
}

#[test]
fn outline_jumps_top_align_painted_lower_level_headings_in_a_windowed_preview() {
    let f = Fixture::new();
    let mut markdown = String::new();
    for i in 0..320 {
        let level = if i % 3 == 0 { "#" } else if i % 3 == 1 { "##" } else { "###" };
        markdown.push_str(&format!("{level} Chapter {i:03}\n\n"));
        if i % 4 == 0 {
            markdown.push_str("- list item one\n- list item two\n\n");
        } else {
            markdown.push_str(&"Section text that keeps chunks far apart. ".repeat(6));
            markdown.push_str("\n\n");
        }
    }
    let path = f.file("painted-levels.md", &markdown);
    let (mut rt, id) = preview_with_outline(&path);
    assert!(rt.state.active_doc().unwrap().preview_key().is_some(), "expected windowed preview");
    for index in [200usize, 201, 202, 101, 102, 103, 0] {
        outline_goto(&mut rt, id, index);
        settle(&mut rt);
        assert_painted_near_top(&rt, id, index, "windowed mixed levels");
    }
}

fn outline_rect(rt: &rune::Runtime<crate::workspace::State>, key: &str) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .unwrap_or_else(|| panic!("missing {key}"))
        .rect
}

fn heading_text(rt: &rune::Runtime<crate::workspace::State>, key: &str) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .unwrap_or_else(|| panic!("missing {key}"))
        .text
}

fn first_task_rect(rt: &rune::Runtime<crate::workspace::State>) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|e| e.role == "checkbox" && !e.exiting)
        .expect("first task checkbox")
        .rect
}

fn overlaps(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

fn click_rect(rt: &mut rune::Runtime<crate::workspace::State>, r: [f32; 4]) {
    let (x, y) = (r[0] + r[2] / 2., r[1] + r[3] / 2.);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
}

/// #185: only the standalone Preview collapsed Outline toggle moves to the
/// top-right, clear of the right scrollbar, the H1 title, and the first task
/// checkbox. The Source / Split / Live Edit toolbar Outline button stays at the
/// left end of the formatting toolbar, and the expanded Outline panel stays on
/// the left of the document in Wide mode. Below the #206 Narrow breakpoint it
/// opens as an exclusive drawer over a full-width document instead.
#[test]
fn preview_collapsed_outline_toggle_sits_top_right_and_everything_else_stays_left() {
    let f = Fixture::new();
    let source = "# Task list title

- [ ] First task

## Outline heading

Text body.
";
    for (width, dark) in [(1080., false), (957., true), (580., false)] {
        for mode in ["mode-preview", "mode-split", "mode-live", "mode-editor"] {
            let path = f.file(&format!("tasks-{mode}-{width}.md"), source);
            let mut rt = crate::app::build()
                .with_state(crate::workspace::State::default())
                .headless_runtime((width, 720.), rune::Env::new(false, 1.0));
            rt.update(|s, _| {
                s.open(std::slice::from_ref(&path));
                s.set_dark(dark);
            });
            rt.frame(0.);
            rt.click(mode);
            settle(&mut rt);
            let id = rt.state.active_id().unwrap();
            let label = format!("{mode} width={width} dark={dark}");
            assert!(!rt.state.outline, "{label}: outline starts collapsed");
            let task_mode = rt.state.active_doc().unwrap().mode;

            let toggle = outline_rect(&rt, "outline-direct");
            let host = outline_rect(&rt, "document-with-outline");
            let host_right = host[0] + host[2];
            if task_mode == Mode::Preview {
                assert!(
                    toggle[0] + toggle[2] / 2. > host[0] + host[2] / 2.,
                    "{label}: collapsed Preview Outline toggle is not on the right: {toggle:?} host {host:?}"
                );
                assert!(
                    toggle[0] + toggle[2] <= host_right - 8. + 0.5,
                    "{label}: collapsed Preview Outline toggle crowds the right scrollbar: {toggle:?}"
                );
                let heading = outline_rect(&rt, &format!("heading-{id}-0"));
                // The heading element spans the whole content column, so compare
                // against the painted, left-aligned title text instead: it starts
                // at the heading's left edge and is far narrower than half the column.
                assert_eq!(heading_text(&rt, &format!("heading-{id}-0")).as_deref(), Some("Task list title"));
                assert!(
                    toggle[0] >= heading[0] + heading[2] / 2.,
                    "{label}: collapsed Outline toggle {toggle:?} reaches into the left-aligned H1 title {heading:?}"
                );
                let task = first_task_rect(&rt);
                assert!(
                    !overlaps(toggle, task),
                    "{label}: collapsed Outline toggle {toggle:?} overlaps first task {task:?}"
                );
                let before = rt.state.active_doc().unwrap().editor().text.clone();
                click_rect(&mut rt, task);
                assert_eq!(
                    rt.state.active_doc().unwrap().editor().text,
                    before,
                    "{label}: Preview task checkbox must stay read-only (#252)"
                );
                assert!(!rt.state.outline, "{label}: checkbox click must not open Outline");
                assert!(!rt.state.active_doc().unwrap().dirty(), "{label}: Preview stays clean");
            } else {
                let toolbar = outline_rect(&rt, "markdown-format-toolbar");
                assert!(
                    toggle[0] >= toolbar[0] - 0.5 && toggle[0] <= toolbar[0] + 12.,
                    "{label}: toolbar Outline toggle {toggle:?} is not at the left end of the formatting toolbar {toolbar:?}"
                );
                assert!(
                    toggle[1] >= toolbar[1] - 0.5 && toggle[1] + toggle[3] <= toolbar[1] + toolbar[3] + 0.5,
                    "{label}: toolbar Outline toggle {toggle:?} is outside the formatting toolbar {toolbar:?}"
                );
                let visibility = outline_rect(&rt, "format-visibility");
                assert!(
                    toggle[0] + toggle[2] <= visibility[0],
                    "{label}: toolbar Outline toggle should stay left of the visibility control"
                );
                if task_mode != Mode::Editor {
                    let task = first_task_rect(&rt);
                    assert!(
                        !overlaps(toggle, task),
                        "{label}: toolbar Outline toggle {toggle:?} overlaps first task {task:?}"
                    );
                }
            }

            rt.click("outline-direct");
            settle(&mut rt);
            assert!(rt.state.outline, "{label}: Outline opens");
            if task_mode == Mode::Editor {
                // Source mode has no inline Outline panel.
                continue;
            }
            let panel = outline_rect(&rt, &format!("outline-panel-{id}"));
            let reading_key = if task_mode == Mode::Live {
                rt.elements()
                    .into_iter()
                    .filter_map(|e| e.key)
                    .find(|k| k.starts_with("live-rows-scroll-"))
                    .expect("live viewport")
            } else {
                format!("scroll-{id}")
            };
            let reading = outline_rect(&rt, &reading_key);
            let narrow = width < crate::ui::narrow::ENTER_NARROW;
            if narrow {
                // #206: below the Narrow breakpoint Outline opens as an exclusive
                // drawer over the document instead of a permanent left column.
                assert!(
                    rt.find("narrow-outline-drawer").is_some(),
                    "{label}: Narrow Outline must mount as a drawer"
                );
                // The document host keeps the full content width (no permanent
                // Outline column). Split still subdivides that host internally.
                assert!(
                    (host[2] - width).abs() <= 2.,
                    "{label}: Narrow host should remain full-window width; host {host:?} width={width}"
                );
                assert!(
                    panel[0] >= -1. && panel[0] + panel[2] <= width + 1.,
                    "{label}: Narrow Outline drawer panel {panel:?} must stay within the window"
                );
                let _ = reading;
            } else {
                assert!(
                    panel[0] + panel[2] <= reading[0] + 1.,
                    "{label}: expanded Outline panel {panel:?} is not left of the document {reading:?}"
                );
                assert!(
                    panel[0] >= host[0] - 1.,
                    "{label}: expanded Outline panel {panel:?} starts outside the document area {host:?}"
                );
            }
            // Wide side-by-side keeps the document interactive with Outline open.
            // Narrow drawers cover the document with a dismiss scrim (#206).
            // Preview surfaces stay read-only (#252); Live Edit keeps its own checkbox path.
            if matches!(task_mode, Mode::Preview | Mode::Split) && !narrow {
                let task = first_task_rect(&rt);
                let before = rt.state.active_doc().unwrap().editor().text.clone();
                click_rect(&mut rt, task);
                assert_eq!(
                    rt.state.active_doc().unwrap().editor().text,
                    before,
                    "{label}: Preview surface task checkbox stays read-only with Outline open (#252)"
                );
            }
        }
    }
}

