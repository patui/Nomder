use crate::{
    menu_tests::{Fixture, runtime, settle},
    workspace::Mode,
};
use rune::{Key, KeyEvent, Mods};
use std::{fs, path::Path};

fn click_text(rt: &mut rune::Runtime<crate::workspace::State>, title: &str) {
    let els = rt.elements();
    let elt = els
        .iter()
        .find(|e| e.text.as_deref() == Some(title) && e.role == "link")
        .or_else(|| els.iter().find(|e| e.text.as_deref() == Some(title)))
        .unwrap_or_else(|| {
            panic!(
                "missing text {title}: {:?}",
                rt.elements()
                    .iter()
                    .filter_map(|e| e.text.clone())
                    .collect::<Vec<_>>()
            )
        });
    let x = elt.rect[0] + (elt.rect[2] / 2.).min(8.);
    let y = elt.rect[1] + elt.rect[3] / 2.;
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
    rt.frame(1.25);
    settle(rt);
}

fn is_link(rt: &rune::Runtime<crate::workspace::State>, title: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| e.text.as_deref() == Some(title) && e.role == "link")
}

fn heading_visible(rt: &rune::Runtime<crate::workspace::State>, index: usize) -> bool {
    let id = rt.state.active_id().unwrap();
    let nodes = rt.elements();
    let rect = |key: String| {
        nodes
            .iter()
            .find(|e| e.key.as_deref() == Some(key.as_str()))
            .map(|e| e.rect)
    };
    let Some([_, top, _, height]) = rect(format!("scroll-{id}")) else {
        return false;
    };
    rect(format!("heading-{id}-{index}"))
        .is_some_and(|[_, y, _, _]| (top - 1. ..top + height).contains(&y))
}

fn offset(rt: &rune::Runtime<crate::workspace::State>) -> f32 {
    rt.state
        .active_doc()
        .and_then(|d| d.reading_position.snapshot.as_ref())
        .map_or(0., |s| s.position.offset[1])
}

fn active_name(rt: &rune::Runtime<crate::workspace::State>) -> String {
    rt.state
        .active_doc()
        .and_then(|d| d.path.as_deref())
        .and_then(Path::file_name)
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn filler() -> String {
    (0..40)
        .map(|i| {
            format!(
                "Paragraph {i} with some reading text.

"
            )
        })
        .collect()
}

fn alt_left() -> KeyEvent {
    KeyEvent {
        key: Key::Left,
        mods: Mods {
            alt: true,
            ..Mods::default()
        },
    }
}

#[test]
fn anchor_links_scroll_to_duplicate_and_cjk_headings_and_back_restores_position() {
    let f = Fixture::new();
    let body = format!(
        "# Top

[Go dup](#section-1) · [Go CJK](#%E6%A0%87%E9%A2%98-%E4%B8%80) · [Missing](#nowhere)

{}## Section

{}## Section

{}# 标题 一

{}",
        filler(),
        filler(),
        filler(),
        filler()
    );
    let a = f.file("anchors.md", &body);
    let mut rt = runtime(&[a]);
    settle(&mut rt);
    assert!(is_link(&rt, "Go dup"));
    assert!(is_link(&rt, "Go CJK"));
    assert!(!heading_visible(&rt, 2));

    click_text(&mut rt, "Go dup");
    assert!(
        heading_visible(&rt, 2),
        "second duplicate heading '#section-1' should be at the top; status={}",
        rt.state.status
    );
    assert!(
        rt.find("link-back").is_some(),
        "Back control appears after an internal jump"
    );
    let jumped = offset(&rt);
    assert!(jumped > 0.);

    rt.click("link-back");
    settle(&mut rt);
    rt.frame(1.25);
    settle(&mut rt);
    assert!(heading_visible(&rt, 0), "Back returns to the top");
    assert!(offset(&rt) < 1., "offset {}", offset(&rt));
    assert!(rt.find("link-back").is_none());

    click_text(&mut rt, "Go CJK");
    assert!(
        heading_visible(&rt, 3),
        "CJK heading reached through a percent-encoded fragment"
    );
    rt.key(alt_left());
    settle(&mut rt);
    rt.frame(1.25);
    settle(&mut rt);
    assert!(heading_visible(&rt, 0), "Alt+Left goes back");

    click_text(&mut rt, "Missing");
    assert_eq!(rt.state.status, "No heading matches #nowhere");
    assert!(heading_visible(&rt, 0));
    assert!(rt.take_url_requests().is_empty());
    assert_eq!(fs::read_to_string(f.0.join("anchors.md")).unwrap(), body);
}

#[test]
fn relative_document_links_open_tabs_follow_anchors_and_back_returns() {
    let f = Fixture::new();
    fs::create_dir(f.0.join("docs")).unwrap();
    let index = f.file(
        "index.md",
        &format!("# Index

[Guide](docs/guide.md) · [Guide tail](docs/guide.md#tail) · [Missing](docs/missing.md) · [Notes](notes.txt)

{}", filler()),
    );
    fs::write(
        f.0.join("docs/guide.md"),
        format!(
            "# Guide

[Up](../index.md)

{}## Tail

{}",
            filler(),
            filler()
        ),
    )
    .unwrap();
    fs::write(
        f.0.join("notes.txt"),
        "plain notes
",
    )
    .unwrap();
    let mut rt = runtime(&[index]);
    settle(&mut rt);
    assert!(is_link(&rt, "Guide"));

    click_text(&mut rt, "Guide tail");
    assert_eq!(active_name(&rt), "guide.md");
    assert_eq!(rt.state.docs.iter().filter(|d| d.path.is_some()).count(), 2);
    assert!(
        heading_visible(&rt, 1),
        "docs/guide.md#tail jumps to Tail; status={}",
        rt.state.status
    );

    rt.click("link-back");
    settle(&mut rt);
    rt.frame(1.25);
    settle(&mut rt);
    assert_eq!(active_name(&rt), "index.md");
    assert!(heading_visible(&rt, 0));

    click_text(&mut rt, "Guide");
    assert_eq!(active_name(&rt), "guide.md");
    eprintln!(
        "after Guide: off={} {:?}",
        offset(&rt),
        rt.elements()
            .iter()
            .filter(|e| e.text.as_deref() == Some("Up"))
            .map(|e| (e.role.clone(), e.rect))
            .collect::<Vec<_>>()
    );
    eprintln!(
        "guide elems: {:?}",
        rt.elements()
            .iter()
            .filter(|e| e.text.as_deref().is_some_and(|t| t.contains("Up")))
            .map(|e| (e.text.clone(), e.role.clone(), e.rect))
            .collect::<Vec<_>>()
    );
    click_text(&mut rt, "Up");
    eprintln!(
        "after Up: {} status={} docs={:?}",
        active_name(&rt),
        rt.state.status,
        rt.state
            .docs
            .iter()
            .map(|d| d.path.clone())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        active_name(&rt),
        "index.md",
        "../index.md resolves against the guide's folder"
    );
    assert_eq!(
        rt.state.docs.iter().filter(|d| d.path.is_some()).count(),
        2,
        "existing tab reused"
    );

    click_text(&mut rt, "Notes");
    assert_eq!(active_name(&rt), "notes.txt");
    rt.key(alt_left());
    settle(&mut rt);
    assert_eq!(active_name(&rt), "index.md");

    click_text(&mut rt, "Missing");
    assert_eq!(active_name(&rt), "index.md");
    assert!(rt.state.status.contains("not found"), "{}", rt.state.status);
    assert!(rt.take_url_requests().is_empty());
}

#[test]
fn non_http_schemes_and_non_document_targets_stay_plain_and_never_reach_the_os() {
    let f = Fixture::new();
    fs::write(f.0.join("other.md"), "# other").unwrap();
    let a = f.file(
        "schemes.md",
        "# Schemes

[File](file:///tmp/other.md) · [Mail](mailto:a@example.org) · [Script](javascript:alert%281%29) · [Data](data:text/plain,x) · [Absolute](/etc/hosts.md) · [Image](pic.png) · [Ftp](ftp://example.org/a.md)
",
    );
    let mut rt = runtime(&[a]);
    settle(&mut rt);
    let merged = "File · Mail · Script · Data · Absolute · Image · Ftp";
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some(merged)),
        "blocked links render as one plain text run"
    );
    assert!(
        !rt.elements().iter().any(|e| e.role == "link"),
        "no blocked destination becomes a link"
    );
    click_text(&mut rt, merged);
    assert!(rt.take_url_requests().is_empty());
    assert_eq!(active_name(&rt), "schemes.md");
    assert_eq!(rt.state.docs.iter().filter(|d| d.path.is_some()).count(), 1);

    for (title, url) in [("Web", "https://example.org/x")] {
        let b = f.file(
            "web.md",
            &format!(
                "[{title}]({url})
"
            ),
        );
        rt.update(|s, _| s.open(&[b]));
        settle(&mut rt);
        click_text(&mut rt, title);
        assert_eq!(rt.take_url_requests(), vec![url.to_owned()]);
    }
}

#[test]
fn split_and_editor_modes_anchor_jumps_show_the_preview_target() {
    let f = Fixture::new();
    let a = f.file(
        "modes.md",
        &format!(
            "# Start

[End](#end)

{}# End

{}",
            filler(),
            filler()
        ),
    );
    let mut rt = runtime(&[a]);
    settle(&mut rt);
    rt.click("mode-split");
    settle(&mut rt);
    click_text(&mut rt, "End");
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Split);
    assert!(heading_visible(&rt, 1), "split preview scrolls to #end");
}

fn big_document(link_heading: &str) -> String {
    let mut body = format!("# Start\n\nGo to [Jump](#{link_heading})\n\n");
    for i in 0..24000 {
        body.push_str(&format!(
            "## Chapter {i}\n\n{}\n\n",
            "Body text for the chapter. ".repeat(30)
        ));
    }
    body.push_str("# Final marker\n\nEnd.\n");
    body
}

fn wait_large(rt: &mut rune::Runtime<crate::workspace::State>) {
    settle(rt);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while rt
        .state
        .active_doc()
        .unwrap()
        .large
        .as_ref()
        .unwrap()
        .worker
        .is_some()
    {
        assert!(
            std::time::Instant::now() < deadline,
            "page index should finish"
        );
        std::thread::sleep(std::time::Duration::from_millis(15));
        rt.frame(1.0 / 60.0);
    }
    settle(rt);
}

#[test]
fn paged_large_document_anchor_switches_to_the_heading_page_and_back_restores_page() {
    let f = Fixture::new();
    let body = big_document("chapter-23000");
    assert!(body.len() > 16 << 20);
    let a = f.file("paged.md", &body);
    let mut rt = runtime(&[a]);
    wait_large(&mut rt);
    let pages = rt
        .state
        .active_doc()
        .unwrap()
        .large
        .as_ref()
        .unwrap()
        .pages
        .len();
    assert!(pages > 2);
    click_text(&mut rt, "Jump");
    let d = rt.state.active_doc().unwrap();
    let page = d.large.as_ref().unwrap().current;
    assert!(
        page > 0,
        "heading on a later page loads that page; status={}",
        rt.state.status
    );
    let index = d
        .outline
        .iter()
        .position(|h| h.title == "Chapter 23000")
        .expect("page outline lists the heading");
    assert!(
        heading_visible(&rt, index),
        "heading visible after page switch; status={}",
        rt.state.status
    );

    rt.click("link-back");
    settle(&mut rt);
    rt.frame(1.25);
    settle(&mut rt);
    assert_eq!(
        rt.state
            .active_doc()
            .unwrap()
            .large
            .as_ref()
            .unwrap()
            .current,
        0,
        "Back returns to the first page"
    );
}

#[test]
fn anchor_links_place_the_heading_near_the_preview_top() {
    let f = Fixture::new();
    let body = format!(
        "# Top

[Go dup](#section-1) · [Go CJK](#%E6%A0%87%E9%A2%98-%E4%B8%80)

{}## Section

{}## Section

{}# 标题 一

{}",
        filler(),
        filler(),
        filler(),
        filler()
    );
    let a = f.file("anchor-top.md", &body);
    let mut rt = runtime(&[a]);
    settle(&mut rt);
    let id = rt.state.active_id().unwrap();
    let rel = |rt: &rune::Runtime<crate::workspace::State>, index: usize| {
        let nodes = rt.elements();
        let rect = |key: String| {
            nodes
                .iter()
                .find(|e| e.key.as_deref() == Some(key.as_str()))
                .map(|e| e.rect)
        };
        let [_, top, _, _] = rect(format!("scroll-{id}")).expect("preview viewport");
        rect(format!("heading-{id}-{index}")).map(|[_, y, _, _]| y - top)
    };
    let margin = crate::ui::preview::HEADING_TOP_MARGIN;
    click_text(&mut rt, "Go dup");
    let got = rel(&rt, 2).expect("duplicate heading mounted");
    assert!((got - margin).abs() < 2., "anchor heading is {got} pt below the top, expected {margin}");
    rt.click("link-back");
    settle(&mut rt);
    rt.frame(1.25);
    settle(&mut rt);
    click_text(&mut rt, "Go CJK");
    let got = rel(&rt, 3).expect("CJK heading mounted");
    assert!((got - margin).abs() < 2., "CJK anchor heading is {got} pt below the top, expected {margin}");
    rt.click("link-back");
    settle(&mut rt);
    rt.frame(1.25);
    settle(&mut rt);
    assert!(offset(&rt) < 1., "Back restores the top: {}", offset(&rt));
}
