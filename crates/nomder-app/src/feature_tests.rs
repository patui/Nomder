use crate::{
    menu_tests::{Fixture, active_path, edit, key, open_ids, runtime, settle},
    workspace::{Close, Mode, State},
};
use rune::{FileDialogKind, Key, KeyEvent, Mods, Runtime};
use std::fs;

fn chord(rt: &mut Runtime<State>, k: char, shift: bool) {
    rt.key(KeyEvent {
        key: Key::Command(k),
        mods: Mods {
            cmd: true,
            ctrl: true,
            shift,
            ..Mods::NONE
        },
    });
    settle(rt);
}
fn expect_text(rt: &Runtime<State>, expected: &str) {
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some(expected)),
        "missing rendered text: {expected}"
    );
}

// Native Find now completes on a real-time worker. Virtual frames alone
// can finish before the debounce or index. Await the exact current request,
// not merely any matching text, and retain each original navigation assertion.
fn await_exact_find_count(rt: &mut Runtime<State>, query: &str, count: &str) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        rt.frame(1. / 60.);
        let exact_count = rt.elements().iter().any(|e|
            !e.exiting && e.opacity > 0.5 &&
            e.key.as_deref() == Some("find-count") && e.text.as_deref() == Some(count));
        if rt.state.query.text == query && exact_count { return; }
        assert!(std::time::Instant::now() < deadline,
            "current Find never published its exact count {count}");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn open_failure_is_visible_and_drag_drop_remains_available() {
    let f = Fixture::new();
    let a = f.file("有 空格 A.md", "# Alpha");
    let mut rt = runtime(&[]);
    chord(&mut rt, 'o', false);
    assert_eq!(rt.file_dialog().unwrap().0, FileDialogKind::Open);
    rt.refuse_file_dialog("picker not available");
    settle(&mut rt);
    assert!(rt.state.status.contains("Could not open the file picker"));
    assert!(rt.state.status.contains("Drag a Markdown file"));
    assert_eq!(open_ids(&rt), [0]);
    rt.drop_files(vec![a.clone()], Some((410., 210.)));
    settle(&mut rt);
    assert_eq!(active_path(&rt), Some(a.as_path()));
    assert!(rt.state.status.is_empty());
}

#[test]
fn drop_single_multi_repeat_and_wrong_extension() {
    let f = Fixture::new();
    let a = f.file("有 空格 A.MD", "# A");
    let b = f.file("B.markdown", "# B");
    let c = f.file("中文.mdown", "# C");
    let d = f.file("D.txt", "Plain text");
    let wrong = f.file("skip.bin", "not an accepted filename");
    let mut rt = runtime(&[]);
    rt.drop_files(vec![a.clone()], Some((400., 220.)));
    settle(&mut rt);
    assert_eq!(open_ids(&rt), [0, 1]);
    assert_eq!(active_path(&rt), Some(a.as_path()));
    rt.drop_files(vec![b, c, d.clone()], Some((400., 220.)));
    settle(&mut rt);
    assert_eq!(open_ids(&rt), [0, 1, 2, 3, 4]);
    assert_eq!(active_path(&rt), Some(d.as_path()));
    rt.drop_files(vec![a.clone(), a.clone(), wrong], Some((400., 220.)));
    settle(&mut rt);
    assert_eq!(open_ids(&rt), [0, 1, 2, 3, 4]);
    assert_eq!(active_path(&rt), Some(a.as_path()));
    assert!(rt.state.status.contains("Choose a Markdown or text file"));
}

#[test]
fn opening_missing_invalid_utf8_and_large_binary_files_keeps_current_tab() {
    let f = Fixture::new();
    let valid = f.file("ok.md", "# OK");
    let invalid = f.file("bad.md", "placeholder");
    fs::write(&invalid, [0xff, 0xfe, 0x80]).unwrap();
    let huge = f.file("huge.md", "");
    fs::OpenOptions::new()
        .write(true)
        .open(&huge)
        .unwrap()
        .set_len(128 * 1024 * 1024)
        .unwrap();
    let mut rt = runtime(std::slice::from_ref(&valid));
    for (p, hint) in [
        (f.0.join("missing.md"), "missing.md"),
        (invalid, "UTF-8"),
        (huge, "UTF-8"),
    ] {
        chord(&mut rt, 'o', false);
        rt.resolve_file_dialog_files(Some(vec![p])).unwrap();
        settle(&mut rt);
        assert_eq!(active_path(&rt), Some(valid.as_path()));
        assert_eq!(open_ids(&rt), [0, 1]);
        assert!(
            rt.state.status.contains(hint),
            "{hint}: {}",
            rt.state.status
        );
    }
}

#[test]
fn top_modes_keep_one_buffer_and_independent_tab_modes() {
    let f = Fixture::new();
    let a = f.file("A.md", "# Alpha");
    let b = f.file("B.md", "# Beta");
    let mut rt = runtime(&[a, b]);
    assert_eq!(rt.state.docs[2].mode, Mode::Preview);
    rt.click("mode-editor");
    settle(&mut rt);
    assert!(rt.find("gutter-numbers").is_some());
    assert!(rt.find("heading-2-0").is_none());
    key(&mut rt, Key::End);
    key(&mut rt, Key::Text("X".into()));
    settle(&mut rt);
    let edited = rt.state.docs[2].editor().text.clone();
    rt.click("mode-split");
    settle(&mut rt);
    assert!(rt.find("gutter-numbers").is_some());
    assert!(rt.find("heading-2-0").is_some());
    rt.click("select-1");
    settle(&mut rt);
    assert_eq!(rt.state.docs[1].mode, Mode::Preview);
    rt.click("select-2");
    settle(&mut rt);
    assert_eq!(rt.state.docs[2].mode, Mode::Split);
    assert_eq!(rt.state.docs[2].editor().text, edited);
    rt.click("mode-preview");
    settle(&mut rt);
    assert!(rt.find("gutter-numbers").is_none());
    assert!(rt.find("heading-2-0").is_some());
    assert_eq!(rt.state.docs[2].editor().text, edited);
}

#[test]
fn edit_undo_redo_and_return_insertions() {
    let mut rt = runtime(&[]);
    chord(&mut rt, 'n', false);
    key(&mut rt, Key::Text("中文".into()));
    key(&mut rt, Key::Enter);
    key(&mut rt, Key::Text("Second".into()));
    assert_eq!(rt.state.docs[1].editor().text, "中文\nSecond");
    let after = rt.state.docs[1].editor().text.clone();
    chord(&mut rt, 'z', false);
    assert_ne!(rt.state.docs[1].editor().text, after);
    chord(&mut rt, 'z', true);
    assert_eq!(rt.state.docs[1].editor().text, after);
}

#[test]
fn keyboard_tab_cycle_in_editor_and_close_prompt_keep_or_discard() {
    let f = Fixture::new();
    let a = f.file("A.md", "# A");
    let b = f.file("B.md", "# B");
    let mut rt = runtime(&[a, b.clone()]);
    edit(&mut rt, "X");
    rt.key(KeyEvent {
        key: Key::Tab,
        mods: Mods::CTRL,
    });
    settle(&mut rt);
    assert_eq!(rt.state.active_index().unwrap(), 0);
    rt.key(KeyEvent {
        key: Key::Tab,
        mods: Mods::CTRL | Mods::SHIFT,
    });
    settle(&mut rt);
    assert_eq!(rt.state.active_index().unwrap(), 2);
    chord(&mut rt, 'w', false);
    assert!(matches!(rt.state.pending_close, Some(Close::Tab(2))));
    rt.click("keep-editing");
    settle(&mut rt);
    assert_eq!(open_ids(&rt), [0, 1, 2]);
    chord(&mut rt, 'w', false);
    rt.click("discard");
    settle(&mut rt);
    assert_eq!(open_ids(&rt), [0, 1]);
    assert_eq!(fs::read_to_string(b).unwrap(), "# B");
}

#[test]
fn keyboard_save_as_reload_and_stale_disk_guard() {
    let f = Fixture::new();
    let a = f.file("A.md", "# Original");
    let copy = f.0.join("Copy.md");
    let mut rt = runtime(std::slice::from_ref(&a));
    edit(&mut rt, "X");
    let draft = rt.state.docs[1].editor().text.clone();
    fs::write(&a, "# External").unwrap();
    chord(&mut rt, 's', false);
    assert_eq!(fs::read_to_string(&a).unwrap(), "# External");
    assert_eq!(rt.state.docs[1].editor().text, draft);
    assert!(rt.state.status.contains("changed on disk"));
    chord(&mut rt, 's', true);
    assert_eq!(rt.file_dialog().unwrap().0, FileDialogKind::Save);
    rt.resolve_file_dialog(Some(copy.clone())).unwrap();
    settle(&mut rt);
    assert_eq!(fs::read_to_string(&copy).unwrap(), draft);
    assert_eq!(active_path(&rt), Some(copy.as_path()));
    fs::write(&copy, "# Reloaded").unwrap();
    chord(&mut rt, 'r', false);
    assert_eq!(rt.state.docs[1].editor().text, "# Reloaded");
}

#[test]
fn find_navigation_wraps_and_closing_resets_match() {
    let f = Fixture::new();
    let a = f.file("A.md", "# Case\n\n**needle**\n\nNEEDLE\n\nNeedle");
    let mut rt = runtime(&[a]);
    chord(&mut rt, 'f', false);
    key(&mut rt, Key::Text("needle".into()));
    settle(&mut rt);
    expect_text(&rt, "3");
    key(&mut rt, Key::Function(3));
    settle(&mut rt);
    assert_eq!(rt.state.search_index, Some(0));
    rt.click("next");
    settle(&mut rt);
    assert_eq!(rt.state.search_index, Some(1));
    rt.click("prev");
    settle(&mut rt);
    assert_eq!(rt.state.search_index, Some(0));
    rt.click("prev");
    settle(&mut rt);
    assert_eq!(rt.state.search_index, Some(2));
    rt.click("next");
    settle(&mut rt);
    assert_eq!(rt.state.search_index, Some(0));
    rt.click("close-find");
    settle(&mut rt);
    assert!(rt.state.query.text.is_empty());
    assert!(!rt.state.find_open);
    assert_eq!(rt.state.search_index, None);
    chord(&mut rt, 'f', false);
    key(&mut rt, Key::Text("no-such-hit".into()));
    settle(&mut rt);
    expect_text(&rt, "0");
    rt.click("next");
    settle(&mut rt);
    assert_eq!(rt.state.search_index, None);
}

#[test]
fn long_tab_bar_can_navigate_to_last_and_back_at_minimum_width() {
    let f = Fixture::new();
    let paths = (1..=20)
        .map(|i| f.file(&format!("Document with long name {i} extra.md"), "# Text"))
        .collect::<Vec<_>>();
    let mut rt = runtime(&[]);
    rt.set_viewport((580., 400.), 1.);
    settle(&mut rt);
    rt.drop_files(paths, Some((400., 220.)));
    settle(&mut rt);
    assert_eq!(open_ids(&rt).len(), 21);
    assert_eq!(rt.state.active_index().unwrap(), 20);
    assert!(
        rt.elements()
            .iter()
            .find(|e| e.key.as_deref() == Some("select-20"))
            .unwrap()
            .rect[0]
            < 472.
    );
    rt.key(KeyEvent {
        key: Key::Tab,
        mods: Mods::CTRL,
    });
    settle(&mut rt);
    assert_eq!(rt.state.active_index().unwrap(), 0);
    assert!(
        rt.elements()
            .iter()
            .find(|e| e.key.as_deref() == Some("select-0"))
            .unwrap()
            .rect[0]
            >= 0.
    );
}

#[test]
fn preview_copies_rendered_text_to_clipboard_not_markdown_syntax() {
    let f = Fixture::new();
    let a = f.file("A.md", "# **Readable heading**\n\nNext line.");
    let mut rt = runtime(&[a]);
    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);
    let h = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("heading-1-0"))
        .unwrap();
    let x = h.rect[0];
    let y = h.rect[1] + h.rect[3] / 2.;
    rt.pointer_down(x + 1., y);
    rt.pointer_move(x + 350., y);
    rt.pointer_up(x + 350., y);
    settle(&mut rt);
    chord(&mut rt, 'c', false);
    let copied = board.content().expect("text copied");
    assert!(
        copied.text().contains("Readable heading"),
        "{:?}",
        copied.text()
    );
    assert!(!copied.text().contains("**"));
}

#[test]
fn preview_links_dispatch_only_http_and_https_and_only_after_the_click() {
    let f = Fixture::new();
    let a=f.file("A.md","# Links\n\n[Web link](https://example.org/example)\n\n[Plain web](http://example.org/other)\n\n[Local link](file:///tmp/no-such-file.md)\n");
    let mut rt = runtime(&[a]);
    assert!(rt.take_url_requests().is_empty());
    for (title, url) in [
        ("Web link", Some("https://example.org/example")),
        ("Plain web", Some("http://example.org/other")),
        ("Local link", None),
    ] {
        let elt = rt
            .elements()
            .into_iter()
            .find(|e| e.text.as_deref() == Some(title))
            .unwrap();
        // Link icons sit ahead of the label; click the text, not the globe.
        let x = elt.rect[0] + 28.;
        let y = elt.rect[1] + elt.rect[3] / 2.;
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        settle(&mut rt);
        assert_eq!(rt.take_url_requests(), url.into_iter().collect::<Vec<_>>());
        if title == "Local link" {
            assert!(
                rt.elements().iter().any(|e| {
                    e.text.as_deref() == Some("Local link") && e.role != "link"
                }),
                "non-HTTP destinations stay plain text"
            );
        }
    }
}

#[test]
fn local_image_cache_accepts_only_images_inside_the_document_folder() {
    let f = Fixture::new();
    let sub = f.0.join("doc");
    fs::create_dir(&sub).unwrap();
    let inside = sub.join("local.svg");
    fs::write(&inside, include_str!("../../../tests/sample.svg")).unwrap();
    fs::write(
        f.0.join("outside.svg"),
        include_str!("../../../tests/sample.svg"),
    )
    .unwrap();
    let a = sub.join("A.md");
    fs::write(&a,"# Images\n\n![Local](local.svg)\n\n![Remote](https://127.0.0.1/test.svg)\n\n![Outside](../outside.svg)").unwrap();
    let mut rt = runtime(&[a]);
    settle(&mut rt);
    let cache = rt.state.image_handles.borrow();
    assert_eq!(cache.len(), 1);
    assert!(cache.contains_key(&inside.canonicalize().unwrap()));
}

#[test]
fn multi_drop_reports_errors_even_before_successful_files() {
    let f = Fixture::new();
    let supported = f.file("Good.md", "# Good");
    let unsupported = f.file("Skip.bin", "Unsupported");
    let mut rt = runtime(&[]);
    rt.drop_files(vec![unsupported, supported.clone()], Some((400., 220.)));
    settle(&mut rt);
    assert_eq!(active_path(&rt), Some(supported.as_path()));
    assert!(rt.state.status.contains("Skip.bin"));
}

#[test]
fn welcome_and_unsaved_tabs_do_not_offer_file_path_actions() {
    let mut rt = runtime(&[]);
    chord(&mut rt, 'n', false);
    for id in [0, 1] {
        let (x, y) = rt.find(&format!("select-{id}")).unwrap();
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        settle(&mut rt);
        for r in ["tab-copy-path", "tab-reveal"] {
            let item = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(r) && !e.exiting)
                .expect(r);
            assert!(item.disabled, "{r} must be disabled without a path");
        }
        key(&mut rt, Key::Escape);
        settle(&mut rt);
    }
}

#[test]
fn split_wheel_follows_markdown_blocks_both_ways_without_echo() {
    use crate::menu_tests::{Fixture, runtime, settle};
    let f = Fixture::new();
    let mut md = String::new();
    for i in 0..48 {
        md.push_str(&format!("## Section {i}\n\n"));
        for j in 0..(i % 7 + 1) {
            md.push_str(&format!(
                "Paragraph {j} has wrapped 中文 text. {}\n\n",
                "Body words. ".repeat(j * 4)
            ));
        }
    }
    let mut rt = runtime(&[f.file("scroll.md", &md)]);
    rt.click("mode-split");
    settle(&mut rt);
    let offsets = |rt: &rune::Runtime<_>| {
        ["editor-scroll-1", "scroll-1"].map(|key| rt.scroll_offset_f64(key).unwrap().1)
    };
    let wheel = |rt: &mut rune::Runtime<_>, key: &str, dy| {
        let (x, y) = rt.find(key).unwrap();
        rt.wheel(x, y, dy);
        settle(rt);
    };
    let geometry = &rt.state.docs[1].scroll_sync.preview;
    assert!(
        geometry.block_y.borrow().len() > 100,
        "Markdown blocks did not expose layout anchors"
    );
    let start = offsets(&rt);
    wheel(&mut rt, "editor-scroll-1", -1100.);
    let a = offsets(&rt);
    assert!(
        a[0] > start[0] + 50. && a[1] > start[1] + 50.,
        "{a:?} from {start:?}"
    );
    // Real wheel input on the preview must take over as the source, in the opposite direction.
    wheel(&mut rt, "scroll-1", 400.);
    let b = offsets(&rt);
    assert!(b[0] < a[0] - 20. && b[1] < a[1] - 20., "{b:?} from {a:?}");
    for _ in 0..3 {
        settle(&mut rt);
    }
    assert_eq!(
        offsets(&rt),
        b,
        "mirrored jumps must not keep scrolling each other"
    );
}

#[test]
fn large_document_pages_are_read_only_and_page_jump_works() {
    let f = Fixture::new();
    let file = f.file("大 文件.md", "");
    let section = format!("# 大文件\n\n{}\n\n", "正文 content · ".repeat(30));
    let body = section.repeat((35 << 20) / section.len()) + "\n\n# Final marker\n";
    fs::write(&file, &body).unwrap();
    let mut rt = runtime(std::slice::from_ref(&file));
    settle(&mut rt);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while rt.state.docs[1].large.as_ref().unwrap().worker.is_some() {
        assert!(std::time::Instant::now() < deadline, "page index should finish");
        std::thread::sleep(std::time::Duration::from_millis(15));
        rt.frame(1.0 / 60.0);
    }
    let d = &rt.state.docs[1];
    assert!(
        d.editor().text.is_empty(),
        "do not duplicate the large body in the editor"
    );
    assert!(!d.dirty());
    let count = d.large.as_ref().unwrap().pages.len();
    assert!(count > 2);
    assert!(rt.find("large-reader").is_some());
    assert!(rt.find("input").is_none());
    assert!(d.preview_source().len() <= nomder_core::paging::PAGE_BYTES);

    rt.click("mode-split");
    settle(&mut rt);
    assert!(rt.find("input").is_none());
    for shift in [false, true] {
        chord(&mut rt, 's', shift);
        assert!(rt.file_dialog().is_none());
        assert!(rt.state.status.contains("read-only"));
    }
    rt.click("page-next");
    settle(&mut rt);
    assert_eq!(rt.state.docs[1].large.as_ref().unwrap().current, 1);
    rt.click("page-prev");
    settle(&mut rt);
    assert_eq!(rt.state.docs[1].large.as_ref().unwrap().current, 0);

    rt.click("page-jump");
    chord(&mut rt, 'a', false);
    for c in count.to_string().chars() {
        key(&mut rt, Key::Text(c.to_string()));
    }
    key(&mut rt, Key::Enter);
    settle(&mut rt);
    assert_eq!(rt.state.docs[1].large.as_ref().unwrap().current, count - 1);
    assert!(rt.state.docs[1].preview_source().contains("# Final marker"));
    assert!(rt.state.docs[1].preview_key().is_none());

    // Find now scans raw source in the background, even from a page with
    // no match. It must not populate the ordinary preview's result index.
    rt.click("page-prev");
    settle(&mut rt);
    assert_eq!(rt.state.docs[1].large.as_ref().unwrap().current, count - 2);
    assert!(!rt.state.docs[1].preview_source().contains("# Final marker"));
    chord(&mut rt, 'f', false);
    key(&mut rt, Key::Text("Final marker".into()));
    key(&mut rt, Key::Function(3));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let reader = rt.state.docs[1].large.as_ref().unwrap();
        if let Some((query, offset)) = &reader.hit {
            assert_eq!(query, "Final marker");
            assert_eq!(*offset, body.find("Final marker").unwrap() as u64);
            assert_eq!(reader.current, count - 1);
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{:?}", rt.state.status);
        std::thread::sleep(std::time::Duration::from_millis(15));
        rt.frame(1.0 / 60.0);
    }
    settle(&mut rt);
    assert!(rt.find("disk-hit-1").is_some(), "matched source is mounted");
    assert_eq!(rt.state.search_index, None);
    assert_eq!(fs::read_to_string(file).unwrap(), body);
}

#[test]
fn large_find_mounts_first_page_hit_without_waiting_for_index_completion() {
    use std::time::{Duration, Instant};
    let f = Fixture::new();
    let prefix = format!("# Early marker\n\n{}", "Body text.\n\n".repeat(4096));
    let file = f.file("Fast-find.md", &prefix);
    // Deliberately hold the index receiver open. This tests the UI path without
    // relying on a large file being indexed slowly on a given machine.
    fs::OpenOptions::new().write(true).open(&file).unwrap()
        .set_len(256 << 20).unwrap();
    let mut rt = runtime(std::slice::from_ref(&file));
    let (hold_index, index) = std::sync::mpsc::channel();
    rt.update(|s, _| {
        let r = s.docs[1].large.as_mut().unwrap();
        r.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        r.index_error = None;
        r.worker = Some(index);
    });
    chord(&mut rt, 'f', false);
    key(&mut rt, Key::Text("Early marker".into()));
    key(&mut rt, Key::Function(3));
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        rt.frame(1. / 60.);
        if rt.find("disk-hit-1").is_some() {
            break;
        }
        assert!(Instant::now() < deadline, "early hit hidden by held index: {:?}", rt.state.status);
        std::thread::sleep(Duration::from_millis(10));
    }
    let r = rt.state.docs[1].large.as_ref().unwrap();
    assert!(r.worker.is_some());
    assert_eq!(r.current, 0);
    assert_eq!(r.hit.as_ref().unwrap().1, 2);
    drop(hold_index);
}

#[test]
#[ignore = "writes three 256 MiB fixtures; run explicitly for large-file acceptance"]
fn large_find_three_256_mib_documents_early_late_and_switch() {
    use std::{io::Write, time::{Duration, Instant}};
    let f = Fixture::new();
    let size = 256 * 1024 * 1024;
    let mut files = Vec::new();
    let block = format!("## Body\n\n{}\n\n", "中文 text. ".repeat(75)).repeat(2048);
    for id in 1..=3 {
        let path = f.0.join(format!("test-{id}.md"));
        let mut file = fs::File::create(&path).unwrap();
        let first = format!("# EARLY_MARK_{id}\n\n");
        let last = format!("\n\n# LATE_MARK_{id}\n");
        file.write_all(first.as_bytes()).unwrap();
        let mut remaining = size - first.len() - last.len();
        while remaining > 0 {
            let n = remaining.min(block.len());
            // Preserve UTF-8 if the final chunk is partial.
            let boundary = block.floor_char_boundary(n);
            if boundary == 0 {
                file.write_all(&b"   "[..remaining]).unwrap();
                break;
            }
            file.write_all(&block.as_bytes()[..boundary]).unwrap();
            remaining -= boundary;
        }
        file.write_all(last.as_bytes()).unwrap();
        assert_eq!(file.metadata().unwrap().len(), size as u64);
        files.push(path);
    }
    let mut rt = runtime(&files);
    assert_eq!(rt.state.active_index().unwrap(), 3);
    let set_query = |rt: &mut Runtime<State>, query: &str| {
        chord(rt, 'f', false);
        chord(rt, 'a', false);
        key(rt, Key::Text(query.into()));
        assert_eq!(rt.state.query.text, query);
    };
    let locate = |rt: &mut Runtime<State>, id: usize, query: &str, offset: u64| {
        let started = Instant::now();
        key(rt, Key::Function(3));
        let marker = format!("disk-hit-{id}");
        loop {
            rt.frame(1. / 60.);
            if let Some((_, y)) = rt.find(&marker) && (0.0..522.0).contains(&y) {
                let reader = rt.state.docs[id].large.as_ref().unwrap();
                let (found, position) = reader.hit.as_ref().unwrap();
                assert_eq!(found, query);
                assert_eq!(*position, offset);
                break;
            }
            // With the first hit available early, the tail search can overlap
            // multiple full indexes still in progress on a slow Debug runner.
            assert!(started.elapsed() < Duration::from_secs(180), "{:?}", rt.state.status);
            std::thread::sleep(Duration::from_millis(10));
        }
        println!("{query} exact visible source hit after {:?}", started.elapsed());
    };
    set_query(&mut rt, "EARLY_MARK_3");
    locate(&mut rt, 3, "EARLY_MARK_3", 2);
    set_query(&mut rt, "LATE_MARK_3");
    locate(&mut rt, 3, "LATE_MARK_3", size as u64 - "LATE_MARK_3\n".len() as u64);

    rt.click("select-2");
    set_query(&mut rt, "no matching token in this fixture");
    key(&mut rt, Key::Function(3));
    let cancelled = rt.state.docs[2].large.as_ref().unwrap().find.as_ref().unwrap().stop.clone();
    rt.click("select-1");
    set_query(&mut rt, "EARLY_MARK_1");
    locate(&mut rt, 1, "EARLY_MARK_1", 2);
    assert!(cancelled.load(std::sync::atomic::Ordering::Relaxed));
    assert!(rt.state.docs[2].large.as_ref().unwrap().hit.is_none());
    assert!(rt.find("disk-hit-2").is_none());
    assert!(rt.find("disk-hit-3").is_none());
    if let Ok(status) = fs::read_to_string("/proc/self/status")
        && let Some(peak) = status.lines().find(|line| line.starts_with("VmHWM:"))
    {
        println!("Test process peak RSS: {peak}");
    }
}

#[test]
fn large_file_reload_preserves_read_only_then_restores_editing_if_file_shrinks() {
    let f = Fixture::new();
    let p = f.file("Large.md", "");
    let mut body = "# First\n\nShort text.\n\n".repeat(810_000);
    assert!(body.len() as u64 > nomder_core::files::MAX_BYTES);
    fs::write(&p, &body).unwrap();
    let mut state = crate::workspace::State::default();
    state.open(std::slice::from_ref(&p));
    assert!(state.docs[1].large.is_some());
    body.push_str("# Updated tail\n");
    fs::write(&p, &body).unwrap();
    assert!(state.refresh(true));
    let r = state.docs[1].large.as_mut().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while r.worker.is_some() {
        r.poll_index().unwrap();
        assert!(std::time::Instant::now() < deadline, "page index should finish");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(r.source.read_page(*r.pages.last().unwrap()).unwrap().ends_with("# Updated tail\n"));
    fs::write(&p, "# Small again\n").unwrap();
    assert!(state.refresh(true));
    assert!(state.docs[1].large.is_none());
    assert_eq!(state.docs[1].editor().text, "# Small again\n");
    assert!(!state.docs[1].dirty());
}

#[test]
fn replacing_large_reader_drops_outstanding_search() {
    let f = Fixture::new();
    let p = f.file("Replacing.md", "");
    let mut file = fs::File::create(&p).unwrap();
    use std::io::Write;
    let chunk = "# Original\n\nBody.\n\n".repeat(4096);
    while file.metadata().unwrap().len() <= nomder_core::files::MAX_BYTES {
        file.write_all(chunk.as_bytes()).unwrap();
    }
    file.write_all(b"Old needle\n").unwrap();
    drop(file);
    let mut rt = runtime(std::slice::from_ref(&p));
    rt.update(|s, _| {
        s.find_open = true;
        s.query = rune::TextEdit::new("Old needle");
        let large = s.docs[1].large.as_mut().unwrap();
        large.start_find("Old needle", true, Default::default()).unwrap();
        assert!(large.find.is_some());
    });
    fs::write(&p, "# Replacement\n").unwrap();
    rt.update(|s,_| { assert!(s.refresh(true)); });
    settle(&mut rt);
    assert!(rt.state.docs[1].large.is_none());
    assert!(rt.state.docs[1].preview_source().contains("# Replacement"));
    assert!(!rt.state.status.contains("Match on page"));
}

#[test]
fn large_tab_limit_releases_slot_on_close_or_smaller_reload() {
    let f = Fixture::new();
    let mut paths = Vec::new();
    let template = f.file("template.md", "");
    let chunk = "# Large fixture\n\nline.\n\n".repeat(4096);
    use std::io::Write;
    let mut file = fs::File::create(&template).unwrap();
    for _ in 0..(nomder_core::files::MAX_BYTES as usize / chunk.len() + 2) {
        file.write_all(chunk.as_bytes()).unwrap();
    }
    drop(file);
    for i in 0..9 {
        let path = f.0.join(format!("large-{i}.md"));
        fs::copy(&template, &path).unwrap();
        paths.push(path);
    }
    let small = f.file("grows.md", "# Small initially");
    let mut state = crate::workspace::State::default();
    state.open(&paths[..8]);
    state.open(std::slice::from_ref(&small));
    assert_eq!(state.docs.iter().filter(|d| d.large.is_some()).count(), 8);
    state.open(&paths[8..]);
    assert!(state.status.contains("Eight large files"));
    assert!(!state.docs.iter().any(|d| d.path.as_ref() == Some(&paths[8])));

    fs::copy(&template, &small).unwrap();
    assert!(state.refresh(true));
    let growth = state.docs.iter().position(|d| d.path.as_ref()==Some(&small)).unwrap();
    assert!(state.docs[growth].large.is_none() && state.docs[growth].disk_changed);
    let remove = state.docs.iter().position(|d| d.path.as_ref()==Some(&paths[0])).unwrap();
    let reader = state.docs[remove].large.as_mut().unwrap();
    let index_stop = reader.cancel.clone();
    reader.start_find("Large fixture", true, Default::default()).unwrap();
    let find_stop = reader.find.as_ref().unwrap().stop.clone();
    state.request_close(remove);
    assert!(index_stop.load(std::sync::atomic::Ordering::Relaxed));
    assert!(find_stop.load(std::sync::atomic::Ordering::Relaxed));
    assert!(state.refresh(true));
    assert!(state.docs.iter().find(|d| d.path.as_ref() == Some(&small)).unwrap().large.is_some());
    assert_eq!(state.docs.iter().filter(|d| d.large.is_some()).count(), 8);

    fs::write(&paths[1], "# Shrunk").unwrap();
    assert!(state.refresh(true));
    state.open(&paths[8..]);
    assert!(state.docs.iter().find(|d| d.path.as_ref()==Some(&paths[8])).unwrap().large.is_some());
    assert_eq!(state.docs.iter().filter(|d| d.large.is_some()).count(), 8);
}

fn enable_autosave(rt: &mut Runtime<State>, root: &std::path::Path) {
    rt.update(|s, _| {
        s.autosave = true;
        s.load_drafts_at(root).unwrap();
    });
    settle(rt);
}

#[test]
fn autosave_writes_a_named_file_without_save_key_or_exit() {
    let f = Fixture::new();
    let path = f.file("中文 文档.md", "# Before");
    let mut rt = runtime(std::slice::from_ref(&path));
    enable_autosave(&mut rt, &f.0);
    edit(&mut rt, "X");
    let expected = rt.state.docs[1].editor().text.clone();
    assert!(rt.state.docs[1].autosave_due.is_some());
    assert_eq!(fs::read_to_string(&path).unwrap(), "# Before");
    rt.update(|s, tx| {
        s.docs[1].autosave_due = Some(std::time::Instant::now());
        assert!(s.poll_autosave(tx));
    });
    settle(&mut rt);
    assert_eq!(fs::read_to_string(path).unwrap(), expected);
    assert!(!rt.state.docs[1].dirty());
    assert!(rt.state.docs[1].draft_key.is_none());
}

#[test]
fn exit_flushes_named_files_and_restores_untitled_without_prompt() {
    let f = Fixture::new();
    let path = f.file("Note.md", "original");
    let mut rt = runtime(std::slice::from_ref(&path));
    enable_autosave(&mut rt, &f.0);
    edit(&mut rt, "X");
    let expected = rt.state.docs[1].editor().text.clone();
    rt.update(|s, tx| s.new_tab(tx));
    settle(&mut rt);
    key(&mut rt, Key::Text("新草稿".into()));
    let draft = rt.state.docs[2].editor().text.clone();
    assert_eq!(draft, "新草稿");
    rt.update(|s, tx| s.request_exit(tx));
    settle(&mut rt);
    assert_eq!(rt.take_shell_request(), Some(rune::Shell::Quit));
    assert!(rt.state.pending_close.is_none());
    assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    drop(rt);

    let mut reopened = runtime(&[]);
    enable_autosave(&mut reopened, &f.0);
    assert_eq!(reopened.state.docs.len(), 2);
    let d = &reopened.state.docs[1];
    assert!(d.path.is_none() && d.dirty());
    assert_eq!(d.editor().text, draft);
    assert_eq!(d.title(), "Untitled-1.md");
}

#[test]
fn autosave_preserves_external_version_and_recovers_local_edit_separately() {
    let f = Fixture::new();
    let path = f.file("Conflict.md", "# Disk before");
    let mut rt = runtime(std::slice::from_ref(&path));
    enable_autosave(&mut rt, &f.0);
    edit(&mut rt, "Local ");
    let draft = rt.state.docs[1].editor().text.clone();
    fs::write(&path, "# External version").unwrap();
    rt.update(|s, _| {
        assert!(s.auto_commit(1)); // local checkpoint succeeded; original save did not
    });
    assert_eq!(fs::read_to_string(&path).unwrap(), "# External version");
    assert!(
        rt.state.docs[1]
            .autosave_note
            .as_deref()
            .unwrap()
            .contains("File changed on disk")
    );
    drop(rt);

    let mut reopened = runtime(std::slice::from_ref(&path));
    enable_autosave(&mut reopened, &f.0);
    assert_eq!(reopened.state.docs.len(), 3);
    assert_eq!(reopened.state.docs[1].editor().text, "# External version");
    assert!(reopened.state.docs[2].path.is_none());
    assert_eq!(reopened.state.docs[2].editor().text, draft);
}

#[test]
fn exit_still_guards_changes_if_neither_an_original_nor_a_draft_can_be_written() {
    let mut rt = runtime(&[]);
    rt.update(|s, tx| {
        s.autosave = true; // intentionally no draft store, and the tab has no file path
        s.new_tab(tx);
    });
    settle(&mut rt);
    key(&mut rt, Key::Text("Keep these edits".into()));
    rt.update(|s, tx| s.request_exit(tx));
    settle(&mut rt);
    assert_eq!(rt.take_shell_request(), None);
    assert!(matches!(rt.state.pending_close, Some(Close::Window)));
    assert!(rt.state.docs[1].dirty());
}

#[test]
fn autosave_does_not_replace_a_read_only_file_even_with_a_writable_parent() {
    let f = Fixture::new();
    let path = f.file("Read only.md", "# Before");
    let previous = fs::metadata(&path).unwrap().permissions();
    let mut readonly = previous.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&path, readonly).unwrap();
    let mut rt = runtime(std::slice::from_ref(&path));
    enable_autosave(&mut rt, &f.0);
    edit(&mut rt, "X");
    rt.update(|s, _| {
        assert!(
            s.auto_commit(1),
            "read-only edit should still reach a local draft"
        );
    });
    assert_eq!(fs::read_to_string(&path).unwrap(), "# Before");
    assert!(
        rt.state.docs[1]
            .autosave_note
            .as_deref()
            .unwrap()
            .contains("marked read-only")
    );
    assert!(rt.state.docs[1].draft_key.is_some());
    fs::set_permissions(path, previous).unwrap();
}

#[test]
fn named_checkpoint_recovers_when_interrupted_between_journal_and_original_write() {
    use nomder_core::drafts::{Drafts, Snapshot};
    let f = Fixture::new();
    let file = f.file("Named draft.md", "# Previous");
    let (store, _) = Drafts::open(&f.0).unwrap();
    store
        .save(
            store.new_key(4),
            Snapshot {
                path: Some(&file),
                hint: "",
                saved: "# Previous",
                text: "# Recovered",
                bom: false,
                caret: 2,
            },
        )
        .unwrap();
    drop(store);
    let mut rt = runtime(&[]);
    rt.update(|s, _| {
        s.autosave = true;
        s.load_drafts_at(&f.0).unwrap();
        // Observe recovery before any frame can advance the real-time
        // autosave deadline. On slow hosts settle() may already write it.
        let d = &s.docs[1];
        assert_eq!(d.path.as_ref(), Some(&file));
        assert_eq!(d.editor().text, "# Recovered");
        assert_eq!(d.editor().focus, 2);
        assert!(d.dirty() && d.autosave_due.is_some());
        assert_eq!(fs::read_to_string(&file).unwrap(), "# Previous");
        assert!(s.flush_autosave());
    });
    assert_eq!(fs::read_to_string(file).unwrap(), "# Recovered");
    assert!(!rt.state.docs[1].dirty());
    assert!(rt.state.docs[1].draft_key.is_none());
}

#[test]
fn drag_tabs_slides_neighbors_then_commits_without_switching_documents() {
    let f = Fixture::new();
    let a = f.file("short.md", "# First");
    let b = f.file("a substantially wider tab.md", "# Second");
    let c = f.file("third.md", "# Third");
    let mut rt = runtime(&[a, b.clone(), c]);
    rt.click("select-2");
    settle(&mut rt);
    let (x, y) = rt.find("select-1").unwrap();
    let (other_x, _) = rt.find("select-2").unwrap();
    let target = other_x + 10.;
    rt.pointer_down(x, y);
    rt.pointer_move(target, y);
    rt.frame(1.0 / 60.0);
    let early = rt.find("select-2").unwrap().0;
    assert_eq!(open_ids(&rt), [0, 1, 2, 3]);
    settle(&mut rt);
    let late = rt.find("select-2").unwrap().0;
    assert!(
        late < other_x - 40. && late < early - 10.,
        "{other_x} -> {early} -> {late}"
    );
    let dragged_before_release = rt.find("select-1").unwrap().0;
    assert!((dragged_before_release - target).abs() < 2.);

    rt.pointer_up(target, y);
    rt.frame(1.0 / 60.0);
    let at_release = rt.find("select-1").unwrap().0;
    settle(&mut rt);
    let landed = rt.find("select-1").unwrap().0;
    assert_eq!(open_ids(&rt), [0, 2, 1, 3]);
    assert_eq!(active_path(&rt), Some(b.as_path()));
    assert!(
        landed > at_release + 10.,
        "{dragged_before_release} -> {at_release} -> {landed}"
    );
    expect_text(&rt, "Second");
}

#[test]
fn leaving_tab_strip_cancels_drop_and_close_remains_clickable_after_reorder() {
    let f = Fixture::new();
    let a = f.file("one.md", "# One");
    let b = f.file("two.md", "# Two");
    let mut rt = runtime(&[a.clone(), b]);
    settle(&mut rt);
    let (x, y) = rt.find("select-2").unwrap();
    let (target, _) = rt.find("select-1").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_move(target - 10., y);
    settle(&mut rt);
    rt.pointer_move(target - 10., y + 130.);
    rt.pointer_up(target - 10., y + 130.);
    settle(&mut rt);
    assert_eq!(open_ids(&rt), [0, 1, 2]);
    rt.pointer_down(x, y);
    rt.pointer_move(target - 10., y);
    key(&mut rt, Key::Escape);
    rt.pointer_up(target - 10., y);
    settle(&mut rt);
    assert_eq!(open_ids(&rt), [0, 1, 2], "Escape must cancel the drop");
    rt.pointer_down(x, y);
    rt.pointer_move(target - 10., y);
    rt.pointer_up(target - 10., y);
    settle(&mut rt);
    assert_eq!(open_ids(&rt), [0, 2, 1]);
    rt.click("close-2");
    settle(&mut rt);
    assert_eq!(open_ids(&rt), [0, 1]);
    assert_eq!(active_path(&rt), Some(a.as_path()));
}

#[test]
fn pin_buttons_and_menu_keep_tabs_in_two_reorder_groups() {
    let f = Fixture::new();
    let a = f.file("alpha.md", "# Alpha");
    let b = f.file("bravo.md", "# Bravo");
    let c = f.file("charlie.md", "# Charlie");
    let mut rt = runtime(&[a.clone(), b, c]);
    settle(&mut rt);

    let (x, y) = rt.find("select-1").unwrap();
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    settle(&mut rt);
    rt.click("tab-pin");
    settle(&mut rt);
    assert_eq!(open_ids(&rt), [1, 0, 2, 3]);
    assert_eq!(rt.state.docs[rt.state.active_index().unwrap()].id, 3);
    assert!(
        rt.find("pin-1").is_some(),
        "inactive pinned tab keeps its solid pin"
    );

    rt.click("pin-3");
    settle(&mut rt);
    assert_eq!(open_ids(&rt), [1, 3, 0, 2]);
    let (x, y) = rt.find("select-2").unwrap();
    let (target, _) = rt.find("select-1").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_move(target, y);
    rt.pointer_up(target, y);
    settle(&mut rt);
    assert_eq!(
        open_ids(&rt),
        [1, 3, 2, 0],
        "ordinary tab cannot enter the pinned group"
    );

    let (x, y) = rt.find("select-3").unwrap();
    let (target, _) = rt.find("select-1").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_move(target - 8., y);
    rt.pointer_up(target - 8., y);
    settle(&mut rt);
    assert_eq!(
        open_ids(&rt),
        [3, 1, 2, 0],
        "pinned tabs can reorder among themselves"
    );

    rt.click("pin-3");
    settle(&mut rt);
    assert_eq!(
        open_ids(&rt),
        [1, 3, 2, 0],
        "unpin moves to the front of ordinary tabs"
    );
    assert!(rt.state.docs[0].pinned);
    assert!(!rt.state.docs[1].pinned);
}

#[test]
fn holding_a_drag_at_the_tab_bar_edge_scrolls_to_more_tabs() {
    let f = Fixture::new();
    let paths: Vec<_> = (0..20)
        .map(|i| f.file(&format!("wide tab number {i:02}.md"), "# Overflow"))
        .collect();
    let mut rt = runtime(&paths);
    settle(&mut rt);
    let (x, y) = rt.find("select-1").unwrap();
    let viewport = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("tabs-scroll"))
        .unwrap()
        .rect;
    let edge = viewport[0] + viewport[2] - 3.;
    let before = rt.state.tab_drag.scroll_x();
    rt.pointer_down(x, y);
    rt.pointer_move(edge, y);
    for _ in 0..56 {
        rt.frame(1. / 60.);
    }
    assert!(rt.state.tab_drag.scroll_x() > before + 220.);
    rt.pointer_up(edge, y);
    settle(&mut rt);
    let position = open_ids(&rt).iter().position(|&id| id == 1).unwrap();
    assert!(position >= 6, "dragged tab reached only slot {position}");
}

#[test]
fn drag_stops_visually_at_the_other_pin_group() {
    let f = Fixture::new();
    let a = f.file("pinned.md", "# Pinned");
    let b = f.file("ordinary.md", "# Ordinary");
    let mut rt = runtime(&[a, b]);
    rt.update(|s, _| {
        assert!(s.set_tab_pinned(0, true));
        assert!(s.set_tab_pinned(1, true));
    });
    settle(&mut rt);
    let (from, y) = rt.find("select-1").unwrap();
    let (blocked, _) = rt.find("select-2").unwrap();
    rt.pointer_down(from, y);
    rt.pointer_move(blocked + 22., y);
    settle(&mut rt);
    assert!((rt.find("select-1").unwrap().0 - from).abs() < 1.);
    assert!((rt.find("select-2").unwrap().0 - blocked).abs() < 1.);
    expect_text(&rt, "Can't move out of pinned tabs. Unpin this tab first.");
    rt.pointer_up(blocked + 22., y);
    settle(&mut rt);
    assert_eq!(open_ids(&rt), [0, 1, 2]);
    expect_text(&rt, "Can't move out of pinned tabs. Unpin this tab first.");

    rt.pointer_down(blocked, y);
    rt.pointer_move(from - 12., y);
    settle(&mut rt);
    expect_text(&rt, "Can't move into pinned tabs. Pin this tab first.");
    rt.pointer_up(from - 12., y);
    settle(&mut rt);
    assert_eq!(open_ids(&rt), [0, 1, 2]);

    let (allowed, _) = rt.find("select-0").unwrap();
    rt.pointer_down(from, y);
    rt.pointer_move(allowed, y);
    rt.pointer_up(allowed, y);
    settle(&mut rt);
    assert_eq!(open_ids(&rt), [1, 0, 2]);
}

#[test]
fn drag_mouse_up_keeps_the_displayed_slot_across_small_release_jitter() {
    let f = Fixture::new();
    let a = f.file("short.md", "# First");
    let b = f.file("a long neighboring tag.md", "# Second");
    let mut rt = runtime(&[a, b]);
    settle(&mut rt);
    let (from, y) = rt.find("select-1").unwrap();
    let (neighbor, _) = rt.find("select-2").unwrap();
    let width = rt
        .elements()
        .iter()
        .find(|e| e.key.as_deref() == Some("tab-2"))
        .unwrap()
        .rect[2];
    let threshold = from + width * 0.5;
    rt.pointer_down(from, y);
    rt.pointer_move(threshold + 2., y);
    settle(&mut rt);
    assert!(rt.find("select-2").unwrap().0 < neighbor - 20.);
    rt.pointer_up(threshold - 2., y);
    settle(&mut rt);
    assert_eq!(open_ids(&rt), [0, 2, 1]);
}

fn long_rich_fixture() -> String {
    let mut md = String::new();
    for i in 0..360 {
        md.push_str(&format!(
            "## Section {i:03}\n\nThe local preview should preserve **formatting**, wrapping, and text. \
             Each hidden section remains part of the same document and can be selected.\n\n\
             | Stage | Value |\n| --- | --- |\n| Alpha | 23 |\n\n"
        ));
    }
    md.push_str("# Last section\n\n**OMEGA-UNIQUE**\n\n");
    md
}

#[test]
fn long_preview_mounts_only_nearby_rows_and_find_reveals_formatted_tail() {
    let f = Fixture::new();
    let doc = f.file("long.md", &long_rich_fixture());
    let mut rt = runtime(&[doc]);
    settle(&mut rt);
    assert!(rt.find("vblocks").is_some());
    let d = &rt.state.docs[1];
    assert!(d.large.is_none(), "full rich document, not a page");
    assert!(d.blocks.len() > 900);
    assert!(rt.find("heading-1-360").is_none());
    expect_text(&rt, "Section 000");
    chord(&mut rt, 'f', false);
    key(&mut rt, Key::Text("OMEGA-UNIQUE".into()));
    settle(&mut rt);
    rt.click("next");
    for _ in 0..4 {
        settle(&mut rt);
    }
    assert!(
        rt.find("md-mark-0").is_some(),
        "offscreen hit did not mount"
    );
    expect_text(&rt, "OMEGA-UNIQUE");
    assert!(
        rt.find("heading-1-0").is_none(),
        "offscreen leading row must unmount"
    );
}

#[test]
fn long_outline_mounts_an_offscreen_heading_without_opening_all_outline_rows() {
    let f = Fixture::new();
    let mut rt = runtime(&[f.file("outline-long.md", &long_rich_fixture())]);
    rt.update(|s, _: &mut rune::Tx| s.outline = true);
    settle(&mut rt);
    assert!(rt.find("toc-1-0").is_some());
    assert!(rt.find("toc-1-360").is_none());
    rt.update(|_, tx| tx.scroll_into_view_in("outline-scroll-1", "outline-row-360"));
    for _ in 0..4 {
        settle(&mut rt);
    }
    rt.click("toc-1-360");
    for _ in 0..4 {
        settle(&mut rt);
    }
    assert!(
        rt.find("heading-1-360").is_some(),
        "outline did not reveal the distant heading"
    );
}

#[test]
fn windowed_split_scroll_remains_bidirectional_without_echo() {
    let f = Fixture::new();
    let mut rt = runtime(&[f.file("split-long.md", &long_rich_fixture())]);
    rt.click("mode-split");
    settle(&mut rt);
    assert!(rt.find("vblocks").is_some());
    let offsets = |rt: &Runtime<State>| {
        ["editor-scroll-1", "scroll-1"].map(|key| rt.scroll_offset_f64(key).unwrap().1)
    };
    let wheel = |rt: &mut Runtime<State>, key, dy| {
        let (x, y) = rt.find(key).unwrap();
        rt.wheel(x, y, dy);
        for _ in 0..3 {
            settle(rt);
        }
    };
    let start = offsets(&rt);
    wheel(&mut rt, "editor-scroll-1", -1700.);
    let after_editor = offsets(&rt);
    assert!(
        after_editor[0] > start[0] + 50. && after_editor[1] > start[1] + 50.,
        "source wheel did not drive lazy preview: {start:?} -> {after_editor:?}"
    );
    wheel(&mut rt, "scroll-1", 500.);
    let after_preview = offsets(&rt);
    assert!(
        after_preview[0] < after_editor[0] - 10. && after_preview[1] < after_editor[1] - 10.,
        "preview wheel did not drive source: {after_editor:?} -> {after_preview:?}"
    );
    for _ in 0..3 {
        settle(&mut rt);
    }
    assert_eq!(after_preview, offsets(&rt));
}

#[test]
fn fifteen_mib_find_reveals_eight_matches_using_f3_and_wraps() {
    let fixture = Fixture::new();
    let mut markdown = String::with_capacity(15 << 20);
    let filler = "Plain paragraph with documentation text, symbols and spacing. ".repeat(24) + "\n\n";
    for n in 1..=8 {
        markdown.push_str(&format!("\n\n## P0 target {n}\n\n**verifyfind** at target {n}\n\n"));
        while markdown.len() + filler.len() < n * (15 << 20) / 8 {
            markdown.push_str(&filler);
        }
    }
    markdown.extend(std::iter::repeat_n(' ', (15 << 20) - markdown.len()));
    let mut rt = runtime(&[fixture.file("fifteen.md", &markdown)]);
    settle(&mut rt);
    drop(markdown);
    assert!(rt.state.docs[rt.state.active_index().unwrap()].large.is_none());
    assert!(rt.find("vblocks").is_some());
    chord(&mut rt, 'f', false);
    key(&mut rt, Key::Text("verifyfind".into()));
    await_exact_find_count(&mut rt, "verifyfind", "8");
    expect_text(&rt, "8");
    for (n, backward) in (0..8)
        .chain(std::iter::once(0))
        .map(|n| (n, false))
        .chain([(7, true), (6, true), (7, false)])
    {
        rt.key(KeyEvent {
            key: Key::Function(3),
            mods: Mods {
                shift: backward,
                ..Mods::NONE
            },
        });
        rt.frame(1. / 60.);
        assert_eq!(rt.state.search_index, Some(n));
        let mark = format!("md-mark-{n}");
        for _ in 0..24 {
            if rt.find(&mark).is_some_and(|(_, y)| (78.0..522.).contains(&y)) {
                break;
            }
            rt.frame(1. / 60.);
        }
        assert!(
            rt.find(&mark).is_some_and(|(_, y)| (78.0..522.).contains(&y)),
            "F3 should mount the expected visible highlight {mark}"
        );
    }
}

#[test]
fn external_preview_reload_preserves_the_existing_viewport_offset() {
    use std::collections::HashSet;
    let f = Fixture::new();
    let sample =
        "# First\n\n".to_owned() + &"One long reading paragraph for testing.\n\n".repeat(200);
    let path = f.file("watch-preview.md", &sample);
    let mut rt = runtime(std::slice::from_ref(&path));
    let (x, y) = rt.find("scroll-1").unwrap();
    rt.wheel(x, y, -1070.);
    for _ in 0..3 {
        settle(&mut rt);
    }
    let before = rt.scroll_offset_f64("scroll-1").unwrap().1;
    assert!(before > 700.0);
    let edited = sample.replacen("# First", "# Third", 1);
    fs::write(&path, &edited).unwrap();
    rt.update(|s, _| assert!(s.refresh_watched(&HashSet::from([path]))));
    settle(&mut rt);
    assert_eq!(rt.state.docs[1].editor().text, edited);
    let after = rt.scroll_offset_f64("scroll-1").unwrap().1;
    assert!(
        (after - before).abs() < 2.0,
        "viewport moved: {before} -> {after}"
    );
}

#[test]
fn adaptive_plain_preview_records_width_without_an_extra_root_view() {
    let f = Fixture::new();
    let path = f.file(
        "plain-width.md",
        "# Plain preview probe\n\nA literal | separator.\n\n```rust\nlet separator = '|';\n```\n",
    );
    let mut rt = runtime(&[]);
    rt.check_live_only(false);
    settle(&mut rt);
    let before = rt.present_view_commits();
    rt.drop_files(vec![path.clone()], Some((410., 210.)));
    settle(&mut rt);
    expect_text(&rt, "Plain preview probe");
    assert_eq!(active_path(&rt), Some(path.as_path()));
    let doc = rt.state.active_doc().unwrap();
    let key = format!("scroll-{}", doc.id);
    let viewport = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key.as_str()))
        .expect("mounted preview viewport");
    let width = (viewport.rect[2] - 32.).floor() as u32; // 16-point padding per side (#149)
    assert_eq!(width, 925, "focused reading reserves no left workspace width");
    assert_eq!(doc.reading_position.body_widths[0], Some(width));
    assert_eq!(rt.present_view_commits() - before, 1);
}

#[test]
fn adaptive_split_table_select_copy_preserves_full_cells_and_unmounted_rows() {
    use std::fmt::Write as _;
    let f = Fixture::new();
    let mut source = "# Copy test\n\n| ID | Description | Count |\n| --- | --- | ---: |\n".to_owned();
    let wrapped = "一段需要在狭窄预览里换行的说明文字 ".repeat(11) + "wrap tail";
    writeln!(source, "| first | {wrapped} | 137 |").unwrap();
    for i in 2..=104 {
        writeln!(source, "| row-{i:03} | value-{i:03} | {i} |").unwrap();
    }
    source.push_str("\n");
    source.push_str(&"A long copy selection through sections.\n\n".repeat(1900));
    source.push_str("Unmounted document tail\n");
    let path = f.file("large-copy.md", &source);
    let mut rt = runtime(std::slice::from_ref(&path));
    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);
    rt.click("mode-split");
    settle(&mut rt);
    let doc = rt.state.active_doc().unwrap();
    assert!(doc.preview_key().is_some(), "fixture must exercise the windowed preview renderer");
    assert!(rt.elements().iter().all(|el| el.text.as_deref() != Some("row-104")));
    let doc_key = doc.key();
    rt.update(|_, tx| {
        tx.focus("scroll-1", false);
        tx.select_all_text(doc_key);
    });
    settle(&mut rt);
    chord(&mut rt, 'c', false);
    let content = board.content().expect("preview copied");
    let copied = content.text();
    assert!(copied.contains("wrap tail\t137"));
    assert!(copied.contains("row-104\tvalue-104\t104"));
    assert!(copied.contains("Unmounted document tail"));
    assert_eq!(fs::read_to_string(path).unwrap(), source);
}

#[test]
fn adaptive_find_mounts_exact_deep_table_rows_in_both_directions() {
    use nomder_core::preview_style::{Store, Style};
    use rune_kit::Markdown;
    use std::fmt::Write as _;
    const PHRASE: &str = "Shared Knot Marker";
    let f = Fixture::new();
    let mut source = String::from("# Distinct table targets\n\n");
    let mut starts = Vec::new();
    for label in ['A', 'B'] {
        starts.push(source.len());
        source.push_str("| Row | Description | Count |\n| --- | --- | ---: |\n");
        for i in 0..104 {
            let body = if i == 57 { PHRASE } else { "A routine entry." };
            let detail = if i % 7 == 0 { "窄栏断行文字，必须正确保留源部位。 ".repeat(6) } else { String::new() };
            writeln!(source, "| Table-{label}-Row-{i:03} | {detail}{body} | {i} |").unwrap();
        }
        source.push_str("\n");
        for i in 0..25 {
            writeln!(source, "## Table {label} spacer {i}\n\n{}\n", "A paragraph of independent words and not a target. ".repeat(45)).unwrap();
        }
    }
    let path = f.file("deep-find.md", &source);
    let source_bytes: Vec<_> = source.match_indices(PHRASE).map(|(ix, _)| ix).collect();
    assert_eq!(source_bytes.len(), 2);
    for style in [Style::Nomder, Style::GitHub] {
        let mut rt = runtime(std::slice::from_ref(&path));
        rt.check_live_only(false);
        rt.state.preview_style = Store::load(f.0.join("deep-find-style"));
        rt.update(|s, _| s.preview_style.choose(style).unwrap());
        rt.click("mode-split");
        settle(&mut rt);
        chord(&mut rt, 'f', false);
        key(&mut rt, Key::Text(PHRASE.to_owned()));
        await_exact_find_count(&mut rt, PHRASE, "2");
        assert!(rt.elements().iter().any(|el| {
            el.key.as_deref() == Some("find-count") && el.text.as_deref() == Some("2")
        }), "{style:?}");
        let doc = rt.state.active_doc().unwrap();
        let key_revision = doc.preview_key().expect("windowed preview");
        let dialect = crate::ui::preview::dialect();
        for (&at, &start) in source_bytes.iter().zip(&starts) {
            let i = doc.blocks.partition_point(|&block_start| block_start <= at) - 1;
            assert_eq!(doc.blocks[i], start);
            assert_eq!(Markdown::cached_windowed_table_body_row(doc.preview_source(), key_revision, dialect, start, at), Some(57));
        }
        assert_eq!(
            Markdown::cached_windowed_table_body_row(doc.preview_source(), key_revision, dialect, starts[0], source_bytes[1]),
            None, "the row mapping must not accept a match from a different table"
        );
        for (index, reverse, label) in [(0, false, "A"), (1, false, "B"), (0, true, "A")] {
            rt.key(KeyEvent { key: Key::Function(3), mods: Mods { shift: reverse, ..Mods::NONE } });
            settle(&mut rt);
            assert_eq!(rt.state.search_index, Some(index));
            let elements = rt.elements();
            let viewport = elements.iter().find(|e| e.key.as_deref() == Some("scroll-1")).unwrap();
            let [sx, sy, sw, sh] = viewport.rect;
            let visible = |e: &rune::ElementInfo| {
                let [x, y, w, h] = e.rect;
                !e.exiting && e.opacity > 0.5 && e.path.starts_with(&format!("{}/", viewport.path))
                    && w > 0. && h > 0. && x < sx+sw && x+w > sx && y < sy+sh && y+h > sy
            };
            let mark = Markdown::highlight_key(index);
            assert!(elements.iter().any(|e| e.key.as_deref() == Some(mark.as_str()) && visible(e)),
                "{style:?} F3 reverse={reverse}: match {index} must be in the actual viewport");
            let id = format!("Table-{label}-Row-057");
            assert!(elements.iter().any(|e| e.text.as_ref().is_some_and(|s| s.contains(&id)) && visible(e)),
                "{style:?} must navigate to the matching table, not a different table with the same row index");
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), source);
    }
}

#[test]
fn windowed_find_reuses_or_falls_back_without_stale_offsets_after_tab_and_reload() {
    use rune_kit::markdown::{self, Case};
    let f = Fixture::new();
    let filler = "One paragraph with technical documentation and source ranges.\n\n".repeat(1600);
    let a = f.file("A.md", &format!("# First\n\n**TOKEN-A** [label](#link)\n\n{filler}"));
    let b = f.file("B.md", &format!("# Other\n\nINDIGO\n\n{filler}"));
    let mut rt = runtime(&[a.clone(), b]);
    settle(&mut rt);
    assert!(rt.state.docs[2].preview_key().is_some());
    rt.click("select-1");
    settle(&mut rt);
    chord(&mut rt, 'f', false);
    key(&mut rt, Key::Text("token-a".into()));
    settle(&mut rt);
    expect_text(&rt, "1");
    key(&mut rt, Key::Function(3));
    assert_eq!(rt.state.search_index, Some(0));

    chord(&mut rt, 'a', false);
    key(&mut rt, Key::Text("label".into()));
    key(&mut rt, Key::Function(3));
    settle(&mut rt);
    assert_eq!(rt.state.query.text, "label");
    expect_text(&rt, "1");
    assert_eq!(rt.state.search_index, Some(0), "poll must not reset a new navigation step");

    rt.click("select-2");
    settle(&mut rt);
    expect_text(&rt, "0");
    assert!(rt.state.search_index.is_none());
    rt.click("select-1");
    settle(&mut rt);
    expect_text(&rt, "1");
    let before = rt.state.docs[1].preview_key().unwrap();
    fs::write(&a, format!("# First\n\n**TOKEN-B** [value](#link)\n\n{filler}")).unwrap();
    chord(&mut rt, 'r', false);
    settle(&mut rt);
    expect_text(&rt, "0");
    let doc = &rt.state.docs[1];
    let after = doc.preview_key().unwrap();
    assert_eq!(before.source_id, after.source_id);
    assert_eq!(before.len, after.len);
    assert_ne!(before.epoch, after.epoch);
    let src = doc.preview_source();
    for query in ["token-b", "label", "value", "link"] {
        assert_eq!(*rt.state.preview_search.hits(doc, query, Default::default()),
                   markdown::find(src, query, Case::Insensitive));
    }
    rt.click("close-find");
    settle(&mut rt);
    assert!(!rt.state.find_open && rt.state.query.text.is_empty());
    assert!(rt.state.search_index.is_none());
}

#[test]
fn preview_keys_do_not_collide_across_equal_sized_tabs_in_distinct_states() {
    use crate::workspace::Document;
    let sample = "A lot of indexed body block text.\n\n".repeat(2200);
    let a = Document::new(9, None, sample.clone(), None, sample.len() as u64);
    let b = Document::new(9, None, sample.clone(), None, sample.len() as u64);
    let x = a.preview_key().expect("windowed fixture");
    let y = b.preview_key().expect("windowed fixture");
    assert_eq!((x.epoch,x.len),(y.epoch,y.len));
    assert_ne!(x.source_id,y.source_id);
}

#[test]
fn windowed_find_matches_ordinary_rendered_search_for_math_fences_and_tables() {
    use rune_kit::markdown::{self, Case};
    let f = Fixture::new();
    let rich = "# Visible header\n\nInline $x+y$ and a **highlight**.\n\n\x60\x60\x60mermaid\ngraph LR\n  A --> B\n\x60\x60\x60\n\n| Name | Reading |\n| --- | --- |\n| value | visible |\n\n";
    let tail = "A full paragraph with line breaks.\n\n".repeat(2200);
    let mut rt = runtime(&[f.file("rich.md", &format!("{rich}{tail}"))]);
    settle(&mut rt);
    let doc = rt.state.active_doc().unwrap();
    assert!(doc.preview_key().is_some());
    for match_text in ["Visible", "highlight", "x+y", "A --> B", "value", "missing"] {
        assert_eq!(
            *rt.state.preview_search.hits(doc, match_text, Default::default()),
            markdown::find(doc.preview_source(), match_text, Case::Insensitive),
            "{match_text:?} must preserve default rendered-text search semantics"
        );
    }
}

#[test]
fn preview_code_copy_pointer_keyboard_and_confirmation_are_block_local() {
    let f = Fixture::new();
    let p = f.file("code.md", "# Copy example\r\n\r\n\x60\x60\x60rust\r\n    first();\r\n\r\n    second();\r\n\x60\x60\x60\r\n\r\n\x60\x60\x60diff\r\n+third\r\n\x60\x60\x60");
    let other = f.file("other.md", "\x60\x60\x60\nother\n\x60\x60\x60");
    let mut rt = runtime(&[p, other]);
    rt.click("select-1");
    settle(&mut rt);
    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);
    let k = "copy-code-1-0";
    let diff = "copy-diff-1-0";
    assert_eq!(rt.elements().into_iter().filter(|e| {
        e.key.as_deref().is_some_and(|key| key.starts_with("copy-code-") || key.starts_with("copy-diff-"))
    }).count(), 2, "heading/prose must not get a code button");
    let surface = "copy-frame-code-1-0";
    let rect = rt.presented(surface).unwrap().0;
    let (_, hidden) = rt.presented(k).unwrap();
    assert!(hidden < 0.1, "resting copy button was painted: {hidden}");
    rt.pointer_move(rect[0] + 38., rect[1] + 10.);
    settle(&mut rt);
    assert_eq!(rt.presented(surface).unwrap().0, rect, "hover must not reflow");
    assert!(rt.presented(k).unwrap().1 > 0.9, "hover should paint the copy button");
    rt.click(k);
    settle(&mut rt);
    assert_eq!(board.content().unwrap().text(), "    first();\r\n\r\n    second();\r\n");
    assert!(rt.find_by_role("button", "Copied").is_ok());
    assert!(rt.find_by_role("button", "Copy to clipboard").is_ok(), "diff remains idle");

    // Focusing the native button is possible even when the mouse is elsewhere.
    rt.pointer_move(900., 50.);
    rt.update(|_, tx| tx.focus(diff, true));
    settle(&mut rt);
    assert!(rt.presented(diff).unwrap().1 > 0.9);
    key(&mut rt, Key::Enter);
    settle(&mut rt);
    assert_eq!(board.content().unwrap().text(), "+third\r\n");

    rt.click("select-2");
    settle(&mut rt);
    assert!(rt.find_by_role("button", "Copied").is_err());
    assert!(rt.find("copy-code-2-0").is_some());
    rt.click("mode-split");
    settle(&mut rt);
    let frame = "copy-frame-code-2-0";
    let p = rt.presented(frame).unwrap().0;
    rt.pointer_move(p[0] + 30., p[1] + 9.);
    settle(&mut rt);
    rt.click("copy-code-2-0");
    settle(&mut rt);
    assert_eq!(board.content().unwrap().text(), "other\n");
    for _ in 0..7 { settle(&mut rt); }
    assert!(rt.find_by_role("button", "Copied").is_err());
    assert!(rt.find("input").is_some());
}

#[test]
fn windowed_code_copy_uses_global_frame_identity_after_find_mounts_tail() {
    let f = Fixture::new();
    let mut source = String::from("\x60\x60\x60txt\nonly first\n\x60\x60\x60\n\n");
    for i in 0..640 {
        source.push_str(&format!("## Section {i}\n\n{}\n\n", "body content ".repeat(12)));
    }
    source.push_str("\x60\x60\x60txt\n  copied-omega-visible\n\n  exact tail\n\x60\x60\x60\n");
    let mut rt = runtime(&[f.file("long-code.md", &source)]);
    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);
    settle(&mut rt);
    assert!(rt.find("vblocks").is_some());
    assert!(rt.find("copy-code-1-1").is_none());
    chord(&mut rt, 'f', false);
    key(&mut rt, Key::Text("copied-omega-visible".into()));
    settle(&mut rt);
    rt.click("next");
    for _ in 0..5 { settle(&mut rt); }
    assert!(rt.find("copy-frame-code-1-1").is_some());
    let p = rt.presented("copy-frame-code-1-1").unwrap().0;
    // A toolkit hover can commit its chrome independently. It must not
    // recreate the Markdown code-frame bodies in the virtual preview.
    let previous = crate::ui::code_copy::frame_builds();
    rt.pointer_move(p[0] + 32., p[1] + 8.);
    settle(&mut rt);
    assert_eq!(crate::ui::code_copy::frame_builds(), previous, "a copy hover must not rebuild code frames");
    assert!(rt.presented("copy-code-1-1").unwrap().1 > 0.9);
    rt.click("copy-code-1-1");
    settle(&mut rt);
    assert_eq!(board.content().unwrap().text(), "  copied-omega-visible\n\n  exact tail\n");
}

#[test]
fn hovering_copy_button_and_pressing_it_preserve_existing_preview_selection() {
    let f = Fixture::new();
    let source = "\x60\x60\x60txt\nalpha bravo charlie delta\nmore code\n\x60\x60\x60\n";
    let mut rt = runtime(&[f.file("selection-code.md", source)]);
    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);
    settle(&mut rt);
    let code = rt.elements().into_iter().find(|e| {
        e.text.as_deref().is_some_and(|t| t.contains("alpha bravo charlie delta"))
    }).unwrap();
    let (x,y) = (code.rect[0]+1.,code.rect[1]+6.);
    rt.pointer_down(x,y);
    rt.pointer_move(x+41.,y);
    rt.pointer_up(x+41.,y);
    settle(&mut rt);
    chord(&mut rt,'c',false);
    let selected = board.content().expect("preview selection").text().to_string();
    assert!(!selected.is_empty() && selected != "alpha bravo charlie delta\nmore code\n");
    let p = rt.presented("copy-frame-code-1-0").unwrap().0;
    rt.pointer_move(p[0]+42.,p[1]+9.);
    settle(&mut rt);
    rt.click("copy-code-1-0");
    settle(&mut rt);
    assert_eq!(board.content().unwrap().text(),"alpha bravo charlie delta\nmore code\n");
    chord(&mut rt,'c',false);
    assert_eq!(board.content().unwrap().text(),selected,"copy icon must not discard the existing selection");
}
#[test]
fn switching_tabs_restores_independent_preview_reading_positions() {
    let f = Fixture::new();
    let doc = |name: &str, count| {
        (0..count)
            .map(|i| {
                format!(
                    "## {name} {i:04}\n\n{sentence}\n\n",
                    sentence = "Long document row with some more detail."
                )
            })
            .collect::<String>()
    };
    let a = f.file("alpha.md", &doc("Alpha", 110));
    let b = f.file("bravo.md", &doc("Bravo", 190));
    let c = f.file("charlie.md", &doc("Charlie", 1600));
    let mut rt = runtime(&[a.clone(), b, c]);
    settle(&mut rt);
    let mut positions = Vec::new();
    for (id, distance) in [(1, 830.), (2, 1350.), (3, 2170.)] {
        rt.click(&format!("select-{id}"));
        settle(&mut rt);
        let viewport = format!("scroll-{id}");
        let (x, y) = rt.find(&viewport).unwrap();
        assert_eq!(rt.find("vblocks").is_some(), id == 3);
        rt.wheel(x, y, -distance);
        for _ in 0..3 {
            settle(&mut rt);
        }
        let offset = rt.scroll_offset_f64(&viewport).unwrap().1;
        assert!(offset > f64::from(distance) * 0.8);
        positions.push((id, offset));
    }
    for _ in 0..2 {
        for &(id, want) in &positions {
            rt.click(&format!("select-{id}"));
            for _ in 0..3 {
                settle(&mut rt);
            }
            let got = rt.scroll_offset_f64(&format!("scroll-{id}")).unwrap().1;
            assert!(
                (got - want).abs() < 3.,
                "tab {id}: expected {want}, got {got}"
            );
        }
    }
    // Reload an inactive document with a smaller value and don't move Charlie.
    fs::write(&a, "# Replaced with a short note").unwrap();
    rt.update(|s, _| {
        assert!(s.refresh_watched(&std::collections::HashSet::from([a])));
    });
    settle(&mut rt);
    assert!((rt.scroll_offset_f64("scroll-3").unwrap().1 - positions[2].1).abs() < 3.);
    rt.click("select-1");
    settle(&mut rt);
    assert_eq!(rt.scroll_offset_f64("scroll-1").unwrap().1, 0.);
}

#[test]
fn paging_keeps_only_the_current_page_reading_position_and_split_does_not_echo() {
    let f = Fixture::new();
    let para = "A moderately sized ordinary paragraph with some separating padding and enough words to wrap naturally across the screen.\n\n";
    let normal = f.file("split.md", &para.repeat(110));
    let large = f.file("paged.md", &para.repeat((17 << 20) / para.len()));
    let mut rt = runtime(&[normal, large]);
    rt.click("select-1");
    rt.click("mode-split");
    settle(&mut rt);
    let (x, y) = rt.find("scroll-1").unwrap();
    rt.wheel(x, y, -510.);
    for _ in 0..4 {
        settle(&mut rt);
    }
    let split = rt.scroll_offset_f64("scroll-1").unwrap().1;
    assert!(split > 100.);
    rt.click("select-2");
    settle(&mut rt);
    assert!(rt.state.docs[2].large.is_some());
    let (x, y) = rt.find("scroll-2").unwrap();
    rt.wheel(x, y, -450.);
    for _ in 0..4 {
        settle(&mut rt);
    }
    let paged = rt.scroll_offset_f64("scroll-2").unwrap().1;
    assert!(paged > 100.);
    rt.click("select-1");
    for _ in 0..4 {
        settle(&mut rt);
    }
    assert!((rt.scroll_offset_f64("scroll-1").unwrap().1 - split).abs() < 3.);
    let editor = rt.scroll_offset_f64("editor-scroll-1").unwrap().1;
    for _ in 0..4 {
        settle(&mut rt);
    }
    assert!((rt.scroll_offset_f64("editor-scroll-1").unwrap().1 - editor).abs() < 0.01);
    rt.click("select-2");
    for _ in 0..4 {
        settle(&mut rt);
    }
    assert!((rt.scroll_offset_f64("scroll-2").unwrap().1 - paged).abs() < 3.);
}

#[test]
fn reading_position_survives_a_github_preview_style_change_on_another_tab() {
    use nomder_core::preview_style::{Store, Style};
    let f = Fixture::new();
    let long = "# Reading target\n\nA wordy line with multiple phrases.\n\n".repeat(200);
    let a = f.file("reading-target.md", &long);
    let b = f.file("short-other.md", "# Short");
    let mut rt = runtime(&[a, b]);
    rt.state.preview_style = Store::load(f.0.join("style.conf"));
    rt.click("select-1");
    settle(&mut rt);
    let (x, y) = rt.find("scroll-1").unwrap();
    rt.wheel(x, y, -900.);
    for _ in 0..3 { settle(&mut rt); }
    let before = rt.state.docs[1].reading_position.snapshot.as_ref().unwrap().position;
    assert!(before.offset[1] > 600.);
    rt.click("select-2");
    settle(&mut rt);
    rt.update(|s, _| s.preview_style.choose(Style::GitHub).unwrap());
    settle(&mut rt);
    rt.click("select-1");
    for _ in 0..3 { settle(&mut rt); }
    let snapshot = rt.state.docs[1].reading_position.snapshot.as_ref().unwrap();
    assert!(matches!(
        snapshot.layout,
        crate::workspace::PreviewLayout::Markdown {
            github: true,
            split: false,
        }
    ));
    let after = snapshot.position;
    assert!(after.offset[1] > 600.);
    assert!((before.offset[1] / before.max[1] - after.offset[1] / after.max[1]).abs() < 0.01);
}

#[test]
fn restart_restores_ordinary_virtual_split_and_late_disk_page() {
    use nomder_core::session::Session;
    let f = Fixture::new();
    let files = [
        f.file(
            "ordinary.md",
            &"A published long note to read.\n\n".repeat(130),
        ),
        f.file(
            "virtual-split.md",
            &"A long split preview with stable source rows.\n\n".repeat(2_400),
        ),
        f.file(
            "far-page.md",
            &"A long document for reading from disk, page by page.\n\n".repeat(350_000),
        ),
    ];
    let session = f.0.join("restart-session");
    let mut rt = runtime(&files);
    rt.state.session = Session::load(session.clone());
    let mut offsets = [0.; 3];
    let mut page = 0;
    for (i, path) in files.iter().enumerate() {
        let id = rt
            .state
            .docs
            .iter()
            .find(|d| d.path.as_ref() == Some(path))
            .unwrap()
            .id;
        rt.click(&format!("select-{id}"));
        settle(&mut rt);
        if i == 1 {
            rt.click("mode-split");
            settle(&mut rt);
            assert!(rt.find("vblocks").is_some());
        }
        if i == 2 {
            for _ in 0..80 {
                if rt
                    .state
                    .active_doc()
                    .unwrap()
                    .large
                    .as_ref()
                    .unwrap()
                    .worker
                    .is_none()
                {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(15));
                settle(&mut rt);
            }
            page = rt
                .state
                .active_doc()
                .unwrap()
                .large
                .as_ref()
                .unwrap()
                .pages
                .len()
                - 1;
            assert!(page > 400);
            rt.update(|s, tx| s.go_to_page(Some(page), tx));
            settle(&mut rt);
        }
        let key = format!("scroll-{id}");
        let (x, y) = rt.find(&key).unwrap();
        rt.wheel(x, y, -(350. + i as f32 * 270.));
        for _ in 0..3 {
            settle(&mut rt);
        }
        offsets[i] = rt.scroll_offset_f64(&key).unwrap().1;
        assert!(offsets[i] > 200.);
    }
    rt.state.persist_session();
    let saved = Session::load(session.clone());
    assert_eq!(saved.snapshot().tabs().len(), 3);
    assert_eq!(saved.snapshot().active(), Some(2));
    assert!(saved.snapshot().tabs()[1].reading.unwrap().anchor.is_some());
    assert!(
        saved.snapshot().tabs()[2]
            .reading
            .unwrap()
            .page_start
            .unwrap()
            > 16 << 20
    );
    drop(rt);

    let mut after = runtime(&[]);
    after.update(|s, _| {
        s.session = Session::load(session.clone());
        s.restore_session();
        // Preserve the original pre-exit fixture for the replaced-file check.
        s.session = Session::default();
    });
    assert_eq!(active_path(&after), Some(files[2].as_path()));
    assert_eq!(
        after
            .state
            .active_doc()
            .unwrap()
            .large
            .as_ref()
            .unwrap()
            .current,
        0
    );
    for _ in 0..100 {
        settle(&mut after);
        if after
            .state
            .active_doc()
            .unwrap()
            .reading_position
            .session
            .is_none()
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    assert_eq!(
        after
            .state
            .active_doc()
            .unwrap()
            .large
            .as_ref()
            .unwrap()
            .current,
        page - 1
    );
    for i in [2, 0, 1] {
        let id = after
            .state
            .docs
            .iter()
            .find(|d| d.path.as_ref() == Some(&files[i]))
            .unwrap()
            .id;
        after.click(&format!("select-{id}"));
        for _ in 0..5 {
            settle(&mut after);
        }
        let got = after.scroll_offset_f64(&format!("scroll-{id}")).unwrap().1;
        assert!(
            (got - offsets[i]).abs() < 3.,
            "restart tab {i} expected {} got {got}",
            offsets[i]
        );
    }
    let d = after.state.active_doc().unwrap();
    assert!(d.mode == Mode::Split);
    let editor_key = format!("editor-scroll-{}", d.id);
    let editor = after.scroll_offset_f64(&editor_key).unwrap().1;
    for _ in 0..5 {
        settle(&mut after);
    }
    assert!((after.scroll_offset_f64(&editor_key).unwrap().1 - editor).abs() < 0.1);

    fs::write(&files[2], "# A different, short file").unwrap();
    let mut replacement = runtime(&[]);
    replacement.update(|s, _| {
        s.session = Session::load(session);
        s.restore_session();
    });
    for _ in 0..5 {
        settle(&mut replacement);
    }
    assert_eq!(active_path(&replacement), Some(files[2].as_path()));
    let d = replacement.state.active_doc().unwrap();
    assert!(d.large.is_none());
    assert_eq!(
        replacement
            .scroll_offset_f64(&format!("scroll-{}", d.id))
            .unwrap()
            .1,
        0.
    );
}

#[test]
fn restart_restores_reading_in_a_recovered_untitled_split_draft() {
    use nomder_core::session::{Session, Target};
    let f = Fixture::new();
    let session = f.0.join("session");
    let text = "# Draft notes\n\nText kept in the existing recovery file.\n\n".repeat(200);
    let mut rt = runtime(&[]);
    enable_autosave(&mut rt, &f.0);
    rt.state.session = Session::load(session.clone());
    crate::menu_tests::more(&mut rt, "new");
    rt.update(|s, tx| {
        let d = s.active_doc_mut().unwrap();
        d.editor_mut().text = text.clone();
        d.editor_mut().set_caret(25);
        d.sync_mode(Mode::Split);
        d.autosave_due = Some(std::time::Instant::now());
        assert!(s.poll_autosave(tx));
    });
    settle(&mut rt);
    let (x, y) = rt.find("scroll-1").unwrap();
    rt.wheel(x, y, -550.);
    for _ in 0..3 {
        settle(&mut rt);
    }
    let read_at = rt.scroll_offset_f64("scroll-1").unwrap().1;
    let caret = rt.state.active_doc().unwrap().editor().focus;
    assert!(read_at > 400.);
    rt.state.persist_session();
    let stored = Session::load(session.clone());
    assert!(matches!(
        stored.snapshot().tabs()[0].target,
        Target::Untitled(_)
    ));
    assert!(stored.snapshot().tabs()[0].reading.is_some());
    drop(rt);
    let mut recovered = runtime(&[]);
    recovered.update(|s, _| {
        s.session = Session::load(session);
        s.load_drafts_at(&f.0).unwrap();
        s.restore_session();
    });
    for _ in 0..5 {
        settle(&mut recovered);
    }
    let d = recovered.state.active_doc().unwrap();
    assert_eq!(d.editor().text, text);
    assert_eq!(d.editor().focus, caret);
    assert!(d.mode == Mode::Split && d.path.is_none());
    let got = recovered
        .scroll_offset_f64(&format!("scroll-{}", d.id))
        .unwrap()
        .1;
    assert!(
        (got - read_at).abs() < 3.,
        "draft preview: {read_at} -> {got}"
    );
}

#[test]
fn preview_shows_raw_html_as_text_and_keeps_code_urls_clickable() {
    let f = Fixture::new();
    let a = f.file(
        "dialect.md",
        "Replace <name> with **it**.\n\nRun `curl https://example.org/install`.\n",
    );
    let mut rt = runtime(&[a]);
    settle(&mut rt);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref().is_some_and(|t| t.contains("<name>"))),
        "raw HTML should remain visible as text"
    );
    let elt = rt
        .elements()
        .into_iter()
        .filter(|e| e.text.as_deref().is_some_and(|t| t.contains("https://example.org/install")))
        .min_by(|a, b| a.rect[2].total_cmp(&b.rect[2]))
        .expect("inline code URL");
    rt.pointer_down(elt.rect[0] + elt.rect[2] * 0.7, elt.rect[1] + elt.rect[3] / 2.);
    rt.pointer_up(elt.rect[0] + elt.rect[2] * 0.7, elt.rect[1] + elt.rect[3] / 2.);
    settle(&mut rt);
    assert_eq!(rt.take_url_requests(), ["https://example.org/install"]);
}

#[test]
fn preview_task_checkboxes_are_strictly_read_only() {
    // #252: Preview (default mode) must not mutate source via task checkboxes.
    let f = Fixture::new();
    let source = "- [ ] Ship it\n- [x] Done\n";
    let a = f.file("tasks.md", source);
    let mut rt = runtime(&[a]);
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Preview);
    let before = rt.state.docs[1].editor().text.clone();
    let rev = rt.state.docs[1].editor().content_revision();
    for label in ["Ship it", "Done"] {
        let box_ = rt
            .elements()
            .into_iter()
            .find(|e| e.role == "checkbox" && e.label.as_deref() == Some(label))
            .unwrap_or_else(|| panic!("missing task checkbox {label}"));
        rt.pointer_down(box_.rect[0] + 4., box_.rect[1] + 4.);
        rt.pointer_up(box_.rect[0] + 4., box_.rect[1] + 4.);
        settle(&mut rt);
    }
    assert_eq!(rt.state.docs[1].editor().text, before, "Preview must not toggle tasks");
    assert_eq!(
        rt.state.docs[1].editor().content_revision(),
        rev,
        "Preview checkbox clicks must not touch undo history"
    );
    assert!(!rt.state.docs[1].dirty(), "Preview must stay clean");
    chord(&mut rt, 'z', false);
    settle(&mut rt);
    assert_eq!(rt.state.docs[1].editor().text, source, "Preview undo must not mutate");
}

#[test]
fn overflow_omits_document_copy_without_disabling_editor_copy() {
    let f = Fixture::new();
    let source = "# Title\n\nHello **world**.\n";
    let a = f.file("copy.md", source);
    let mut rt = runtime(&[a]);
    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);

    rt.click("more");
    settle(&mut rt);
    assert!(rt.state.menu.is_more());
    for retained in ["save-as", "show-find", "settings"] {
        assert!(rt.find(retained).is_some(), "missing menu item {retained}");
    }
    for removed in ["copy-menu", "copy-markdown", "copy-rich", "outline", "mode-history"] {
        assert!(rt.find(removed).is_none(), "unexpected menu item {removed}");
    }
    assert!(board.content().is_none());

    rt.click("more");
    settle(&mut rt);
    rt.click("mode-editor");
    settle(&mut rt);
    for command in ['a', 'c'] {
        rt.key(KeyEvent {
            key: Key::Command(command),
            mods: Mods::CMD,
        });
        settle(&mut rt);
    }
    assert_eq!(board.content().expect("selected text copied").text(), source);
}

#[test]
fn preview_image_click_opens_cached_pixels_without_a_new_request() {
    let f = Fixture::new();
    let sub = f.0.join("doc");
    fs::create_dir(&sub).unwrap();
    fs::write(sub.join("local.svg"), include_str!("../../../tests/sample.svg")).unwrap();
    let a = sub.join("pic.md");
    fs::write(&a, "# Pic\n\n![Local](local.svg)\n").unwrap();
    let mut rt = runtime(&[a]);
    // A placeholder already has role=image, and stepping the virtual
    // clock does not schedule the background SVG decoder. Wait for real
    // decoded pixels, with a finite local-worker deadline, before clicking.
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
    loop {
        rt.frame(1.0 / 60.0);
        let image = rt.state.image_handles.borrow().values().next().cloned();
        if let Some(image) = image {
            if let Some(error) = image.error() {
                panic!("local fixture image decode failed: {error}");
            }
            if image.is_ready() && image.size().is_some_and(|[w, h]| w > 0 && h > 0) {
                break;
            }
        }
        assert!(std::time::Instant::now() < deadline, "local fixture pixels were not decoded");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    // Let the runtime commit the decoded image's geometry, not the
    // placeholder dimensions, before testing the real pointer route.
    settle(&mut rt);
    let image = rt
        .elements()
        .into_iter()
        .find(|e| e.role == "image" && e.rect[2] > 16. && e.rect[3] > 16.)
        .expect("visible decoded preview image");
    rt.pointer_down(image.rect[0] + 8., image.rect[1] + 8.);
    rt.pointer_up(image.rect[0] + 8., image.rect[1] + 8.);
    settle(&mut rt);
    assert!(rt.state.viewing_image.is_some());
    assert!(rt.take_url_requests().is_empty());
    assert!(
        rt.find("image-gallery-next").is_none(),
        "a single image must not show gallery navigation"
    );
}

fn wait_for_preview_images(rt: &mut rune::Runtime<State>, count: usize) {
    // Virtual frames do not schedule the real local image decode worker.
    // Use the same bounded wall-clock deadline as the single SVG test.
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
    loop {
        settle(rt);
        let ready = rt
            .state
            .image_handles
            .borrow()
            .values()
            .filter(|image| {
                if let Some(error) = image.error() {
                    panic!("local fixture image decode failed: {error}");
                }
                image.is_ready() && image.size().is_some_and(|[w, h]| w > 0 && h > 0)
            })
            .count();
        if ready >= count {
            // Decode can complete on the worker after the final virtual frame
            // in settle(). A ready handle is not yet a committed hit target.
            // Commit again and prove the real decoded geometry before clicking.
            settle(rt);
            let mounted = rt.elements().into_iter()
                .filter(|e| e.role == "image" && e.rect[2] > 16. && e.rect[3] > 16.)
                .count();
            if mounted >= count { return; }
        }
        assert!(std::time::Instant::now() < deadline, "preview images did not decode and mount");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

fn click_preview_image(rt: &mut rune::Runtime<State>, index: usize) {
    let images: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|e| e.role == "image")
        .collect();
    let image = images.get(index).expect("decoded preview image");
    assert!(image.rect[2] > 16. && image.rect[3] > 16., "decoded image geometry is not yet a hit target: {:?}", image.rect);
    rt.pointer_down(image.rect[0] + 8., image.rect[1] + 8.);
    rt.pointer_up(image.rect[0] + 8., image.rect[1] + 8.);
    settle(rt);
}

#[test]
fn preview_image_plain_wheel_zooms_the_lightbox() {
    let f = Fixture::new();
    let sub = f.0.join("doc");
    fs::create_dir(&sub).unwrap();
    fs::write(sub.join("local.svg"), include_str!("../../../tests/sample.svg")).unwrap();
    let a = sub.join("pic.md");
    fs::write(&a, "# Pic\n\n![Local](local.svg)\n").unwrap();
    let mut rt = runtime(&[a]);
    wait_for_preview_images(&mut rt, 1);
    click_preview_image(&mut rt, 0);
    assert!(rt.state.viewing_image.is_some());
    let body = rt
        .find("image-preview-body")
        .or_else(|| rt.find("image-preview"))
        .expect("image preview body");
    let before = rt.state.image_zoom.scale();
    rt.pointer_move(body.0, body.1);
    rt.wheel_event(rune::WheelEvent::new(0.0, 24.0).at(body.0, body.1));
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state.image_zoom.scale() > before,
        "plain wheel must zoom in: {} -> {} at {body:?}",
        before,
        rt.state.image_zoom.scale()
    );
}

#[test]
fn preview_image_gallery_navigates_with_buttons_and_arrows() {
    let f = Fixture::new();
    let sub = f.0.join("doc");
    fs::create_dir(&sub).unwrap();
    fs::write(sub.join("one.svg"), include_str!("../../../tests/sample.svg")).unwrap();
    fs::write(sub.join("two.svg"), include_str!("../../../tests/sample.svg")).unwrap();
    let a = sub.join("gallery.md");
    fs::write(&a, "# Gallery\n\n![One](one.svg)\n\n![Two](two.svg)\n").unwrap();
    let mut rt = runtime(&[a]);
    wait_for_preview_images(&mut rt, 2);
    click_preview_image(&mut rt, 0);
    let view = rt.state.viewing_image.as_ref().expect("gallery open");
    assert_eq!(view.items.len(), 2);
    assert_eq!(view.index, 0);
    assert_eq!(view.alt, "One");
    assert!(rt.find("image-gallery-next").is_some());
    rt.click("image-gallery-next");
    settle(&mut rt);
    let view = rt.state.viewing_image.as_ref().expect("gallery still open");
    assert_eq!(view.index, 1);
    assert_eq!(view.alt, "Two");
    key(&mut rt, Key::Right);
    settle(&mut rt);
    let view = rt.state.viewing_image.as_ref().expect("gallery wraps");
    assert_eq!(view.index, 0);
    assert_eq!(view.alt, "One");
    key(&mut rt, Key::Left);
    settle(&mut rt);
    let view = rt.state.viewing_image.as_ref().expect("gallery wraps back");
    assert_eq!(view.index, 1);
    rt.click("image-gallery-prev");
    settle(&mut rt);
    let view = rt.state.viewing_image.as_ref().expect("prev button");
    assert_eq!(view.index, 0);
    assert!(rt.take_url_requests().is_empty());
}

fn preview_label(rt: &Runtime<State>) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("image-preview"))
        .and_then(|e| e.label)
}

#[test]
fn preview_image_gallery_updates_the_shown_picture() {
    let f = Fixture::new();
    let sub = f.0.join("doc");
    fs::create_dir(&sub).unwrap();
    fs::write(
        sub.join("wide.svg"),
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="100"><rect width="400" height="100" fill="#5075DE"/></svg>"##,
    )
    .unwrap();
    fs::write(
        sub.join("tall.svg"),
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="240"><rect width="80" height="240" fill="#DE7550"/></svg>"##,
    )
    .unwrap();
    let a = sub.join("gallery.md");
    fs::write(&a, "# Gallery\n\n![Wide](wide.svg)\n\n![Tall](tall.svg)\n").unwrap();
    let mut rt = runtime(&[a]);
    wait_for_preview_images(&mut rt, 2);
    click_preview_image(&mut rt, 0);
    settle(&mut rt);
    rt.check_live_only(false);
    let first = rt.state.viewing_image.as_ref().expect("gallery open");
    assert_eq!(first.alt, "Wide");
    assert!(first.image.as_ref().is_some_and(|image| image.is_ready()));
    let first_size = first.size;
    assert_eq!(preview_label(&rt).as_deref(), Some("Wide"));

    rt.click("image-gallery-next");
    rt.frame(1.0 / 60.0);
    let next = rt.state.viewing_image.as_ref().expect("gallery still open");
    assert_eq!(next.index, 1);
    assert_eq!(next.alt, "Tall");
    assert!(
        next.image.as_ref().is_some_and(|image| image.is_ready()),
        "gallery navigation must reuse the already decoded preview image"
    );
    assert_ne!(next.size, first_size);
    assert_eq!(preview_label(&rt).as_deref(), Some("Tall"));
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("2 / 2")),
        "gallery counter must advance with the picture"
    );
    assert!(
        rt.find("image-preview-picture-1").is_some(),
        "lightbox must mount the next picture"
    );

    key(&mut rt, Key::Left);
    rt.frame(1.0 / 60.0);
    let back = rt.state.viewing_image.as_ref().expect("gallery wraps");
    assert_eq!(back.alt, "Wide");
    assert!(back.image.as_ref().is_some_and(|image| image.is_ready()));
    assert_eq!(back.size, first_size);
    assert_eq!(preview_label(&rt).as_deref(), Some("Wide"));
    assert!(rt.find("image-preview-picture-0").is_some());
}

#[test]
fn preview_mermaid_can_enlarge_and_copy_source() {
    let f = Fixture::new();
    let source = "```mermaid\nflowchart LR\n  A --> B\n```\n";
    let a = f.file("diagram.md", source);
    let mut rt = runtime(&[a]);
    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);
    settle(&mut rt);
    rt.click("copy-diagram-1-0");
    settle(&mut rt);
    assert_eq!(board.content().unwrap().text().trim(), "flowchart LR\n  A --> B");
    rt.click("zoom-diagram-1-0");
    settle(&mut rt);
    assert_eq!(
        rt.state.viewing_diagram.as_deref().map(str::trim),
        Some("flowchart LR\n  A --> B")
    );
    rt.click("diagram-copy-source");
    settle(&mut rt);
    assert!(board.content().unwrap().text().contains("flowchart LR"));
    rt.click("diagram-close");
    settle(&mut rt);
    assert!(rt.state.viewing_diagram.is_none());
}

#[test]
fn explicit_untitled_close_keeps_an_open_draft_without_stale_session_duplicates() {
    use nomder_core::session::Session;
    let f = Fixture::new();
    let session = f.0.join("session");
    let mut rt = runtime(&[]);
    enable_autosave(&mut rt, &f.0);
    rt.state.session = Session::load(session.clone());
    crate::menu_tests::more(&mut rt, "new");
    key(
        &mut rt,
        Key::Text("closed draft preserved as Markdown".into()),
    );
    let closed_identity = rt.state.active_doc().unwrap().untitled.unwrap();
    crate::menu_tests::more(&mut rt, "new");
    key(&mut rt, Key::Text("leave this draft open".into()));
    crate::menu_tests::more(&mut rt, "new");
    rt.state.persist_session();
    let old_session = fs::read(&session).unwrap();
    for id in [1, 3] {
        rt.click(&format!("select-{id}"));
        settle(&mut rt);
        chord(&mut rt, 'w', false);
        assert!(!rt.state.docs.iter().any(|d| d.id == id));
    }
    assert!(rt.state.flush_autosave());
    let archive = fs::read_dir(f.0.join("closed-drafts"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "md"))
        .collect::<Vec<_>>();
    assert_eq!(archive.len(), 1);
    assert_eq!(
        fs::read_to_string(&archive[0]).unwrap(),
        "closed draft preserved as Markdown"
    );
    drop(rt);
    // Simulate termination after the durable close but before replacing the
    // tab list or deleting the original (now safely duplicated) journal.
    {
        use nomder_core::drafts::{Drafts, Snapshot};
        let (drafts, _) = Drafts::open(&f.0).unwrap();
        drafts
            .save(
                drafts.new_key(1),
                Snapshot {
                    path: None,
                    hint: &format!(
                        "Untitled-{}.md\nnomder-untitled-v1:{:032x}",
                        closed_identity.number, closed_identity.id
                    ),
                    saved: "",
                    text: "closed draft preserved as Markdown",
                    bom: false,
                    caret: 0,
                },
            )
            .unwrap();
    }
    fs::write(&session, old_session).unwrap();
    let mut restarted = runtime(&[]);
    restarted.update(|s, _| {
        s.session = Session::load(session);
        s.load_drafts_at(&f.0).unwrap();
        s.restore_session();
    });
    assert_eq!(restarted.state.docs.len(), 1);
    assert_eq!(
        restarted.state.active_doc().unwrap().editor().text,
        "leave this draft open"
    );
}

#[test]
fn failed_untitled_backup_keeps_text_and_explicit_discard_does_not_archive_it() {
    let f = Fixture::new();
    let mut rt = runtime(&[]);
    enable_autosave(&mut rt, &f.0);
    crate::menu_tests::more(&mut rt, "new");
    key(
        &mut rt,
        Key::Text("clear me only on explicit discard".into()),
    );
    let obstruction = f.file("closed-drafts", "not a directory");
    chord(&mut rt, 'w', false);
    assert_eq!(
        rt.state.active_doc().unwrap().editor().text,
        "clear me only on explicit discard"
    );
    assert!(rt.state.active_doc().unwrap().draft_key.is_some());
    assert!(rt.state.status.contains("Could not close"));
    fs::remove_file(obstruction).unwrap();
    rt.state.autosave = false;
    chord(&mut rt, 'w', false);
    assert!(matches!(rt.state.pending_close, Some(Close::Tab(1))));
    rt.click("discard");
    settle(&mut rt);
    assert!(!rt.state.docs.iter().any(|d| d.id == 1));
    let (drafts, recovered) = {
        drop(rt);
        nomder_core::drafts::Drafts::open(&f.0).unwrap()
    };
    assert!(recovered.is_empty());
    assert!(
        fs::read_dir(f.0.join("closed-drafts"))
            .unwrap()
            .all(|entry| entry
                .unwrap()
                .path()
                .extension()
                .is_some_and(|x| x == "closed"))
    );
    drop(drafts);
}

#[test]
fn runtime_lru_frees_old_unpinned_reader_while_protecting_pinned_redo_and_media() {
    let f = Fixture::new();
    let source: String = (0..110)
        .map(|i| format!("## Section {i:03}\n\nA short visible paragraph.\n\n"))
        .collect();
    let reader = f.file("sleepable.md", &source);
    let history = f.file("saved.md", "# Original saved text");
    let media = f.file("media.md", "# Keep media\n\n![image](https://fixtures.example.invalid/image.png)");
    let pinned_path = f.file("pinned.md", "# Pinned reader");
    let fillers: Vec<_> = (0..7)
        .map(|i| f.file(&format!("recent-{i}.md"), &format!("# Recent {i}")))
        .collect();
    let mut rt = runtime(&[]);
    rt.update(|s, _| {
        s.remote_images_enabled = false;
        s.open(&[reader.clone(), history.clone(), media.clone(), pinned_path.clone()]);
        assert!(s.set_tab_pinned(4, true));
        assert!(s.activate_tab(1));
    });
    settle(&mut rt);
    let (x, y) = rt.find("scroll-1").expect("reader is visible");
    rt.wheel(x, y, -830.);
    for _ in 0..3 {
        settle(&mut rt);
    }
    let original_scroll = rt.scroll_offset_f64("scroll-1").unwrap().1;
    assert!(original_scroll > 600.);

    rt.update(|s, _| {
        assert!(s.activate_tab(2));
        let d = s.active_doc_mut().unwrap();
        d.editor_mut().insert("Retained redo.");
        d.editor_mut().undo();
        assert!(!d.dirty(), "clean bytes must not imply no history");
        assert_eq!(d.editor().history_len(), (0, 1));
    });
    settle(&mut rt);
    rt.update(|s, _| { assert!(s.activate_tab(3)); });
    settle(&mut rt);
    for path in &fillers {
        rt.update(|s, _| s.open(std::slice::from_ref(path)));
        settle(&mut rt);
    }

    let old = rt.state.docs.iter().find(|d| d.id == 1).unwrap();
    assert!(!old.pinned);
    assert!(!old.resident(), "old clean unpinned reader should release its body under pressure");
    let pinned = rt.state.docs.iter().find(|d| d.id == 4).unwrap();
    assert!(pinned.pinned && pinned.resident(), "pinned tabs are protected from parking (#179)");
    let redo = rt.state.docs.iter().find(|d| d.id == 2).unwrap();
    assert!(redo.resident());
    assert_eq!(redo.editor().history_len(), (0, 1));
    assert!(rt.state.docs.iter().find(|d| d.id == 3).unwrap().resident());
    assert_eq!(rt.state.active_doc().unwrap().path.as_ref(), fillers.last());
    assert_eq!(rt.state.docs.iter().filter(|d| d.resident()
        && d.path.as_ref().is_some_and(|path| fillers.contains(path))).count(), 5,
        "only the active and four recent safe previews should remain resident");

    rt.update(|s, _| { assert!(s.activate_tab(1)); });
    for _ in 0..4 {
        settle(&mut rt);
    }
    let restored = rt.scroll_offset_f64("scroll-1").unwrap().1;
    assert!((restored - original_scroll).abs() < 3., "expected {original_scroll}, got {restored}");
    rt.update(|s, _| {
        assert!(s.activate_tab(2));
        let d = s.active_doc_mut().unwrap();
        d.editor_mut().redo();
        assert!(d.editor().text.contains("Retained redo."));
    });
    assert_eq!(fs::read_to_string(reader).unwrap(), source);
    assert_eq!(fs::read_to_string(history).unwrap(), "# Original saved text");
}

/// Mounted preview block row that contains the preview viewport's top edge
/// (or the first row starting below it when the top edge falls in a gap).
fn top_reading_row(rt: &Runtime<State>) -> Option<String> {
    let top = rt.elements().iter().find(|e| e.key.as_deref() == Some("scroll-1"))?.rect[1];
    let mut rows: Vec<(String, f32, f32)> = rt
        .elements()
        .iter()
        .filter_map(|e| {
            let k = e.key.as_deref()?;
            (k.starts_with("heading-1-") || k.starts_with("scroll-block-1-"))
                .then(|| (k.to_owned(), e.rect[1], e.rect[3]))
        })
        .collect();
    rows.sort_by(|a, b| a.1.total_cmp(&b.1));
    rows.iter()
        .rev()
        .find(|(_, y, h)| *y <= top + 1. && y + h > top + 1.)
        .or_else(|| rows.iter().find(|(_, y, _)| *y >= top - 1.))
        .map(|(k, _, _)| k.clone())
}

fn settle_reading(rt: &mut Runtime<State>) {
    for _ in 0..4 {
        settle(rt);
    }
}

/// Whether Find mark `mark` is mounted and fully inside the preview viewport.
fn find_mark_fully_visible(rt: &Runtime<State>, mark: &str) -> bool {
    let rect = |key: &str| rt.elements().iter().find(|e| e.key.as_deref() == Some(key)).map(|e| e.rect);
    let (Some(vp), Some(m)) = (rect("scroll-1"), rect(mark)) else { return false };
    m[1] >= vp[1] - 0.5 && m[1] + m[3] <= vp[1] + vp[3] + 0.5
}

fn switch_mode_row(rt: &mut Runtime<State>, mode: &str) -> Option<String> {
    rt.click(mode);
    settle_reading(rt);
    top_reading_row(rt)
}

fn find_matches(rt: &mut Runtime<State>, query: &str, next: usize) {
    chord(rt, 'f', false);
    key(rt, Key::Text(query.into()));
    settle_reading(rt);
    for _ in 0..next {
        rt.click("next");
        settle_reading(rt);
    }
}

fn code_frame_height(rt: &Runtime<State>) -> Option<f32> {
    rt.elements()
        .iter()
        .find(|e| e.key.as_deref() == Some("copy-frame-code-1-0"))
        .map(|e| e.rect[3])
}

#[test]
fn find_in_preview_keeps_the_reading_anchor_across_split_preview_switches() {
    let f = Fixture::new();
    let mut source = long_rich_fixture();
    // Put a wrappable code fence right after the section Find lands on.
    let marker = "## Section 210\n\n";
    let at = source.find(marker).unwrap() + marker.len();
    source.insert_str(at, &format!("```txt\n{}\n```\n\n", "wrap-me-long-token ".repeat(40)));
    let path = f.file("long.md", &source);
    let mut rt = runtime(std::slice::from_ref(&path));
    settle(&mut rt);
    assert!(rt.find("vblocks").is_some());
    find_matches(&mut rt, "Section 2", 12);
    // Wrap the code block next to the match; the per-block state must survive the switches.
    let plain_h = code_frame_height(&rt).expect("code fence next to the match is not mounted");
    rt.update(|_, tx| tx.focus("wrap-code-1-0", true));
    settle(&mut rt);
    key(&mut rt, Key::Enter);
    settle_reading(&mut rt);
    let wrapped_h = code_frame_height(&rt);
    assert!(wrapped_h.is_some_and(|h| h > plain_h + 15.), "wrap did not change the code block height");
    // Split and Preview lay the wrapped block out at different widths, so remember each height.
    let mut wrapped_heights: [Option<f32>; 2] = [wrapped_h, None];
    let mut wrapped = top_reading_row(&rt);
    assert!(wrapped.is_some());
    let selection = rt.state.selection();
    for mode in ["mode-split", "mode-preview", "mode-split", "mode-preview"] {
        let active = format!("md-mark-{}", rt.state.search_index.expect("active Find match"));
        let was_visible = find_mark_fully_visible(&rt, &active);
        let row = switch_mode_row(&mut rt, mode);
        assert!(find_mark_fully_visible(&rt, &active), "active Find match {active} left the viewport after {mode} (#12)");
        if was_visible && row != wrapped {
            // #12: the active match was kept visible although the anchor alone would
            // have pushed it outside the new preview geometry; the top block may move.
            wrapped = row.clone();
        }
        assert_eq!(row, wrapped, "top block changed after {mode}");
        let slot = &mut wrapped_heights[usize::from(rt.state.docs[1].mode == Mode::Split)];
        let expected_h = *slot.get_or_insert_with(|| code_frame_height(&rt).expect("code frame"));
        assert_eq!(code_frame_height(&rt), Some(expected_h), "wrapped code block lost its wrap after {mode}");
        assert_eq!(rt.state.selection(), selection, "selection changed after {mode}");
        assert_eq!(rt.state.docs[1].editor().text, source, "source changed after {mode}");
    }
    assert_eq!(fs::read_to_string(&path).unwrap(), source);
}

#[test]
fn find_in_split_keeps_the_reading_anchor_across_preview_split_switches() {
    let f = Fixture::new();
    let source = long_rich_fixture();
    let mut rt = runtime(&[f.file("long.md", &source)]);
    rt.click("mode-split");
    settle(&mut rt);
    assert!(rt.find("vblocks").is_some());
    find_matches(&mut rt, "Section 2", 6);
    let found = top_reading_row(&rt);
    assert!(found.is_some());
    for mode in ["mode-preview", "mode-split", "mode-preview"] {
        let row = switch_mode_row(&mut rt, mode);
        assert_eq!(row, found, "top block changed after {mode}");
    }
    assert_eq!(rt.state.docs[1].editor().text, source);
}

#[test]
fn find_at_document_boundaries_keeps_the_reading_anchor_across_mode_switches() {
    let f = Fixture::new();
    let source = long_rich_fixture();
    // Tail match.
    let mut rt = runtime(&[f.file("tail.md", &source)]);
    settle(&mut rt);
    find_matches(&mut rt, "OMEGA-UNIQUE", 1);
    let tail = top_reading_row(&rt);
    assert!(tail.is_some());
    assert!(rt.find("md-mark-0").is_some());
    let mut tail = tail;
    for mode in ["mode-split", "mode-preview"] {
        let was_visible = find_mark_fully_visible(&rt, "md-mark-0");
        let row = switch_mode_row(&mut rt, mode);
        assert!(find_mark_fully_visible(&rt, "md-mark-0"), "tail match left the viewport after {mode} (#12)");
        if was_visible && row != tail {
            tail = row.clone();
        }
        assert_eq!(row, tail, "top block changed after tail {mode}");
    }
    // First match at the very top stays at the top.
    let mut rt = runtime(&[f.file("head.md", &source)]);
    settle(&mut rt);
    find_matches(&mut rt, "Section 000", 1);
    assert_eq!(rt.scroll_offset_f64("scroll-1").unwrap().1, 0.);
    for mode in ["mode-split", "mode-preview", "mode-split"] {
        rt.click(mode);
        settle_reading(&mut rt);
        assert_eq!(rt.scroll_offset_f64("scroll-1").unwrap().1, 0., "top moved after {mode}");
        expect_text(&rt, "Section 000");
    }
}

#[test]
fn wheel_scrolled_windowed_preview_keeps_the_reading_anchor_across_mode_switches() {
    let f = Fixture::new();
    let mut rt = runtime(&[f.file("long.md", &long_rich_fixture())]);
    settle(&mut rt);
    let (x, y) = rt.find("scroll-1").unwrap();
    for _ in 0..40 {
        rt.wheel(x, y, -1000.);
        settle(&mut rt);
    }
    settle_reading(&mut rt);
    let before = top_reading_row(&rt);
    assert!(before.as_deref().is_some_and(|k| k != "heading-1-0"));
    for mode in ["mode-split", "mode-preview", "mode-split"] {
        let row = switch_mode_row(&mut rt, mode);
        assert_eq!(row, before, "top block changed after {mode}");
    }
}

#[test]
fn standalone_image_viewer_dims_the_preview_with_a_translucent_backdrop() {
    // The viewer backdrop is a translucent dark scrim: it covers the whole window and dims the
    // Markdown preview without hiding it completely. Preview animations pause while the viewer
    // is open, so showing the preview faintly behind the scrim does not flicker.
    let f = Fixture::new();
    fs::write(f.0.join("anim.gif"), include_bytes!("animated_fixtures/anim.gif")).unwrap();
    let a = f.0.join("anim.md");
    fs::write(&a, "# Anim\n\n![gif](anim.gif)\n").unwrap();
    let mut rt = runtime(&[a]);
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(2000);
    loop {
        rt.frame(1.0 / 60.0);
        let ready = rt
            .state
            .image_handles
            .borrow()
            .values()
            .any(|image| image.is_ready() && image.is_animated());
        if ready {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "animated fixture was not decoded");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    settle(&mut rt);
    assert!(
        !rt.elements().iter().any(|e| e.key.as_deref() == Some("image-viewer-backdrop")),
        "no backdrop before opening the viewer"
    );
    let image = rt
        .elements()
        .into_iter()
        .find(|e| e.role == "image" && e.label.as_deref() == Some("gif") && e.rect[2] > 16.)
        .expect("visible decoded preview GIF");
    rt.pointer_down(image.rect[0] + 8., image.rect[1] + 8.);
    rt.pointer_up(image.rect[0] + 8., image.rect[1] + 8.);
    settle(&mut rt);
    assert!(rt.state.viewing_image.is_some(), "viewer opened");
    // Let the modal entrance transition finish before checking opacity.
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    settle(&mut rt);
    let elements = rt.elements();
    let backdrop = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("image-viewer-backdrop"))
        .expect("viewer backdrop is mounted");
    let (width, height) = rt.viewport();
    assert!(
        backdrop.rect[0] <= 0.5
            && backdrop.rect[1] <= 0.5
            && backdrop.rect[0] + backdrop.rect[2] >= width - 0.5
            && backdrop.rect[1] + backdrop.rect[3] >= height - 0.5,
        "backdrop covers the whole window: {:?} vs {width}x{height}",
        backdrop.rect
    );
    assert!(backdrop.opacity >= 0.999, "backdrop element opacity {}", backdrop.opacity);
    assert!(
        (0.65..=0.75).contains(&backdrop.fill.a),
        "backdrop is a translucent scrim (alpha 0.65-0.75), alpha {}",
        backdrop.fill.a
    );
    assert!(
        backdrop.fill.r < 0.01 && backdrop.fill.g < 0.01 && backdrop.fill.b < 0.01,
        "scrim is dark so it dims light and dark themes alike: {:?}",
        backdrop.fill
    );
}
