//! #162: repeated placements of one animated image keep independent visibility.
use crate::menu_tests::{Fixture, runtime, settle};
use crate::workspace::Mode;
use std::path::{Path, PathBuf};

fn write_bytes(dir: &Path, name: &str, bytes: &[u8]) {
    std::fs::write(dir.join(name), bytes).unwrap();
}

fn doc_with(second: &str, nested: bool) -> String {
    let first = if nested { "a.gif" } else { second.strip_prefix("b.").map(|_| "a.gif").unwrap_or(second) };
    let mut text = String::from("# Frames\n\n");
    if nested {
        text.push_str("> ![First](a.gif)\n\nBetween images 0\n\nBetween images 1\n\n- ![Second](a.gif)\n\n");
    } else {
        text.push_str(&format!("![First]({first})\n\nBetween images 0\n\nBetween images 1\n\n"));
        text.push_str(&format!("![Second]({second})\n\n"));
    }
    for i in 0..40 {
        text.push_str(&format!("Below both images {i}\n\n"));
    }
    text
}

fn handle(rt: &rune::Runtime<crate::workspace::State>, path: &Path) -> Option<rune::Image> {
    rt.state.image_handles.borrow().get(path).cloned()
}

fn slots(rt: &rune::Runtime<crate::workspace::State>, path: &Path) -> Vec<(String, bool, bool)> {
    handle(rt, path)
        .map(|image| crate::animated_images::test_playback_slots(&image))
        .unwrap_or_default()
}

fn open_mode(path: &Path, mode: &str) -> rune::Runtime<crate::workspace::State> {
    let mut rt = runtime(&[path.to_path_buf()]);
    rt.click(mode);
    settle(&mut rt);
    settle(&mut rt);
    rt
}

fn scroll_key(rt: &rune::Runtime<crate::workspace::State>, live: bool) -> String {
    let d = rt.state.active_doc().unwrap();
    if live {
        let fm = d.live.as_ref().expect("live surface").field.model_id();
        format!("live-rows-scroll-{}-{fm}", d.id)
    } else {
        format!("scroll-{}", d.id)
    }
}

fn scroll_until_one_hidden(
    rt: &mut rune::Runtime<crate::workspace::State>,
    paths: &[PathBuf],
    live: bool,
) -> Vec<(String, bool, bool)> {
    let key = scroll_key(rt, live);
    for _ in 0..60 {
        let mut rows = Vec::new();
        for path in paths {
            rows.extend(slots(rt, path));
        }
        rows.sort();
        let visible = rows.iter().filter(|r| r.2).count();
        let hidden = rows.iter().filter(|r| !r.2).count();
        if visible >= 1 && hidden >= 1 {
            return rows;
        }
        let (cx, cy) = rt.find(&key).expect("scroll viewport");
        rt.wheel(cx, cy, -60.0);
        settle(rt);
    }
    let mut rows = Vec::new();
    for path in paths {
        rows.extend(slots(rt, path));
    }
    rows.sort();
    rows
}

fn run_case(second: &str, bytes: &[u8], ext: &str, copy: Option<&str>, nested: bool, mode: &str) {
    let _guard = crate::animated_images::TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    crate::animated_images::set_reduced_motion(false);
    crate::animated_images::sync_viewer_open(false);
    crate::animated_images::test_clear_playback();
    let f = Fixture::new();
    write_bytes(&f.0, &format!("a.{ext}"), bytes);
    if let Some(name) = copy {
        write_bytes(&f.0, name, bytes);
    }
    let md = f.file("doc.md", &doc_with(second, nested));
    let mut rt = open_mode(&md, mode);
    let live = mode == "mode-live";
    if !live {
        assert!(matches!(
            rt.state.active_doc().unwrap().mode,
            Mode::Preview | Mode::Split
        ));
    }
    let mut paths = vec![f.0.join(format!("a.{ext}"))];
    if let Some(name) = copy {
        paths.push(f.0.join(name));
    }
    let mut before = Vec::new();
    for path in &paths {
        before.extend(slots(&rt, path));
    }
    before.sort();
    assert!(
        before.len() >= 2,
        "two placements must own two playback slots, got {before:?}"
    );
    assert!(
        before.iter().all(|r| r.1 && r.2),
        "both placements start visible and playing: {before:?}"
    );
    let after = scroll_until_one_hidden(&mut rt, &paths, live);
    let playing_visible = after.iter().filter(|r| r.2 && r.1).count();
    let hidden_paused = after.iter().filter(|r| !r.2 && !r.1).count();
    assert!(
        playing_visible >= 1 && hidden_paused >= 1,
        "scrolling one placement offscreen must leave the other visible placement playing: {after:?}"
    );
}

#[test]
fn repeated_gif_placements_keep_the_visible_copy_playing() {
    run_case(
        "a.gif",
        include_bytes!("animated_fixtures/anim.gif"),
        "gif",
        None,
        false,
        "mode-preview",
    );
}

#[test]
fn repeated_webp_placements_keep_the_visible_copy_playing() {
    run_case(
        "a.webp",
        include_bytes!("animated_fixtures/anim.webp"),
        "webp",
        None,
        false,
        "mode-preview",
    );
}

#[test]
fn repeated_apng_placements_keep_the_visible_copy_playing() {
    run_case(
        "a.png",
        include_bytes!("animated_fixtures/anim.apng"),
        "png",
        None,
        false,
        "mode-preview",
    );
}

#[test]
fn split_repeated_gif_placements_keep_the_visible_copy_playing() {
    run_case(
        "a.gif",
        include_bytes!("animated_fixtures/anim.gif"),
        "gif",
        None,
        false,
        "mode-split",
    );
}

#[test]
fn nested_quote_and_list_gif_placements_keep_the_visible_copy_playing() {
    run_case(
        "a.gif",
        include_bytes!("animated_fixtures/anim.gif"),
        "gif",
        None,
        true,
        "mode-preview",
    );
}

#[test]
fn byte_identical_different_path_keeps_the_visible_copy_playing() {
    run_case(
        "b.gif",
        include_bytes!("animated_fixtures/anim.gif"),
        "gif",
        Some("b.gif"),
        false,
        "mode-preview",
    );
}

#[test]
fn live_edit_repeated_gif_placements_keep_the_visible_copy_playing() {
    run_case(
        "a.gif",
        include_bytes!("animated_fixtures/anim.gif"),
        "gif",
        None,
        false,
        "mode-live",
    );
}

