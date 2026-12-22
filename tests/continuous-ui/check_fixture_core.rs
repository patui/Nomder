//! Verify the generated fixture contract against the staged read-only core, not the App.
//! rustc --edition 2024 -Awarnings tests/continuous-ui/check_fixture_core.rs -o /tmp/nomder-fixture-core
//! /tmp/nomder-fixture-core /path/to/fixtures
#[path = "../../crates/nomder-core/src/disk_pages.rs"]
mod disk_pages;
#[path = "../../crates/nomder-core/src/paging.rs"]
mod paging;
#[path = "../../crates/nomder-core/src/semantic_windows.rs"]
mod semantic_windows;

use disk_pages::Source;
use semantic_windows::{Fallback, Kind, Plan, Scan};
use std::path::Path;

fn main() {
    let args: Vec<_> = std::env::args_os().collect();
    let root = Path::new(&args[1]);
    for (name, ready) in [
        ("continuous-initial.md", true),
        ("continuous-replacement.md", true),
        ("continuous-compatibility.md", false),
    ] {
        let source = Source::open(&root.join(name)).unwrap();
        let mut scan = source.scan().unwrap();
        let mut semantic = Scan::for_range(0..source.len());
        let mut seen = 0usize;
        let mut early = None;
        loop {
            let Some((page, text)) = scan.next_page().unwrap() else {
                break;
            };
            if seen < 2 {
                assert_eq!(page.end, [24_576, 57_344][seen]);
            }
            seen += 1;
            if let Err(why) = semantic.push(page.start, &text) {
                early = Some((why, page.start, page.end));
                break;
            }
        }
        if ready {
            assert!(early.is_none(), "{early:?}");
            let Plan::Ready(units) = semantic.finish() else {
                panic!("{name}: support expected");
            };
            let fence = units
                .iter()
                .find(|unit| unit.kind == Kind::FencedCode)
                .expect("one complete fenced unit");
            assert_eq!(fence.range.start, 24_576);
            assert!(fence.range.contains(&57_344));
            assert!(units.iter().any(|u| u.kind == Kind::Table));
            assert!(units.iter().any(|u| u.kind == Kind::TightList));
            assert_eq!(units.last().unwrap().kind, Kind::Heading);
            assert_eq!(units.last().unwrap().range.end + 1, source.len()); // final blank LF
            println!(
                "{name}: {seen} actual legacy pages, {} complete semantic units",
                units.len()
            );
        } else {
            let (reason, start, _) = early.expect("unsupported marker near EOF");
            assert_eq!(reason, Fallback::Unsupported);
            assert!(start > source.len() - 32 * 1024);
            assert_eq!(
                semantic.finish(),
                Plan::Compatibility(Fallback::Unsupported)
            );
            println!("{name}: actual fallback after {seen} pages, no partial publication");
        }
    }
}
