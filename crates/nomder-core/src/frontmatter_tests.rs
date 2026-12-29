use super::*;
use crate::outline::{Heading, markdown_index};

#[test]
fn parses_valid_flat_yaml_and_preserves_exact_rest_offset() {
    let src = concat!(
        "---\n",
        "title: Nomder Design\n",
        "author: Pa sky\n",
        "date: 2026-12-28\n",
        "url: https://example.com/docs#section\n",
        "subtitle: \"A: B\" # trailing comment\n",
        "note: 'it''s fine'\n",
        "empty:\n",
        "---\n",
        "\n",
        "# Heading One\n",
        "Body text.\n",
    );
    let fm = split(src);
    assert_eq!(fm.state, FrontmatterState::Properties);
    assert_eq!(fm.property_count(), 7);
    assert_eq!(
        fm.block,
        Some(FrontmatterBlock::Properties(vec![
            FrontmatterProperty { key: "title".into(), value: "Nomder Design".into() },
            FrontmatterProperty { key: "author".into(), value: "Pa sky".into() },
            FrontmatterProperty { key: "date".into(), value: "2026-12-28".into() },
            FrontmatterProperty { key: "url".into(), value: "https://example.com/docs#section".into() },
            FrontmatterProperty { key: "subtitle".into(), value: "A: B".into() },
            FrontmatterProperty { key: "note".into(), value: "it's fine".into() },
            FrontmatterProperty { key: "empty".into(), value: String::new() },
        ]))
    );
    assert_eq!(&src[fm.rest_offset..], fm.body);
    assert_eq!(fm.body, "\n# Heading One\nBody text.\n");

    let (headings, blocks, _) = markdown_index(src);
    let expected_heading = src.find("# Heading One").unwrap();
    assert_eq!(
        headings,
        vec![Heading {
            offset: expected_heading,
            level: 1,
            title: "Heading One".into(),
        }]
    );
    assert_eq!(blocks, vec![expected_heading, src.find("Body text.").unwrap()]);
}

#[test]
fn supports_closing_dots_delimiter() {
    let src = "---\ntitle: Dots\n...\n# Next\n";
    let fm = split(src);
    assert_eq!(fm.state, FrontmatterState::Properties);
    assert_eq!(fm.property_count(), 1);
    assert_eq!(fm.rest_offset, src.find("# Next").unwrap());
    assert_eq!(fm.body, "# Next\n");
}

#[test]
fn supports_bom_and_crlf_and_unicode_cjk() {
    let src = "\u{FEFF}---\r\n标题: 原生阅读器\r\n作者: Pa sky\r\n---\r\n# 第一章\r\n正文内容\r\n";
    let fm = split(src);
    assert_eq!(fm.state, FrontmatterState::Properties);
    assert_eq!(fm.property_count(), 2);
    assert_eq!(
        fm.block,
        Some(FrontmatterBlock::Properties(vec![
            FrontmatterProperty { key: "标题".into(), value: "原生阅读器".into() },
            FrontmatterProperty { key: "作者".into(), value: "Pa sky".into() },
        ]))
    );
    let expected = src.find("# 第一章").unwrap();
    assert_eq!(fm.rest_offset, expected);
    assert_eq!(fm.body, "# 第一章\r\n正文内容\r\n");

    let (headings, _, _) = markdown_index(src);
    assert_eq!(headings.len(), 1);
    assert_eq!(headings[0].offset, expected);
    assert_eq!(headings[0].title, "第一章");
}

#[test]
fn nested_maps_and_lists_render_as_yaml_fallback() {
    let nested_map = "---\ntitle: Doc\nmeta:\n  author: Pa sky\n---\n# Body\n";
    let fm = split(nested_map);
    assert_eq!(fm.state, FrontmatterState::YamlFallback);
    assert_eq!(fm.property_count(), 0);
    assert_eq!(
        fm.block,
        Some(FrontmatterBlock::YamlFallback("title: Doc\nmeta:\n  author: Pa sky"))
    );
    assert_eq!(fm.rest_offset, nested_map.find("# Body").unwrap());

    let block_list = "---\ntags:\n  - rust\n  - rune\n---\n# Body\n";
    let fm2 = split(block_list);
    assert_eq!(fm2.state, FrontmatterState::YamlFallback);
    assert_eq!(fm2.rest_offset, block_list.find("# Body").unwrap());

    let flow_list = "---\ntags: [rust, rune]\n---\n# Body\n";
    let fm3 = split(flow_list);
    assert_eq!(fm3.state, FrontmatterState::YamlFallback);
    assert_eq!(fm3.rest_offset, flow_list.find("# Body").unwrap());

    let unparseable = "---\ntitle: \"unclosed\n---\n# Body\n";
    let fm4 = split(unparseable);
    assert_eq!(fm4.state, FrontmatterState::YamlFallback);
    assert_eq!(fm4.rest_offset, unparseable.find("# Body").unwrap());
}

#[test]
fn empty_frontmatter_is_omitted_with_exact_rest_offset() {
    for src in [
        "---\n---\n# After\n",
        "---\r\n---\r\n# After\r\n",
        "---\n   \n\t\n...\n# After\n",
    ] {
        let fm = split(src);
        assert_eq!(fm.state, FrontmatterState::Properties, "src={src:?}");
        assert_eq!(fm.property_count(), 0);
        assert_eq!(fm.block, Some(FrontmatterBlock::Empty));
        assert_eq!(fm.rest_offset, src.find("# After").unwrap());
    }
}

#[test]
fn unclosed_frontmatter_does_not_strip_body() {
    let src = "---\ntitle: Unclosed\nauthor: Pa sky\n# Heading\n";
    let fm = split(src);
    assert_eq!(fm.state, FrontmatterState::Unclosed);
    assert_eq!(fm.block, None);
    assert_eq!(fm.rest_offset, 0);
    assert_eq!(fm.body, src);
}

#[test]
fn leading_thematic_break_followed_by_prose_is_not_consumed() {
    for src in [
        "---\n\nHello world\n",
        "---\n# Heading\n\nBody\n",
        "---\n\nFirst section\n\n---\n\nSecond section\n",
        "---\n# Heading\n\nParagraph\n---\nAfter rule\n",
        "---",
    ] {
        let fm = split(src);
        assert_eq!(fm.state, FrontmatterState::None, "src={src:?}");
        assert_eq!(fm.block, None, "src={src:?}");
        assert_eq!(fm.rest_offset, 0, "src={src:?}");
        assert_eq!(fm.body, src, "src={src:?}");
    }
}

#[test]
fn closing_fence_at_eof_without_trailing_newline() {
    let src = "---\ntitle: Only metadata\n---";
    let fm = split(src);
    assert_eq!(fm.state, FrontmatterState::Properties);
    assert_eq!(fm.property_count(), 1);
    assert_eq!(fm.rest_offset, src.len());
    assert_eq!(fm.body, "");
}

#[test]
fn code_copy_offsets_stay_exact_after_frontmatter() {
    let tick = '\u{60}';
    let src = format!(
        "---\ntitle: Code Doc\n---\n# Code\n\n{0}{0}{0}rust\nfn main() {{}}\n{0}{0}{0}\n",
        tick
    );
    let (headings, _, copy) = markdown_index(&src);
    assert_eq!(headings.len(), 1);
    assert_eq!(headings[0].offset, src.find("# Code").unwrap());
    let range = copy.verified_body_range(&src, 0, false, "fn main() {}\n").unwrap();
    assert_eq!(&src[range], "fn main() {}\n");
}
