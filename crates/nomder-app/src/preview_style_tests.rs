use crate::{
    app,
    menu_tests::{Fixture, key, more, settle},
    workspace::{Mode, State},
};
use nomder_core::preview_style::{Store, Style};
use rune::{Env, Key, Runtime};
use std::{fs, io::Write, path::Path};

const SAMPLE: &str = include_str!("../../../tests/preview-style.md");

fn runtime(path: &Path, width: f32, dark: bool) -> Runtime<State> {
    let mut rt = app::build()
        .with_state(State {
            dark,
            ..State::default()
        })
        .headless_runtime((width, 780.), Env::new(dark, 1.));
    rt.update(|s, _| s.open(&[path.to_path_buf()]));
    settle(&mut rt);
    rt
}

fn choose_preview(rt: &mut Runtime<State>, item: &str, scroll_to_end: bool) {
    rt.click("more");
    settle(rt);
    assert!(rt.state.menu);
    if scroll_to_end {
        let (x, y) = rt.find("document-actions-scroll-area").unwrap();
        rt.wheel(x, y, -320.);
        settle(rt);
    }
    let (x, y) = rt.find("preview-style").expect("style submenu is present");
    rt.pointer_move(x, y);
    settle(rt);
    if rt.find(item).is_none() {
        rt.click("preview-style");
        settle(rt);
    }
    rt.click(item);
    settle(rt);
}

fn text_visible(rt: &Runtime<State>, needle: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| !e.exiting && e.text.as_deref().is_some_and(|text| text.contains(needle)))
}

fn heading_size(rt: &Runtime<State>, title: &str) -> f32 {
    rt.elements()
        .into_iter()
        .find(|e| !e.exiting && e.text.as_deref() == Some(title))
        .and_then(|e| e.text_style)
        .unwrap_or_else(|| panic!("no resolved heading for {title}"))
        .size
}

#[test]
fn preview_style_menu_persists_without_changing_document_or_shell_theme() {
    let f = Fixture::new();
    let path = f.file("style.md", SAMPLE);
    let settings = f.0.join("preview-style-store");
    let mut rt = runtime(&path, 1100., true);
    rt.state.preview_style = Store::load(settings.clone());
    assert_eq!(rt.state.preview_style.selected(), Style::Nomder);
    assert_eq!(heading_size(&rt, "Partitioned Reading"), 28.);
    let mode = rt.state.active_doc().unwrap().mode;

    choose_preview(&mut rt, "preview-style-github", false);
    assert_eq!(heading_size(&rt, "Partitioned Reading"), 30.);
    assert_eq!(Store::load(settings.clone()).selected(), Style::GitHub);
    assert!(rt.state.dark);
    assert_eq!(rt.state.active_doc().unwrap().mode, mode);
    assert_eq!(rt.state.active_doc().unwrap().edit.text, SAMPLE);
    assert!(!rt.state.active_doc().unwrap().dirty());

    more(&mut rt, "theme");
    assert!(!rt.state.dark);
    assert_eq!(rt.state.preview_style.selected(), Style::GitHub);
    choose_preview(&mut rt, "preview-style-nomder", false);
    assert_eq!(heading_size(&rt, "Partitioned Reading"), 28.);
    assert_eq!(Store::load(settings).selected(), Style::Nomder);
    assert_eq!(fs::read_to_string(path).unwrap(), SAMPLE);
}

#[test]
fn github_preview_shares_nomder_gutters_and_available_width_in_preview_and_split() {
    let f = Fixture::new();
    let path = f.file(
        "style-geometry.md",
        "# Shared left edge\n\n```text\nWidth probe\n```\n",
    );
    for width in [2320., 635.] {
        for dark in [false, true] {
            for split in [false, true] {
                let mut rt = runtime(&path, width, dark);
                if split {
                    rt.click("mode-split");
                    settle(&mut rt);
                }
                let geometry = |rt: &Runtime<State>| {
                    let nodes = rt.elements();
                    let find_key = |key: &str| {
                        nodes
                            .iter()
                            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                            .unwrap_or_else(|| panic!("missing {key}"))
                    };
                    let heading = nodes
                        .iter()
                        .find(|e| !e.exiting && e.text.as_deref() == Some("Shared left edge"))
                        .expect("unclipped heading");
                    let [left, _, available, _] = find_key("scroll-1").rect;
                    let [code_left, _, code_width, _] = find_key("copy-frame-code-1-0").rect;
                    (
                        [
                            heading.rect[0] - left,
                            code_left - left,
                            code_width,
                            available,
                        ],
                        heading.text_style.as_ref().unwrap().size,
                        heading.text_color,
                    )
                };
                let (baseline, size, color) = geometry(&rt);
                choose_preview(&mut rt, "preview-style-github", false);
                let (github, new_size, new_color) = geometry(&rt);
                let gutter = if split { 18. } else { 27. };
                assert!((github[0] - gutter).abs() < 1., "{github:?}");
                assert!((github[1] - gutter).abs() < 1., "{github:?}");
                assert!(
                    (github[2] - (github[3] - 2. * gutter)).abs() < 1.,
                    "{github:?}"
                );
                assert!(
                    baseline
                        .into_iter()
                        .zip(github)
                        .all(|(a, b)| (a - b).abs() < 1.),
                    "width={width} dark={dark} split={split}: {baseline:?} vs {github:?}"
                );
                assert_eq!((size, new_size), (28., 30.));
                assert_ne!(color, new_color);
                assert_eq!(rt.state.dark, dark);
            }
        }
    }
}

#[test]
fn github_preview_split_keeps_native_editor_and_bidirectional_scroll_sync() {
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
    let mut rt = runtime(&f.file("split.md", &md), 1100., false);
    rt.click("mode-split");
    settle(&mut rt);
    rt.update(|s, _| s.active_doc_mut().unwrap().edit.set_caret(17));
    choose_preview(&mut rt, "preview-style-github", false);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Split);
    assert_eq!(rt.state.active_doc().unwrap().edit.focus, 17);
    assert!(rt.find("input").is_some());
    assert_eq!(rt.state.preview_style.selected(), Style::GitHub);
    assert_eq!(rt.state.active_doc().unwrap().edit.text, md);
    let offset = |rt: &Runtime<State>| {
        ["editor-scroll-1", "scroll-1"].map(|key| rt.scroll_offset_f64(key).unwrap().1)
    };
    let wheel = |rt: &mut Runtime<State>, key, amount| {
        let (x, y) = rt.find(key).unwrap();
        rt.wheel(x, y, amount);
        settle(rt);
    };
    let start = offset(&rt);
    wheel(&mut rt, "editor-scroll-1", -1100.);
    let down = offset(&rt);
    assert!(
        down[0] > start[0] + 50. && down[1] > start[1] + 50.,
        "{down:?}"
    );
    wheel(&mut rt, "scroll-1", 400.);
    let up = offset(&rt);
    assert!(up[0] < down[0] - 20. && up[1] < down[1] - 20., "{up:?}");
    settle(&mut rt);
    assert_eq!(offset(&rt), up, "mirrored scroll must not echo");
    choose_preview(&mut rt, "preview-style-nomder", false);
    let restored = offset(&rt);
    assert!(
        restored[0] > 50. && restored[1] > 50.,
        "style switch reset split reading: {restored:?}"
    );
    settle(&mut rt);
    assert_eq!(offset(&rt), restored, "style switch must not echo scroll");
}

#[test]
fn github_preview_windowed_find_still_mounts_offscreen_heading() {
    let f = Fixture::new();
    let body = "A readable paragraph with 中文 words. ".repeat(16);
    let mut md = String::new();
    for i in 0..230 {
        md.push_str(&format!("## Section {i}\n\n{body}\n\n"));
    }
    md.push_str("## ExactStyleTestMarker\n\nTail content.\n");
    let mut rt = runtime(&f.file("long.md", &md), 1100., true);
    assert!(rt.state.active_doc().unwrap().preview_key().is_some());
    choose_preview(&mut rt, "preview-style-github", false);
    assert!(!text_visible(&rt, "ExactStyleTestMarker"));
    more(&mut rt, "show-find");
    key(&mut rt, Key::Text("ExactStyleTestMarker".into()));
    key(&mut rt, Key::Function(3));
    settle(&mut rt);
    assert!(rt.scroll_offset_f64("scroll-1").unwrap().1 > 100.);
    assert!(text_visible(&rt, "ExactStyleTestMarker"));
}

#[test]
fn github_preview_applies_to_formatted_disk_pages_but_not_literal_source() {
    let f = Fixture::new();
    let rich = f.file("formatted.md", "");
    let raw = f.file("literal.md", "");
    let mut out = fs::File::create(&rich).unwrap();
    let block = format!(
        "# A Readable Page\n\n{}\n\n",
        "Ordinary words. ".repeat(100)
    );
    for _ in 0..((16 << 20) / block.len() + 2) {
        out.write_all(block.as_bytes()).unwrap();
    }
    drop(out);
    let mut out = fs::File::create(&raw).unwrap();
    for _ in 0..257 {
        out.write_all(&[b'x'; 65536]).unwrap();
    }
    drop(out);

    let mut rt = runtime(&rich, 1100., false);
    choose_preview(&mut rt, "preview-style-github", false);
    let d = rt.state.active_doc().unwrap();
    assert!(d.large.is_some());
    assert!(!d.literal_page());
    assert_eq!(heading_size(&rt, "A Readable Page"), 30.);
    assert!(text_visible(&rt, "A Readable Page"));
    assert!(rt.find("input").is_none());

    rt.update(|s, _| s.open(&[raw]));
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    assert!(d.large.is_some() && d.literal_page());
    assert_eq!(rt.state.preview_style.selected(), Style::GitHub);
    assert!(text_visible(&rt, "xxxxxxxx"));
    let literal_color = |rt: &Runtime<State>| {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.starts_with("xxxxxxxx")))
            .expect("visible literal text")
            .text_color
    };
    let github = literal_color(&rt);
    choose_preview(&mut rt, "preview-style-nomder", false);
    assert_eq!(
        literal_color(&rt),
        github,
        "literal pages ignore preview style"
    );
    assert!(rt.find("input").is_none());
}

#[test]
fn preview_style_remains_reachable_in_a_minimum_size_window() {
    use nomder_core::window_geometry::MIN_SIZE;
    let f = Fixture::new();
    let path = f.file("small.md", SAMPLE);
    let mut rt = app::build()
        .with_state(State::default())
        .headless_runtime(MIN_SIZE, Env::new(false, 1.5));
    rt.update(|s, _| s.open(&[path]));
    settle(&mut rt);
    choose_preview(&mut rt, "preview-style-github", true);
    assert_eq!(rt.state.preview_style.selected(), Style::GitHub);
    assert_eq!(heading_size(&rt, "Partitioned Reading"), 30.);
}

#[test]
fn github_preview_toggle_relayouts_cached_windowed_text_and_preserves_copy_memo() {
    use std::time::Instant;

    let f = Fixture::new();
    let mut md = String::from(
        "# Cache Signature\n\n\u{60}\u{60}\u{60}rust\nfn cache_probe() {}\n\u{60}\u{60}\u{60}\n\n",
    );
    md.push_str(&"Words keep this paragraph comfortably below the reading measure. ".repeat(6000));
    // Keep many top-level blocks independent, so the verified preview stream
    // and windowed Markdown's per-block memo both participate.
    md.push_str(&"\n\n## Other blocks\n\nShort body.\n".repeat(150));
    let mut rt = runtime(&f.file("mixed-cache.md", &md), 1160., false);
    let source = rt
        .state
        .active_doc()
        .unwrap()
        .preview_key()
        .expect("windowed");
    let observe = |rt: &Runtime<State>| {
        let elements = rt.elements();
        let heading = elements
            .iter()
            .find(|e| !e.exiting && e.text.as_deref() == Some("Cache Signature"))
            .expect("visible heading");
        let measure = heading.text_style.as_ref().expect("resolved font");
        (
            measure.size,
            measure.line_height,
            heading.rect[0],
            heading.text_color,
        )
    };
    let nomder = observe(&rt);
    assert_eq!((nomder.0, nomder.1), (28., 35.));
    for change in 0..4 {
        let github = change % 2 == 0;
        let style = if github { Style::GitHub } else { Style::Nomder };
        let builds = crate::ui::code_copy::frame_builds();
        let t = Instant::now();
        rt.update(|s, _| s.preview_style.choose(style).unwrap());
        rt.frame(0.);
        settle(&mut rt);
        let ms = t.elapsed().as_secs_f64() * 1000.;
        let current = observe(&rt);
        assert_eq!(rt.state.active_doc().unwrap().preview_key(), Some(source));
        assert!(
            rt.find("copy-code-1-0").is_some(),
            "native copy action disappeared"
        );
        if github {
            assert_eq!((current.0, current.1), (30., 38.));
            assert!(
                (current.2 - nomder.2).abs() < 1.,
                "switching styles moved the left edge"
            );
            assert_ne!(current.3, nomder.3);
        } else {
            assert_eq!(current, nomder, "default style survived the round trip");
        }
        let after = crate::ui::code_copy::frame_builds();
        let (x, y) = rt.find("copy-frame-code-1-0").expect("visible code frame");
        rt.pointer_move(x, y);
        settle(&mut rt);
        assert_eq!(
            crate::ui::code_copy::frame_builds(),
            after,
            "hover must not rebuild a frame"
        );
        let e = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("copy-code-1-0") && !e.exiting)
            .unwrap();
        assert!(e.opacity > 0.5, "copied style must retain hover visibility");
        rt.pointer_move(1., 1.);
        settle(&mut rt);
        eprintln!(
            "style toggle {change} {style:?}: {:.2} ms headless update/settle, code-frame rebuilds {}, hover rebuilds 0, stream key preserved",
            ms,
            after - builds
        );
    }
}
