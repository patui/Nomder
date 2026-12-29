//! Preview frontmatter rendering, offset fidelity, and privacy (#202).
use crate::menu_tests::{Fixture, runtime, settle};
use crate::workspace::Mode;
use nomder_core::frontmatter::{FrontmatterState, split};
use nomder_core::preview_style::Style;

fn open_frontmatter(rt_source: &str) -> (Fixture, rune::Runtime<crate::workspace::State>) {
    let f = Fixture::new();
    let path = f.file("frontmatter.md", rt_source);
    let mut rt = runtime(&[path]);
    settle(&mut rt);
    (f, rt)
}

#[test]
fn preview_keeps_source_bytes_and_outline_offsets_with_frontmatter() {
    let source = concat!(
        "---\n",
        "title: SecretTitleVALUE\n",
        "author: SecretAuthorVALUE\n",
        "---\n",
        "\n",
        "# Jump Target\n",
        "\n",
        "FindablePhrase in the body.\n",
    );
    let (_f, mut rt) = open_frontmatter(source);
    rt.click("mode-preview");
    settle(&mut rt);

    let d = rt.state.active_doc().unwrap();
    assert_eq!(d.editor().text, source);
    assert_eq!(d.preview_source(), source);
    let fm = split(source);
    assert_eq!(fm.state, FrontmatterState::Properties);
    assert_eq!(fm.property_count(), 2);
    assert_eq!(d.outline.len(), 1);
    assert_eq!(d.outline[0].offset, source.find("# Jump Target").unwrap());
    assert_eq!(d.outline[0].title, "Jump Target");

    rt.click("mode-editor");
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().editor().text, source);
}

#[test]
fn find_and_outline_offsets_remain_canonical_after_frontmatter() {
    let source = concat!(
        "---\n",
        "title: Meta\n",
        "---\n",
        "# Heading\n",
        "\n",
        "UniqueFindToken appears once.\n",
    );
    let (_f, mut rt) = open_frontmatter(source);
    rt.click("mode-preview");
    settle(&mut rt);

    let expected = source.find("UniqueFindToken").unwrap();
    rt.update(|s, _| {
        s.query.text = "UniqueFindToken".into();
        s.find_open = true;
    });
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    let hits = rt.state.preview_search.hits(d, "UniqueFindToken", Default::default());
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0][0].start, expected);
    assert_eq!(d.outline[0].offset, source.find("# Heading").unwrap());
}

#[test]
fn undo_redo_and_live_edit_preserve_frontmatter_source_bytes() {
    let source = "---\ntitle: Keep\n---\n# H\nbody\n";
    let (_f, mut rt) = open_frontmatter(source);
    rt.click("mode-editor");
    settle(&mut rt);
    rt.update(|s, _| {
        let d = s.active_doc_mut().unwrap();
        let at = d.editor().text.len();
        d.editor_mut().set_caret(at);
        d.editor_mut().insert("!");
    });
    settle(&mut rt);
    assert!(rt.state.active_doc().unwrap().editor().text.ends_with("body\n!"));
    rt.update(|s, _| {
        s.active_doc_mut().unwrap().editor_mut().undo();
    });
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().editor().text, source);
    rt.update(|s, _| {
        s.active_doc_mut().unwrap().editor_mut().redo();
    });
    settle(&mut rt);
    assert!(rt.state.active_doc().unwrap().editor().text.ends_with("body\n!"));
    rt.update(|s, _| {
        s.active_doc_mut().unwrap().editor_mut().undo();
    });
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().editor().text, source);

    rt.click("mode-live");
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Live);
    assert_eq!(rt.state.active_doc().unwrap().editor().text, source);
}

#[test]
fn light_dark_and_preview_styles_accept_frontmatter_documents() {
    let source = "---\ntitle: Styled\n---\n# Body\n";
    let (_f, mut rt) = open_frontmatter(source);
    for dark in [false, true] {
        for style in [Style::Nomder, Style::GitHub] {
            rt.update(|s, _| {
                s.set_dark(dark);
                s.preview_style.choose(style).unwrap();
            });
            rt.click("mode-preview");
            settle(&mut rt);
            rt.click("mode-split");
            settle(&mut rt);
            assert_eq!(rt.state.active_doc().unwrap().editor().text, source);
            assert_eq!(split(source).state, FrontmatterState::Properties);
        }
    }
}

#[test]
fn privacy_canary_never_logs_frontmatter_keys_or_values() {
    let before = crate::app_log::captured().len();
    let source = concat!(
        "---\n",
        "api_key: SUPER_SECRET_FRONTMATTER_VALUE_XYZ\n",
        "private_note: another-private-token-987\n",
        "---\n",
        "# Public\n",
    );
    let (_f, mut rt) = open_frontmatter(source);
    rt.click("mode-preview");
    settle(&mut rt);
    settle(&mut rt);

    let logs = crate::app_log::captured()[before..].join("\n");
    assert!(
        logs.contains("frontmatter_parse") || logs.contains("frontmatter_state"),
        "expected frontmatter diagnostics: {logs}"
    );
    assert!(!logs.contains("SUPER_SECRET_FRONTMATTER_VALUE_XYZ"), "{logs}");
    assert!(!logs.contains("another-private-token-987"), "{logs}");
    assert!(!logs.contains("api_key"), "{logs}");
    assert!(!logs.contains("private_note"), "{logs}");
}
