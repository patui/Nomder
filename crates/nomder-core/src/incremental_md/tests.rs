//! Regression corpus and synthetic benchmark for incremental Markdown indexing (#223).

use super::*;

fn synthetic_large_markdown(sections: usize) -> String {
    let mut out = String::with_capacity(sections * 260);
    out.push_str("---\ntitle: 性能测试文档 🚀\ntags: [rust, markdown]\n---\n\n");
    for i in 0..sections {
        out.push_str(&format!("## 第 {i} 节 Section {i} ✨\n\n"));
        out.push_str("正文包含 **中文加粗**、*斜体*、`inline_code`、~~删除线~~ 与 [参考链接][ref-1] 和 [普通链接](https://example.com).\n");
        out.push_str("> 引用层 > 嵌套引用 🇯🇵👩‍💻\n");
        out.push_str("- 一级列表项\n  - 嵌套列表项 1\n    1. 深层有序项\n");
        out.push_str(&format!("| 列A | 列B |\n| --- | --- |\n| **数据** | `cell_{i}` |\n"));
        out.push_str(&format!("```rust\nfn item_{i}() -> usize {{ {i} }}\n```\n\n"));
    }
    out.push_str("[ref-1]: https://example.com/ref\n");
    out
}

fn assert_matches_cold_build(index: &IncrementalMdIndex, source: &str) {
    let full_window = VisibleWindow::new(0, usize::MAX / 2, 0);
    let (cold, _) = IncrementalMdIndex::build(
        index.doc_id(),
        index.revision(),
        index.generation(),
        source,
        full_window,
        StepBudget::unlimited(),
    );
    assert_eq!(index.line_count(), cold.line_count(), "line count mismatch");
    assert_eq!(index.byte_len(), cold.byte_len(), "byte_len mismatch");
    for (i, (inc, ref_line)) in index.lines().iter().zip(cold.lines().iter()).enumerate() {
        assert_eq!(inc.start, ref_line.start, "line {i} start mismatch");
        assert_eq!(inc.end, ref_line.end, "line {i} end mismatch");
        assert_eq!(inc.next_start, ref_line.next_start, "line {i} next_start mismatch");
        assert_eq!(inc.crlf, ref_line.crlf, "line {i} crlf mismatch");
        assert_eq!(inc.entry_state, ref_line.entry_state, "line {i} entry_state mismatch");
        assert_eq!(inc.exit_state, ref_line.exit_state, "line {i} exit_state mismatch");
        assert_eq!(inc.kind, ref_line.kind, "line {i} kind mismatch");
        if !inc.dirty {
            assert_eq!(inc.tokens, ref_line.tokens, "line {i} tokens mismatch");
        }
    }
}

#[test]
fn cjk_emoji_crlf_nested_lists_tables_references_and_frontmatter() {
    let doc = concat!(
        "---\r\n",
        "title: 中文标题 🚀\r\n",
        "---\r\n",
        "# 标题 **重点**\r\n",
        "> 引用 > 二级引用 👩‍👩‍👧‍👦\r\n",
        "- 列表项\r\n",
        "  - 嵌套列表 `code`\r\n",
        "    1. 有序项\r\n",
        "| 表头 | 值 |\r\n",
        "| --- | --- |\r\n",
        "| 单元格 | [参考][r1] |\r\n",
        "~~~python\r\n",
        "print('你好 🌍')\r\n",
        "~~~\r\n",
        "[r1]: https://example.com\r\n",
    );
    let vis = VisibleWindow::new(0, 50, 10);
    let (index, report) = IncrementalMdIndex::build(1, 1, 1, doc, vis, StepBudget::unlimited());
    assert_eq!(report.scope, InvalidationScope::Full);
    assert_eq!(index.dirty_count(), 0);
    assert!(index.lines()[0].crlf);
    assert_eq!(index.lines()[0].kind, LineBlockKind::FrontmatterDelim);
    assert_eq!(index.lines()[1].kind, LineBlockKind::FrontmatterBody);
    assert_eq!(index.lines()[2].kind, LineBlockKind::FrontmatterDelim);
    assert_eq!(index.lines()[3].kind, LineBlockKind::Heading(1));
    assert_eq!(index.lines()[4].kind, LineBlockKind::Blockquote);
    assert_eq!(index.lines()[5].kind, LineBlockKind::ListItem);
    assert_eq!(index.lines()[8].kind, LineBlockKind::TableRow);
    assert_eq!(index.lines()[11].kind, LineBlockKind::FenceOpen);
    assert_eq!(index.lines()[12].kind, LineBlockKind::FenceBody);
    assert_eq!(index.lines()[13].kind, LineBlockKind::FenceClose);
    assert_eq!(index.lines()[14].kind, LineBlockKind::LinkDef);

    let spans = index.visible_spans(0..index.line_count());
    assert!(!spans.is_empty());
    assert!(spans.windows(2).all(|w| w[0].end <= w[1].start));
    for s in spans {
        assert!(doc.is_char_boundary(s.start) && doc.is_char_boundary(s.end));
    }
}

#[test]
fn localized_edit_invalidates_only_local_lines_without_touching_suffix() {
    let mut doc = synthetic_large_markdown(400);
    let full_vis = VisibleWindow::new(0, 10_000, 0);
    let (mut index, _) = IncrementalMdIndex::build(7, 1, 1, &doc, full_vis, StepBudget::unlimited());
    assert_eq!(index.dirty_count(), 0);
    assert!(index.line_count() > 5_000);

    let needle = "正文包含 **中文加粗**";
    let pos = doc.find(needle).expect("needle present");
    let insert = "增量更新";
    doc.insert_str(pos, insert);
    let edit_line = index.line_for_byte(pos);
    let vis = VisibleWindow::new(edit_line.saturating_sub(20), edit_line + 40, 32);

    let report = index.apply_edit(
        &doc,
        EditDelta {
            start: pos,
            old_end: pos,
            new_end: pos + insert.len(),
            new_revision: 2,
        },
        2,
        vis,
        StepBudget::default(),
    );

    assert_eq!(report.scope, InvalidationScope::Local);
    assert_eq!(report.propagated_lines, 0);
    assert!(report.recomputed_lines <= 2, "expected <=2 recomputed lines, got {}", report.recomputed_lines);
    assert!(report.cached_hit_lines >= 50);
    assert_eq!(report.dirty_remaining, 0);
    assert_matches_cold_build(&index, &doc);
}

#[test]
fn toggling_fence_at_top_propagates_and_matches_full_parse() {
    let mut doc = synthetic_large_markdown(300);
    let vis_top = VisibleWindow::new(0, 60, 32);
    let (mut index, _) = IncrementalMdIndex::build(9, 1, 1, &doc, vis_top, StepBudget::new(256));

    let insert_at = doc.find("## 第 0 节").expect("first heading");
    let fence = "```rust\n";
    doc.insert_str(insert_at, fence);

    let report = index.apply_edit(
        &doc,
        EditDelta {
            start: insert_at,
            old_end: insert_at,
            new_end: insert_at + fence.len(),
            new_revision: 2,
        },
        2,
        vis_top,
        StepBudget::new(200),
    );
    assert_eq!(report.scope, InvalidationScope::Propagated);
    assert!(report.propagated_lines > 0, "opening a fence must propagate downstream");

    while index.dirty_count() > 0 {
        let step = index.step_idle(&doc, vis_top, StepBudget::new(512));
        assert!(step.recomputed_lines > 0);
    }
    assert_matches_cold_build(&index, &doc);

    doc.replace_range(insert_at..insert_at + fence.len(), "");
    let report2 = index.apply_edit(
        &doc,
        EditDelta {
            start: insert_at,
            old_end: insert_at + fence.len(),
            new_end: insert_at,
            new_revision: 3,
        },
        3,
        vis_top,
        StepBudget::unlimited(),
    );
    assert_eq!(report2.scope, InvalidationScope::Propagated);
    while index.dirty_count() > 0 {
        index.step_idle(&doc, vis_top, StepBudget::unlimited());
    }
    assert_matches_cold_build(&index, &doc);
}

#[test]
fn scroll_and_resize_at_same_revision_perform_zero_reparse() {
    let doc = synthetic_large_markdown(200);
    let vis1 = VisibleWindow::new(0, 80, 32);
    let (mut index, init) = IncrementalMdIndex::build(3, 10, 1, &doc, vis1, StepBudget::new(256));
    assert!(init.recomputed_lines > 0);
    assert!(init.dirty_remaining > 0, "distant lines remain deferred on cold build");

    let vis_same = VisibleWindow::new(10, 70, 16);
    let hit = index.sync_source(&doc, 10, 1, None, vis_same, StepBudget::default());
    assert_eq!(hit.scope, InvalidationScope::None);
    assert_eq!(hit.recomputed_lines, 0);
    assert_eq!(hit.cached_hit_lines, hit.visible_lines);

    let vis_far = VisibleWindow::new(2000, 2040, 16);
    let far = index.sync_source(&doc, 10, 1, None, vis_far, StepBudget::default());
    assert_eq!(far.scope, InvalidationScope::None);
    assert_eq!(far.recomputed_lines, vis_far.expanded(index.line_count()).len());

    let far_hit = index.sync_source(&doc, 10, 1, None, VisibleWindow::new(2005, 2035, 8), StepBudget::default());
    assert_eq!(far_hit.recomputed_lines, 0);
    assert_eq!(far_hit.cached_hit_lines, far_hit.visible_lines);
}

#[test]
fn scheduler_rejects_stale_revisions_and_tracks_superseded_jobs() {
    let mut sched = IncrementalScheduler::new();
    let s1 = sched.schedule(42, 1);
    let s2 = sched.schedule(42, 2);
    assert_eq!(sched.stats().superseded, 1);
    assert!(!sched.is_live(s1));
    assert!(sched.is_live(s2));

    assert!(!sched.accept(s1));
    assert_eq!(sched.stats().stale_dropped, 1);

    assert!(sched.accept(s2));
    assert_eq!(sched.stats().accepted, 1);
    assert!(!sched.has_in_flight());

    let s3 = sched.schedule(42, 3);
    sched.cancel_in_flight();
    assert!(!sched.accept(s3));
    assert_eq!(sched.stats().stale_dropped, 2);
    assert_eq!(sched.stats().superseded, 2);
}

#[test]
fn benchmark_full_vs_incremental_on_large_markdown_fixture() {
    let mut doc = synthetic_large_markdown(600);
    let full_window = VisibleWindow::new(0, 20_000, 0);
    let (mut index, cold) = IncrementalMdIndex::build(99, 1, 1, &doc, full_window, StepBudget::unlimited());
    assert!(index.line_count() >= 8_000);

    let anchor = doc.find("## 第 300 节").expect("middle section") + 15;
    let vis_mid = VisibleWindow::new(
        index.line_for_byte(anchor).saturating_sub(30),
        index.line_for_byte(anchor) + 30,
        32,
    );

    let mut total_inc_us = 0u64;
    let mut total_inc_lines = 0usize;
    let mut rev = 1u64;
    for step in 0..50u64 {
        rev += 1;
        let ch = if step % 2 == 0 { "a" } else { "中" };
        doc.insert_str(anchor, ch);
        let r = index.apply_edit(
            &doc,
            EditDelta {
                start: anchor,
                old_end: anchor,
                new_end: anchor + ch.len(),
                new_revision: rev,
            },
            rev,
            vis_mid,
            StepBudget::default(),
        );
        assert_eq!(r.scope, InvalidationScope::Local);
        total_inc_us += r.latency_us;
        total_inc_lines += r.recomputed_lines;
    }

    let mut total_full_us = 0u64;
    let mut total_full_lines = 0usize;
    for step in 0..50u64 {
        let (_, r) = IncrementalMdIndex::build(99, rev + step, rev + step, &doc, full_window, StepBudget::unlimited());
        total_full_us += r.latency_us;
        total_full_lines += r.recomputed_lines;
    }

    println!(
        "BENCHMARK #223 ({} lines, {} bytes, 50 localized edits): full_lines={}, inc_lines={} ({:.2}% reduction), full_us={}, inc_us={} (cold_1x_us={})",
        index.line_count(),
        doc.len(),
        total_full_lines,
        total_inc_lines,
        100.0 * (1.0 - (total_inc_lines as f64 / total_full_lines.max(1) as f64)),
        total_full_us,
        total_inc_us,
        cold.latency_us,
    );

    assert!(total_inc_lines * 100 < total_full_lines, "incremental work must be <1% of full re-tokenization");
    assert_matches_cold_build(&index, &doc);
}

#[test]
fn multiline_insert_and_delete_across_crlf_and_nested_fences() {
    let mut doc = "Line 0\r\nLine 1\r\n````markdown\r\n```rust\r\nfn a() {}\r\n```\r\n````\r\nEnd\r\n".to_string();
    let vis = VisibleWindow::new(0, 30, 8);
    let (mut index, _) = IncrementalMdIndex::build(5, 1, 1, &doc, vis, StepBudget::unlimited());
    assert_matches_cold_build(&index, &doc);
    assert_eq!(index.lines()[2].kind, LineBlockKind::FenceOpen);
    assert_eq!(index.lines()[3].kind, LineBlockKind::FenceBody);
    assert_eq!(index.lines()[5].kind, LineBlockKind::FenceBody);
    assert_eq!(index.lines()[6].kind, LineBlockKind::FenceClose);

    // Insert multiple CRLF lines inside the nested fence.
    let pos = doc.find("fn a()").expect("fn a");
    let ins = "// comment 1\r\n// 中文注释 2\r\n";
    doc.insert_str(pos, ins);
    let r = index.apply_edit(
        &doc,
        EditDelta { start: pos, old_end: pos, new_end: pos + ins.len(), new_revision: 2 },
        2,
        vis,
        StepBudget::unlimited(),
    );
    assert_eq!(r.scope, InvalidationScope::Local);
    assert_matches_cold_build(&index, &doc);

    // Delete across a CRLF boundary.
    let del_start = doc.find("Line 1").expect("Line 1");
    let del_end = del_start + "Line 1\r\n".len();
    doc.replace_range(del_start..del_end, "");
    let _ = index.apply_edit(
        &doc,
        EditDelta { start: del_start, old_end: del_end, new_end: del_start, new_revision: 3 },
        3,
        vis,
        StepBudget::unlimited(),
    );
    assert_matches_cold_build(&index, &doc);
}

#[test]
fn frontmatter_toggle_at_line_zero_propagates_and_matches_cold_build() {
    let mut doc = "title: A\n---\n# Heading\nBody\n".to_string();
    let vis = VisibleWindow::new(0, 20, 4);
    let (mut index, _) = IncrementalMdIndex::build(6, 1, 1, &doc, vis, StepBudget::unlimited());
    assert_eq!(index.lines()[0].kind, LineBlockKind::Paragraph);

    let open = "---\n";
    doc.insert_str(0, open);
    let r = index.apply_edit(
        &doc,
        EditDelta { start: 0, old_end: 0, new_end: open.len(), new_revision: 2 },
        2,
        vis,
        StepBudget::unlimited(),
    );
    assert_eq!(r.scope, InvalidationScope::Propagated);
    assert_eq!(index.lines()[0].kind, LineBlockKind::FrontmatterDelim);
    assert_eq!(index.lines()[1].kind, LineBlockKind::FrontmatterBody);
    assert_eq!(index.lines()[2].kind, LineBlockKind::FrontmatterDelim);
    assert_eq!(index.lines()[3].kind, LineBlockKind::Heading(1));
    assert_matches_cold_build(&index, &doc);
}
