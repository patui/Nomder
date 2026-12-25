//! Framework 2 (Document Projection Layer) regression proofs for:
//! - Issue #109: Editing content in Live Edit must not flicker/unmount structural markers.
//! - Issue #111: Window resize must never revert rendered Live Edit content to Markdown source.
use super::*;
use crate::app_log;
use crate::menu_tests::{Fixture, runtime, settle};
use rune::{Key, KeyEvent, Mods};

fn mounted_keys(rt: &rune::Runtime<State>, prefix: &str) -> Vec<String> {
    let mut keys: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting)
        .filter_map(|e| e.key.clone().filter(|k| k.starts_with(prefix)))
        .collect();
    keys.sort();
    keys
}

#[test]
fn issue_109_live_edit_typing_preserves_mounted_markers_on_first_frame() {
    let f = Fixture::new();
    let raw = concat!(
        "# Heading Title

",
        "Paragraph SECRET_DOC_TOKEN_109 alpha.

",
        "- [ ] Task alpha
",
        "- [x] Task beta
",
        "- Bullet item
",
        "1. Numbered item

",
        "> Quoted text

",
        "---

",
        "| Col A | Col B |
",
        "| --- | --- |
",
        "| One | Two |

",
        "```rust
fn main() {}
```
"
    );
    let path = f.file("SECRET_PATH_109.md", raw);
    let mut rt = runtime(&[path]);
    rt.set_viewport((960., 760.), 1.);
    settle(&mut rt);
    rt.click("mode-live");
    settle(&mut rt);

    let baseline_tasks = mounted_keys(&rt, "live-task-");
    let baseline_markers = mounted_keys(&rt, "live-list-marker-");
    let baseline_rules = mounted_keys(&rt, "live-rule-");
    let baseline_tables = mounted_keys(&rt, "live-table-");
    assert_eq!(baseline_tasks.len(), 2, "expected 2 certified task checkboxes");
    assert_eq!(baseline_markers.len(), 2, "expected bullet + numbered list markers");
    assert_eq!(baseline_rules.len(), 1, "expected horizontal rule");
    assert!(!baseline_tables.is_empty(), "expected native table");

    let field_model_before = rt
        .state
        .active_doc()
        .unwrap()
        .live
        .as_ref()
        .unwrap()
        .field
        .model_id();

    // Place caret inside the paragraph (intra-line edits).
    let caret = raw.find("alpha").unwrap();
    rt.click("input");
    rt.update(|s, _| {
        let d = s.active_doc_mut().unwrap();
        d.editor_mut().set_selection(caret, caret);
        d.sync_live();
    });
    settle(&mut rt);

    let log_start = app_log::captured().len();

    // Type ASCII, CJK, and Backspace — inspect the VERY FIRST frame after each edit
    // (before settle!) to verify zero single-frame unmount flicker.
    for ev in [
        KeyEvent { key: Key::Text("Z".into()), mods: Mods::NONE },
        KeyEvent { key: Key::Text("中".into()), mods: Mods::NONE },
        KeyEvent { key: Key::Backspace, mods: Mods::NONE },
    ] {
        rt.key(ev);
        // Immediate first-frame check (no settle yet):
        assert_eq!(
            mounted_keys(&rt, "live-task-"),
            baseline_tasks,
            "task checkboxes must stay mounted on the immediate edit frame"
        );
        assert_eq!(
            mounted_keys(&rt, "live-list-marker-"),
            baseline_markers,
            "list markers must stay mounted on the immediate edit frame"
        );
        assert_eq!(
            mounted_keys(&rt, "live-rule-"),
            baseline_rules,
            "horizontal rule must stay mounted on the immediate edit frame"
        );
        assert_eq!(
            rt.state.active_doc().unwrap().live.as_ref().unwrap().field.model_id(),
            field_model_before,
            "native field must stay mounted in place across edits"
        );
        settle(&mut rt);
        assert_eq!(mounted_keys(&rt, "live-task-"), baseline_tasks);
        assert_eq!(mounted_keys(&rt, "live-list-marker-"), baseline_markers);
        assert_eq!(mounted_keys(&rt, "live-rule-"), baseline_rules);
    }

    // Verify checkbox remains interactive after edits.
    rt.click(&baseline_tasks[0]);
    settle(&mut rt);
    assert!(
        rt.state.active_doc().unwrap().editor().text.contains("- [x] Task alpha"),
        "certified task checkbox must still toggle canonical Markdown"
    );

    // Verify bounded, privacy-safe diagnostics were emitted.
    let records = app_log::captured();
    let recent = records.get(log_start..).unwrap_or(&records[..]);
    assert!(
        recent.iter().any(|r| r.contains("live_projection") && r.contains("projection_update")),
        "expected live_projection projection_update event"
    );
    assert!(
        recent.iter().any(|r| r.contains("live_projection") && r.contains("rows_certified")),
        "expected live_projection rows_certified event"
    );
    for r in recent {
        assert!(!r.contains("SECRET_DOC_TOKEN_109"), "log leaked document content: {r}");
        assert!(!r.contains("SECRET_PATH_109"), "log leaked file path: {r}");
    }
}

#[test]
fn issue_111_window_resize_preserves_semantic_projection_and_native_objects() {
    let f = Fixture::new();
    let mut raw = String::from("# Resize Proof SECRET_DOC_TOKEN_111

");
    for level in 0..18 {
        for _ in 0..level {
            raw.push_str("  ");
        }
        raw.push_str(&format!("- Nested level {level} 中文😀
"));
    }
    raw.push_str(concat!(
        "
- [ ] Task one
",
        "- [x] Task two

",
        "> Quote block

",
        "---

",
        "| H1 | H2 |
",
        "| --- | --- |
",
        "| C1 | C2 |

",
        "![Alt](missing.png)

",
        "$$
E = mc^2
$$

",
        "```mermaid
graph TD
  A --> B
```

",
        "```rust
let x = 42;
```
"
    ));

    let path = f.file("SECRET_PATH_111.md", &raw);
    let mut rt = runtime(&[path]);
    rt.set_viewport((1100., 760.), 1.);
    settle(&mut rt);
    rt.click("mode-live");
    settle(&mut rt);

    let (baseline_visible, baseline_tasks) = {
        let d = rt.state.active_doc().unwrap();
        let l = d.live.as_ref().unwrap();
        assert_eq!(l.view.raw_blocks.len(), 0, "baseline should have 0 raw fallback blocks");
        assert_eq!(l.view.tables.len(), 1);
        assert_eq!(l.view.images.len(), 1);
        assert_eq!(l.view.math_objects.len(), 1);
        assert_eq!(l.view.diagram_objects.len(), 1);
        (l.view.visible.clone(), mounted_keys(&rt, "live-task-"))
    };
    assert_eq!(baseline_tasks.len(), 2);

    let log_start = app_log::captured().len();

    // Repeated resize across wide -> narrow -> very narrow -> extreme sliver -> wide -> medium.
    for &(w, h, expect_tasks_mounted) in &[
        (420., 580., true),
        (320., 520., true),
        (72., 480., false), // narrow sliver: list/task markers deferred, semantic projection still intact
        (48., 480., false), // extreme sliver: all markers deferred, semantic projection still intact
        (1200., 800., true),
        (420., 580., true),
        (900., 700., true),
    ] {
        rt.set_viewport((w, h), 1.);
        // Immediate frame check on normal/narrow widths: semantic projection unchanged.
        {
            let d = rt.state.active_doc().unwrap();
            let l = d.live.as_ref().unwrap();
            assert_eq!(d.editor().text, raw, "resize ({w}x{h}) must not alter source bytes");
            assert_eq!(l.view.visible, baseline_visible, "resize ({w}x{h}) must not alter projected text");
            assert_eq!(l.view.raw_blocks.len(), 0, "resize ({w}x{h}) must not create raw fallback blocks");
            assert_eq!(l.view.tables.len(), 1, "resize ({w}x{h}) must preserve table object");
            assert_eq!(l.view.images.len(), 1, "resize ({w}x{h}) must preserve image object");
            assert_eq!(l.view.math_objects.len(), 1, "resize ({w}x{h}) must preserve math object");
            assert_eq!(l.view.diagram_objects.len(), 1, "resize ({w}x{h}) must preserve mermaid object");
            assert!(
                mounted_keys(&rt, "live-verbatim-row-fallback").is_empty(),
                "resize ({w}x{h}) must never mount verbatim fallback"
            );
        }
        settle(&mut rt);
        {
            let d = rt.state.active_doc().unwrap();
            let l = d.live.as_ref().unwrap();
            assert_eq!(d.editor().text, raw, "settled resize ({w}x{h}) must not alter source bytes");
            assert_eq!(l.view.visible, baseline_visible, "settled resize ({w}x{h}) must not alter projected text");
            assert_eq!(l.view.raw_blocks.len(), 0, "settled resize ({w}x{h}) must keep 0 raw fallback blocks");
            assert_eq!(l.view.tables.len(), 1);
            assert_eq!(l.view.images.len(), 1);
            assert_eq!(l.view.math_objects.len(), 1);
            assert_eq!(l.view.diagram_objects.len(), 1);
        }
        if expect_tasks_mounted {
            assert_eq!(
                mounted_keys(&rt, "live-task-"),
                baseline_tasks,
                "settled resize ({w}x{h}) must keep task checkboxes mounted"
            );
        } else if w <= 50. {
            let records = app_log::captured();
            assert!(
                records.iter().any(|r| r.contains("live_projection") && (r.contains("sliver_width") || r.contains("hidden_markers"))),
                "expected live_projection sliver boundary diagnostic"
            );
        }
    }

    // Verify editing and checkbox interaction still work cleanly after resize storm.
    rt.click(&baseline_tasks[0]);
    settle(&mut rt);
    assert!(rt.state.active_doc().unwrap().editor().text.contains("- [x] Task one"));

    // Undo restores exact original source bytes.
    rt.key(KeyEvent {
        key: Key::Command('z'),
        mods: Mods { ctrl: true, cmd: true, ..Mods::NONE },
    });
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().editor().text, raw);

    // Diagnostics: resize_reflow + zero leaks (sliver_width already verified immediately after sliver step).
    let records = app_log::captured();
    let recent = records.get(log_start..).unwrap_or(&records[..]);
    assert!(
        recent.iter().any(|r| r.contains("live_projection") && r.contains("resize_reflow")),
        "expected live_projection resize_reflow event"
    );
    for r in recent {
        assert!(!r.contains("SECRET_DOC_TOKEN_111"), "log leaked document content: {r}");
        assert!(!r.contains("SECRET_PATH_111"), "log leaked file path: {r}");
    }
}
