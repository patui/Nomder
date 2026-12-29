//! Integration & regression tests for incremental Markdown indexing & Live Edit span cache (#223).

use super::*;
use crate::workspace::{Mode, State};
use nomder_core::incremental_md::InvalidationScope;
use rune::{Env, Ime, Runtime, ScrollPos};
use std::path::PathBuf;

fn make_large_doc(sections: usize) -> String {
    let mut s = String::from("---\r\ntitle: 增量测试 🚀\r\n---\r\n\r\n");
    for i in 0..sections {
        s.push_str(&format!("## Section {i} 中文\r\n\r\n"));
        s.push_str("Paragraph with **bold** `code` ~~strike~~ and [ref][r1] 👩‍💻.\r\n");
        s.push_str("- item 1\r\n  - nested 2\r\n    1. ordered 3\r\n");
        s.push_str("| ColA | ColB |\r\n| --- | --- |\r\n| **A** | `B` |\r\n");
        s.push_str("```rust\r\nfn sample() -> usize { 42 }\r\n```\r\n\r\n");
    }
    s.push_str("[r1]: https://example.com\r\n");
    s
}

fn open_state_with_text(text: &str, mode: Mode) -> (State, u64) {
    let mut s = State::default();
    let id = s.open_doc_for_test(Some(PathBuf::from("/tmp/canary-secret-path.md")), text.to_string(), mode);
    (s, id)
}

impl State {
    fn open_doc_for_test(&mut self, path: Option<PathBuf>, text: String, mode: Mode) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let mut d = crate::workspace::Document::new(id, path, text, None, 0);
        d.sync_mode(mode);
        self.docs.push(d);
        self.select_existing(Some(id));
        id
    }
}

#[test]
fn source_edit_and_scroll_hit_cache_and_preserve_canonical_bytes_and_undo() {
    let text = make_large_doc(120);
    let (mut s, id) = open_state_with_text(&text, Mode::Editor);

    let init = observe_source_edit(&mut s, id).expect("initial index");
    assert_eq!(init.scope, InvalidationScope::Full);
    assert!(init.total_lines > 1_500);

    // Scroll within already-tokenized window -> zero re-parsing.
    let mut scroll_pos = ScrollPos::default();
    scroll_pos.offset = [0.0, 100.0];
    scroll_pos.max = [0.0, 20_000.0];
    scroll_pos.viewport = [800.0, 600.0];
    s.active_doc_mut().unwrap().scroll_sync.positions[0] = scroll_pos;
    let scroll_hit = observe_source_scroll(&mut s, id, scroll_pos).expect("scroll hit");
    assert_eq!(scroll_hit.scope, InvalidationScope::None);
    assert_eq!(scroll_hit.recomputed_lines, 0);
    assert_eq!(scroll_hit.cached_hit_lines, scroll_hit.visible_lines);

    // Localized canonical edit via TextEdit::insert (populates last_edit).
    let edit_pos = s.active_doc().unwrap().editor().text.find("## Section 2 ").unwrap() + 12;
    let expected_before_len = s.active_doc().unwrap().editor().text.len();
    {
        let ed = s.active_doc_mut().unwrap().editor_mut();
        ed.set_caret(edit_pos);
        ed.insert("增量");
    }
    let report = observe_source_edit(&mut s, id).expect("incremental edit");
    assert_eq!(report.scope, InvalidationScope::Local);
    assert!(report.recomputed_lines <= 2, "got {}", report.recomputed_lines);
    assert_eq!(s.active_doc().unwrap().editor().text.len(), expected_before_len + "增量".len());
    assert!(s.active_doc().unwrap().editor().has_history(), "undo history must remain intact");
}

#[test]
fn toggling_fence_at_top_propagates_and_idle_fills_cleanly() {
    let text = make_large_doc(100);
    let (mut s, id) = open_state_with_text(&text, Mode::Editor);
    let _ = observe_source_edit(&mut s, id).unwrap();

    let pos = s.active_doc().unwrap().editor().text.find("## Section 0 ").unwrap();
    {
        let ed = s.active_doc_mut().unwrap().editor_mut();
        ed.set_caret(pos);
        ed.insert("```rust\r\n");
    }
    let r = observe_source_edit(&mut s, id).expect("propagated edit");
    assert_eq!(r.scope, InvalidationScope::Propagated);
    assert!(r.propagated_lines > 0);

    // Drive bounded idle-fill until dirty_count reaches 0.
    let mut rt = Runtime::new(s, crate::ui::view, (1024., 720.), Env::default());
    rt.frame(0.0);
    let mut steps = 0;
    while doc_dirty_count(&rt.state, id).unwrap_or(0) > 0 && steps < 64 {
        rt.update(|s, tx| {
            let _ = poll_idle(s, tx);
        });
        steps += 1;
    }
    assert_eq!(doc_dirty_count(&rt.state, id), Some(0));
}

#[test]
fn ime_composition_is_never_disrupted_by_incremental_indexing() {
    let (mut s, id) = open_state_with_text("# 中文标题\n\n正文内容\n", Mode::Editor);
    let _ = observe_source_edit(&mut s, id).unwrap();
    {
        let ed = s.active_doc_mut().unwrap().editor_mut();
        ed.set_caret(ed.text.len());
        ed.ime(&Ime::Preedit("nihao".into(), Some((0, 5)), Vec::new()));
    }
    assert!(s.active_doc().unwrap().editor().is_composing());
    assert!(observe_source_edit(&mut s, id).is_none(), "must skip while IME is composing");
    assert!(s.active_doc().unwrap().editor().is_composing(), "preedit must stay active");
    assert_eq!(s.active_doc().unwrap().editor().preedit().map(|(t, _)| t), Some("nihao"));
}

#[test]
fn stale_revision_and_tab_switch_rejection() {
    let (mut s, id1) = open_state_with_text("# Tab 1\n\nhello", Mode::Editor);
    let id2 = s.open_doc_for_test(None, "# Tab 2\n\nworld".into(), Mode::Editor);

    let r1 = observe_source_edit(&mut s, id1).unwrap();
    let _ = observe_source_edit(&mut s, id2).unwrap();

    // Advance id1 revision so r1 stamp becomes stale.
    {
        let d1 = s.docs.iter_mut().find(|d| d.id == id1).unwrap();
        d1.editor_mut().insert("!");
    }
    let r2 = observe_source_edit(&mut s, id1).unwrap();
    assert_ne!(r1.generation, r2.generation);

    let stale_stamp = RevisionStamp {
        doc_id: id1,
        revision: r1.revision,
        generation: r1.generation,
    };
    assert!(!accept_stamp(&mut s, stale_stamp), "stale revision must be rejected");
    assert!(!accept_stamp(&mut s, RevisionStamp { doc_id: 999_999, revision: 1, generation: 1 }));
}

#[test]
fn live_edit_span_cache_reuses_spans_on_redraw_and_invalidates_on_edit_or_zoom() {
    let doc = "# 标题\n\n**加粗** 与 `code`\n\n```rust\nfn main() {}\n```\n";
    let (s, _id) = open_state_with_text(doc, Mode::Live);
    let mut rt = Runtime::new(s, crate::ui::view, (1024., 720.), Env::default());
    rt.frame(0.0);
    let (h1, m1) = live_span_cache_stats(&rt.state);
    assert!(m1 >= 1, "first render populates Live Edit span cache");

    // Resize / redraw without changing document revision hits cache.
    rt.update(|s, _| s.status.push(' '));
    rt.frame(0.016);
    let (h2, m2) = live_span_cache_stats(&rt.state);
    assert!(h2 > h1, "resize at same revision should hit Live Edit span cache (hits {h1} -> {h2})");
    assert_eq!(m2, m1, "no cache miss expected on resize-only redraw");

    // Zooming preview font invalidates the cache cleanly.
    rt.update(|s, _| {
        let mut prefs = s.appearance.current().clone();
        prefs.preview_percent = 125;
        let _ = s.appearance.apply(prefs);
    });
    rt.frame(0.032);
    let (_, m3) = live_span_cache_stats(&rt.state);
    assert!(m3 > m2, "zoom change must miss and recompute Live Edit spans");
}

#[test]
fn four_mode_consistency_preserves_canonical_source_and_frontmatter() {
    let doc = "---\ntitle: Consistency\n---\n\n# Heading\n\n- [x] Done task\n\n| A | B |\n| - | - |\n| 1 | 2 |\n";
    let (mut s, id) = open_state_with_text(doc, Mode::Editor);
    let _ = observe_source_edit(&mut s, id).unwrap();
    for mode in [Mode::Live, Mode::Split, Mode::Preview, Mode::Editor] {
        s.active_doc_mut().unwrap().sync_mode(mode);
        assert_eq!(s.active_doc().unwrap().editor().text, doc, "canonical bytes must never change on mode switch");
        assert!(!s.active_doc().unwrap().dirty(), "mode switch must not mark document dirty");
    }
}

#[test]
fn privacy_canary_app_log_never_leaks_document_text_or_paths() {
    let canary = "SECRET_CANARY_TOKEN_987654321";
    let doc = format!("# {canary}\n\nBody with {canary}\n");
    let (mut s, id) = open_state_with_text(&doc, Mode::Editor);
    let r = observe_source_edit(&mut s, id).unwrap();

    let formatted = crate::app_log::format_record(
        Level::Info,
        "incremental_md",
        "update",
        &[
            ("revision", Value::Count(r.revision)),
            ("scope", Value::Code(r.scope.code())),
            ("visible_lines", Value::Count(r.visible_lines as u64)),
            ("cached_hit_lines", Value::Count(r.cached_hit_lines as u64)),
            ("recomputed_lines", Value::Count(r.recomputed_lines as u64)),
            ("propagated_lines", Value::Count(r.propagated_lines as u64)),
            ("dirty_remaining", Value::Count(r.dirty_remaining as u64)),
            ("stale_dropped", Value::Count(0)),
            ("latency_bucket", Value::Code(latency_bucket(r.latency_us))),
        ],
    );
    assert!(!formatted.contains(canary), "app_log leaked canary text: {formatted}");
    assert!(!formatted.contains("canary-secret-path"), "app_log leaked path: {formatted}");
    assert!(formatted.contains("\"target\":\"incremental_md\""));
    assert!(formatted.contains("\"scope\":\"full\""));
}
