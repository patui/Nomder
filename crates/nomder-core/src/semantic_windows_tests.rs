use super::*;
use crate::{
    disk_pages::Source,
    paging::PAGE_BYTES,
    source_windows::{Bias, Ranges},
};
use pulldown_cmark::{Options, Parser};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};

struct TestDir(PathBuf);
impl TestDir {
    fn new() -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "nomder-semantics-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn in_slices(source: &str, origin: u64, step: usize) -> Plan {
    let mut scan = Scan::for_range(origin..origin + source.len() as u64);
    let mut start = 0;
    while start < source.len() {
        let mut end = (start + step).min(source.len());
        while !source.is_char_boundary(end) {
            end += 1;
        }
        if scan
            .push(origin + start as u64, &source[start..end])
            .is_err()
        {
            break;
        }
        start = end;
    }
    scan.finish()
}

fn spans_from_parser_match(source: &str, origin: u64, units: &[Unit]) {
    let whole: Vec<_> = Parser::new_ext(source, Options::ENABLE_TABLES).collect();
    let split: Vec<_> = units
        .iter()
        .flat_map(|u| {
            let lo = (u.range.start - origin) as usize;
            let hi = (u.range.end - origin) as usize;
            assert!(hi - lo <= MAX_UNIT_BYTES);
            assert!(source.is_char_boundary(lo) && source.is_char_boundary(hi));
            Parser::new_ext(&source[lo..hi], Options::ENABLE_TABLES)
        })
        .collect();
    assert_eq!(whole, split);
    assert!(units.windows(2).all(|p| p[0].range.end <= p[1].range.start));
}

#[test]
fn actual_page_reads_preserve_fence_table_and_list_as_complete_semantic_units() {
    let temp = TestDir::new();
    let path = temp.0.join("mixed.md");
    let mut content = String::from("# Source bounds\r\n\r\n");
    let code = content.len();
    content.push_str("````rust\r\n");
    content.push_str(&"let x = \"literal | table [link] $math\"; // 中文\r\n".repeat(900));
    content.push_str("```\r\npipe | and shorter marker stay literal\r\n   ````\r\n\r\n");
    let table = content.len();
    content.push_str("| Title | Value |\r\n| :--- | ---: |\r\n");
    content.push_str(&"| Row 中文内容 | 123456789012345678901234567890 |\r\n".repeat(900));
    content.push_str("\r\n");
    let list = content.len();
    content.push_str(&"- A complete tight list item with 中文 and words\r\n".repeat(900));
    content.push_str("\r\nLast plain paragraph.\r\n");
    let mut bytes = vec![0xef, 0xbb, 0xbf];
    bytes.extend_from_slice(content.as_bytes());
    fs::write(&path, &bytes).unwrap();
    let no = AtomicBool::new(false);
    let ranges = Ranges::build(Source::open(&path).unwrap(), &no).unwrap();
    let spans: Vec<_> = ranges.ranges().collect();
    assert!(spans.len() >= 4);
    let mut scan = Scan::for_range(3..bytes.len() as u64);
    for page in &spans {
        let chunk = ranges
            .accept(ranges.read(page.start, Bias::After, 0, 0, &no).unwrap())
            .unwrap();
        assert_eq!(&chunk[0].0, page);
        scan.push(page.start, &chunk[0].1).unwrap();
    }
    let Plan::Ready(units) = scan.finish() else {
        panic!("safe actual disk ranges rejected");
    };
    assert_eq!(
        units.iter().map(|u| u.kind).collect::<Vec<_>>(),
        [
            Kind::Heading,
            Kind::FencedCode,
            Kind::Table,
            Kind::TightList,
            Kind::Paragraph
        ]
    );
    assert_eq!(
        [
            units[1].range.start,
            units[2].range.start,
            units[3].range.start
        ],
        [code as u64 + 3, table as u64 + 3, list as u64 + 3]
    );
    // Each of these three structures crosses an actual existing disk page boundary.
    assert!(units[1..4].iter().all(|u| {
        spans
            .iter()
            .any(|p| u.range.start < p.end && p.end < u.range.end)
    }));
    spans_from_parser_match(&content, 3, &units);
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

#[test]
fn short_fragments_do_not_close_fences_or_tables_at_incidental_seams() {
    let source = "~~~lang\r\n# is code\r\n~~\r\n~~~ with suffix\r\n   ~~~~\r\n\r\n| One | Two |\r\n| :--- | ---: |\r\n| 中文 | cell |\r\n\r\n- Item one\r\n- Item two\r\n\r\nNext body.";
    for step in 1..=19 {
        let Plan::Ready(units) = in_slices(source, 17, step) else {
            panic!("fragment size {step}");
        };
        assert_eq!(
            units.iter().map(|u| u.kind).collect::<Vec<_>>(),
            [
                Kind::FencedCode,
                Kind::Table,
                Kind::TightList,
                Kind::Paragraph
            ]
        );
        spans_from_parser_match(source, 17, &units);
    }
}

#[test]
fn unsupported_or_ambiguous_constructs_keep_full_compatibility_path() {
    let samples = [
        ("Body\n\n- One\n\n- Two\n", Fallback::Unsupported),
        ("- Outer\n  - Inner\n", Fallback::Unsupported),
        ("- Outer\nlazy continued item\n", Fallback::Unsupported),
        ("1. Ordered list\n", Fallback::Unsupported),
        ("- - -\n", Fallback::Unsupported),
        (
            "| First | Second |\n| --- | --- |\n| missing |\n",
            Fallback::Unsupported,
        ),
        (
            "| First | Second |\n| :--- | ---: |\n| escaped \\| pipe | something |\n",
            Fallback::Unsupported,
        ),
        (
            "| First | Second |\n| :--- | ---: |\n| a | b |\nlazy para\n",
            Fallback::Unsupported,
        ),
        (
            "Before [a-ref]\n\n[a-ref]: https://example.invalid\n",
            Fallback::Unsupported,
        ),
        ("Alpha\n----------\n", Fallback::Unsupported),
        ("A body with $formula$\n", Fallback::Unsupported),
        ("<div>Raw block</div>\n", Fallback::Unsupported),
        (
            "A bare https://example.invalid path\n",
            Fallback::Unsupported,
        ),
        ("A bare WWW.example.invalid path\n", Fallback::Unsupported),
        ("~~~rust\nnever closed\n", Fallback::OpenFence),
    ];
    for (text, why) in samples {
        assert_eq!(in_slices(text, 0, 3), Plan::Compatibility(why), "{text:?}");
    }
}

#[test]
fn malformed_sequence_and_budgets_never_publish_partial_semantics() {
    let no = Plan::Compatibility(Fallback::Coverage);
    let mut gap = Scan::for_range(10..30);
    scan_ok(&mut gap, 10, "A\n");
    assert_eq!(gap.push(14, "Something"), Err(Fallback::Coverage));
    assert_eq!(gap.finish(), no);
    let mut overlap = Scan::for_range(0..50);
    scan_ok(&mut overlap, 0, "A\n");
    assert_eq!(overlap.push(0, "B\n"), Err(Fallback::Coverage));
    assert_eq!(overlap.finish(), Plan::Compatibility(Fallback::Coverage));
    let mut truncated = Scan::for_range(0..10);
    scan_ok(&mut truncated, 0, "Hi.\n");
    assert_eq!(truncated.finish(), Plan::Compatibility(Fallback::Coverage));
    assert_eq!(
        in_slices(&"a".repeat(MAX_LINE_BYTES + 1), 0, PAGE_BYTES / 4),
        Plan::Compatibility(Fallback::LineBudget)
    );
    let large = format!(
        "```text\n{}```\n",
        "code payload here.\n".repeat(MAX_UNIT_BYTES / 19 + 3)
    );
    assert_eq!(
        in_slices(&large, 0, PAGE_BYTES),
        Plan::Compatibility(Fallback::UnitBudget)
    );
    let dense = "# Heading\n".repeat(MAX_UNITS + 1);
    assert_eq!(
        in_slices(&dense, 0, PAGE_BYTES),
        Plan::Compatibility(Fallback::IndexBudget)
    );
}

fn scan_ok(scan: &mut Scan, start: u64, text: &str) {
    scan.push(start, text).unwrap();
}

#[test]
fn accepted_transitions_match_whole_parser_for_markup_and_blank_line_combinations() {
    let supported = [
        "# Plain title\n",
        "A paragraph with a line break.  \nA second line.\n",
        "```rust\nlet a = 123;\n```\n",
        "| First | Second |\n| --- | --- |\n| A | B |\n",
        "- One\n- Two\n",
    ];
    let mut ready = 0;
    let mut fallback = 0;
    for a in supported {
        for b in supported {
            for sep in ["", "\n", "\n\r\n"] {
                let text = format!("{a}{sep}{b}");
                for size in [2, 7, 31] {
                    match in_slices(&text, 0, size) {
                        Plan::Ready(units) => {
                            spans_from_parser_match(&text, 0, &units);
                            ready += 1;
                        }
                        Plan::Compatibility(Fallback::Unsupported) => fallback += 1,
                        other => panic!("{other:?}: {text:?}"),
                    }
                }
            }
        }
    }
    assert!(
        ready >= 110 && fallback > 0,
        "ready={ready}, fallback={fallback}"
    );
}
