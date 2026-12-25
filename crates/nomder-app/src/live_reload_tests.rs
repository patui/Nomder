//! Real headless Runtime tests for seamless live reload reading-position
//! preservation and privacy-safe diagnostics (#101).
use crate::menu_tests::{Fixture, edit, runtime, settle};
use crate::workspace::State;
use rune::Runtime;
use std::{collections::HashSet, fs, path::Path};

fn chapters(range: std::ops::Range<usize>, prefix: &str, body_repeat: usize) -> String {
    range
        .map(|i| {
            format!(
                "## {prefix}Chapter {i:03}\n\n{}\n\n",
                format!("Paragraph body for {prefix}chapter {i:03} with enough words to wrap nicely. ")
                    .repeat(body_repeat)
            )
        })
        .collect()
}

fn watch_reload(rt: &mut Runtime<State>, path: &Path) {
    let canon = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    rt.update(|s, _| {
        s.refresh_watched(&HashSet::from([canon]));
    });
    for _ in 0..6 {
        settle(rt);
        rt.update(|s, tx| {
            s.poll_reload_restore(tx);
        });
    }
    settle(rt);
}

fn atomic_replace(path: &Path, text: &str) {
    let modified = fs::metadata(path).ok().and_then(|m| m.modified().ok());
    let swap = path.with_extension("tmp_reload");
    fs::write(&swap, text).unwrap();
    if let Some(m) = modified {
        let _ = fs::OpenOptions::new()
            .write(true)
            .open(&swap)
            .and_then(|f| f.set_times(fs::FileTimes::new().set_modified(m)));
    }
    #[cfg(windows)]
    let _ = fs::remove_file(path);
    fs::rename(swap, path).unwrap();
}

fn top_visible_heading_index(rt: &Runtime<State>, doc_idx: usize) -> Option<(usize, f32)> {
    let d = &rt.state.docs[doc_idx];
    let scroll_y = rt.scroll_offset_f64(&format!("scroll-{}", d.id))?.1 as f32;
    let origin = d.scroll_sync.preview.content_y.get()?;
    let blocks = d.scroll_sync.preview.block_y.borrow();
    let mut headings: Vec<(f32, usize)> = blocks
        .iter()
        .filter_map(|(&id, &y)| match id {
            crate::workspace::BlockId::Heading(i) => Some((y - origin, i)),
            _ => None,
        })
        .collect();
    headings.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut chosen = *headings.first()?;
    for h in headings {
        if h.0 <= scroll_y + 1.0 {
            chosen = h;
        } else {
            break;
        }
    }
    Some((chosen.1, scroll_y - chosen.0))
}

fn scroll_preview(rt: &mut Runtime<State>, doc_id: u64, dy: f32) {
    let key = format!("scroll-{doc_id}");
    let (x, y) = rt.find(&key).expect("preview viewport mounted");
    rt.wheel(x, y, dy);
    for _ in 0..4 {
        settle(rt);
    }
}

fn reload_logs_since(start: usize) -> Vec<String> {
    crate::app_log::captured()
        .into_iter()
        .skip(start)
        .filter(|line| line.contains(r#""target":"reload""#))
        .collect()
}

#[test]
fn normal_preview_preserves_top_heading_on_insert_and_delete_above() {
    let f = Fixture::new();
    let original = chapters(0..40, "", 3);
    let path = f.file("normal-reload.md", &original);
    let mut rt = runtime(std::slice::from_ref(&path));
    settle(&mut rt);

    let doc_id = rt.state.active_doc().unwrap().id;
    scroll_preview(&mut rt, doc_id, -2400.);
    let (before_idx, before_local) = top_visible_heading_index(&rt, 1).expect("heading visible");
    let before_title = rt.state.docs[1].outline[before_idx].title.clone();
    assert!(before_idx >= 5, "expected scrolled down, got heading {before_idx}");

    // 1. Insert 10 headings at top (in-place write).
    let log_start = crate::app_log::captured().len();
    let inserted = format!("{}{}", chapters(0..10, "Inserted ", 3), original);
    fs::write(&path, &inserted).unwrap();
    watch_reload(&mut rt, &path);

    let (after_idx, after_local) = top_visible_heading_index(&rt, 1).expect("heading after insert");
    let after_title = rt.state.docs[1].outline[after_idx].title.clone();
    assert_eq!(after_title, before_title, "top chapter should stay the same after insert above");
    assert!(
        (after_local - before_local).abs() < 8.0,
        "intra-block offset drifted: {before_local} -> {after_local}"
    );
    assert!(!rt.state.docs[1].dirty() && !rt.state.docs[1].disk_changed);

    let logs = reload_logs_since(log_start);
    assert!(
        logs.iter().any(|l| l.contains(r#""event":"disk_refresh""#) && l.contains(r#""outcome":"reloaded_clean""#) && l.contains(r#""tier":"normal""#)),
        "missing disk_refresh log: {logs:?}"
    );
    assert!(
        logs.iter().any(|l| l.contains(r#""event":"preview_reload_anchor""#) && l.contains(r#""relocation":"shifted""#) && l.contains(r#""restore":"restored""#)),
        "missing preview_reload_anchor restored log: {logs:?}"
    );

    // 2. Delete the 10 inserted headings via atomic rename-over-target.
    atomic_replace(&path, &original);
    watch_reload(&mut rt, &path);
    let (back_idx, back_local) = top_visible_heading_index(&rt, 1).expect("heading after delete");
    assert_eq!(rt.state.docs[1].outline[back_idx].title, before_title);
    assert!(
        (back_local - before_local).abs() < 8.0,
        "intra-block offset drifted on delete: {before_local} -> {back_local}"
    );
}

#[test]
fn normal_preview_anchor_deleted_falls_back_to_previous_heading() {
    let f = Fixture::new();
    let mut md = String::new();
    for i in 0..30 {
        md.push_str(&format!(
            "## Section {i:02}\n\nIntro paragraph for section {i:02}.\n\nUNIQUE_TARGET_PARAGRAPH_{i:02} with plenty of body text to occupy vertical height.\n\n"
        ));
    }
    let path = f.file("fallback.md", &md);
    let mut rt = runtime(std::slice::from_ref(&path));
    settle(&mut rt);

    let doc_id = rt.state.active_doc().unwrap().id;
    // Scroll so a body paragraph under Section 10 is at the top.
    scroll_preview(&mut rt, doc_id, -2200.);
    let (before_h_idx, _) = top_visible_heading_index(&rt, 1).unwrap();
    let expected_heading = rt.state.docs[1].outline[before_h_idx].title.clone();

    let log_start = crate::app_log::captured().len();
    // Remove all UNIQUE_TARGET_PARAGRAPH blocks and prepend 3 new sections.
    let mut rewritten = chapters(0..3, "Prepended ", 2);
    for i in 0..30 {
        rewritten.push_str(&format!(
            "## Section {i:02}\n\nRewritten intro paragraph for section {i:02}.\n\n"
        ));
    }
    fs::write(&path, &rewritten).unwrap();
    watch_reload(&mut rt, &path);

    let (after_h_idx, _) = top_visible_heading_index(&rt, 1).unwrap();
    assert_eq!(rt.state.docs[1].outline[after_h_idx].title, expected_heading);
    let logs = reload_logs_since(log_start);
    assert!(
        logs.iter().any(|l| l.contains(r#""event":"preview_reload_anchor""#)
            && (l.contains(r#""relocation":"previous_heading""#) || l.contains(r#""relocation":"fingerprint""#))
            && l.contains(r#""restore":"restored""#)),
        "expected previous_heading/fingerprint restore log: {logs:?}"
    );
}

#[test]
fn crlf_bom_and_cjk_document_relocates_cleanly() {
    let f = Fixture::new();
    let body: String = (0..35)
        .map(|i| format!("## 第 {i:02} 章 中文标题\r\n\r\n这是一段包含中文和 CRLF 换行的正文内容，用于验证字节边界安全。第 {i:02} 章。\r\n\r\n"))
        .collect();
    let mut with_bom = vec![0xEF, 0xBB, 0xBF];
    with_bom.extend_from_slice(body.as_bytes());
    let path = f.0.join("cjk-crlf.md");
    fs::write(&path, &with_bom).unwrap();

    let mut rt = runtime(std::slice::from_ref(&path));
    settle(&mut rt);
    let doc_id = rt.state.active_doc().unwrap().id;
    scroll_preview(&mut rt, doc_id, -1800.);
    let (before_idx, _) = top_visible_heading_index(&rt, 1).unwrap();
    let before_title = rt.state.docs[1].outline[before_idx].title.clone();

    // Rewrite as LF without BOM and prepend 5 CJK chapters.
    let prefix: String = (0..5)
        .map(|i| format!("## 新增章节 {i:02}\n\n前置中文内容。\n\n"))
        .collect();
    let updated = format!("{}{}", prefix, body.replace("\r\n", "\n"));
    fs::write(&path, &updated).unwrap();
    watch_reload(&mut rt, &path);

    let (after_idx, _) = top_visible_heading_index(&rt, 1).unwrap();
    assert_eq!(rt.state.docs[1].outline[after_idx].title, before_title);
}

#[test]
fn windowed_preview_preserves_reading_position_on_insert_above() {
    let f = Fixture::new();
    // > 64 KiB and > 32 blocks triggers windowed preview tier.
    let original = chapters(0..220, "", 6);
    assert!(original.len() > crate::workspace::WINDOWED_PREVIEW_BYTES);
    let path = f.file("windowed.md", &original);
    let mut rt = runtime(std::slice::from_ref(&path));
    settle(&mut rt);
    assert!(rt.state.docs[1].preview_key().is_some(), "expected windowed tier");

    let doc_id = rt.state.docs[1].id;
    scroll_preview(&mut rt, doc_id, -8000.);
    let (before_offset, before_byte) = {
        let snap_before = rt.state.docs[1].reading_position.snapshot.as_ref().unwrap();
        let before_anchor = snap_before.anchor.as_ref().expect("windowed anchor captured");
        let (before_byte, _) = crate::ui::reading_position::portable_anchor(&rt.state.docs[1], before_anchor)
            .expect("portable anchor");
        (snap_before.position.offset[1], before_byte)
    };
    let before_slice = &original[before_byte as usize..(before_byte as usize + 24).min(original.len())];

    let log_start = crate::app_log::captured().len();
    let inserted_prefix = chapters(0..30, "TopInsert ", 6);
    let updated = format!("{inserted_prefix}{original}");
    fs::write(&path, &updated).unwrap();
    watch_reload(&mut rt, &path);

    // Trigger one more settle so read_anchors captures the post-restore visible anchor.
    for _ in 0..4 {
        settle(&mut rt);
    }
    let snap_after = rt.state.docs[1].reading_position.snapshot.as_ref().unwrap();
    let expected_byte = before_byte as usize + inserted_prefix.len();
    let after_offset = snap_after.position.offset[1];
    assert!(
        after_offset > before_offset + 500.0,
        "viewport should have shifted down with inserted prefix: before={}, after={}",
        before_offset,
        after_offset
    );
    if let Some(after_anchor) = snap_after.anchor.as_ref()
        && let Some((after_byte, _)) = crate::ui::reading_position::portable_anchor(&rt.state.docs[1], after_anchor)
    {
        let after_slice = &updated[after_byte as usize..(after_byte as usize + 24).min(updated.len())];
        assert!(
            (after_byte as isize - expected_byte as isize).abs() < 800,
            "windowed anchor drifted: expected around {expected_byte} ({before_slice:?}), got {after_byte} ({after_slice:?})"
        );
    }
    let logs = reload_logs_since(log_start);
    assert!(
        logs.iter().any(|l| l.contains(r#""event":"disk_refresh""#) && l.contains(r#""tier":"windowed""#) && l.contains(r#""outcome":"reloaded_clean""#)),
        "missing windowed disk_refresh log: {logs:?}"
    );
    assert!(
        logs.iter().any(|l| l.contains(r#""event":"preview_reload_anchor""#) && l.contains(r#""tier":"windowed""#) && l.contains(r#""restore":"restored""#)),
        "missing windowed restore log: {logs:?}"
    );
}

#[test]
fn split_mode_preview_pane_preserves_reading_position_on_clean_reload() {
    let f = Fixture::new();
    let original = chapters(0..40, "", 3);
    let path = f.file("split-reload.md", &original);
    let mut rt = runtime(std::slice::from_ref(&path));
    rt.click("mode-split");
    settle(&mut rt);

    let doc_id = rt.state.docs[1].id;
    scroll_preview(&mut rt, doc_id, -2000.);
    let (before_idx, _) = top_visible_heading_index(&rt, 1).unwrap();
    let before_title = rt.state.docs[1].outline[before_idx].title.clone();

    let updated = format!("{}{}", chapters(0..8, "SplitTop ", 3), original);
    fs::write(&path, &updated).unwrap();
    watch_reload(&mut rt, &path);

    let (after_idx, _) = top_visible_heading_index(&rt, 1).unwrap();
    assert_eq!(rt.state.docs[1].outline[after_idx].title, before_title);
}

#[test]
fn background_tab_reloaded_while_inactive_restores_when_activated() {
    let f = Fixture::new();
    let doc_a = chapters(0..40, "TabA ", 3);
    let doc_b = chapters(0..15, "TabB ", 2);
    let path_a = f.file("tab-a.md", &doc_a);
    let path_b = f.file("tab-b.md", &doc_b);
    let mut rt = runtime(&[path_a.clone(), path_b.clone()]);
    settle(&mut rt);

    // Switch to Tab A (index 1), scroll down, then switch to Tab B (index 2).
    rt.update(|s, _| { let id = s.docs[1].id; s.activate_tab(id); });
    settle(&mut rt);
    let id_a = rt.state.docs[1].id;
    scroll_preview(&mut rt, id_a, -2200.);
    let (before_idx, _) = top_visible_heading_index(&rt, 1).unwrap();
    let before_title = rt.state.docs[1].outline[before_idx].title.clone();

    rt.update(|s, _| { let id = s.docs[2].id; s.activate_tab(id); });
    settle(&mut rt);

    // Reload Tab A while Tab B is active.
    let log_start = crate::app_log::captured().len();
    let updated_a = format!("{}{}", chapters(0..10, "BgInsert ", 3), doc_a);
    fs::write(&path_a, &updated_a).unwrap();
    watch_reload(&mut rt, &path_a);

    assert!(
        rt.state.docs[1].reading_position.pending_reload.is_some(),
        "background tab should retain pending_reload until activated"
    );

    // Switch back to Tab A and let restoration settle.
    rt.update(|s, _| { let id = s.docs[1].id; s.activate_tab(id); });
    for _ in 0..6 {
        settle(&mut rt);
        rt.update(|s, tx| { s.poll_reload_restore(tx); });
    }
    settle(&mut rt);

    let (after_idx, _) = top_visible_heading_index(&rt, 1).unwrap();
    assert_eq!(rt.state.docs[1].outline[after_idx].title, before_title);
    assert!(rt.state.docs[1].reading_position.pending_reload.is_none());

    let logs = reload_logs_since(log_start);
    assert!(
        logs.iter().any(|l| l.contains(r#""event":"disk_refresh""#) && l.contains(r#""active":false"#) && l.contains(r#""outcome":"reloaded_clean""#)),
        "expected active=false disk_refresh log: {logs:?}"
    );
    assert!(
        logs.iter().any(|l| l.contains(r#""event":"preview_reload_anchor""#) && l.contains(r#""restore":"restored""#)),
        "expected restored log after activating background tab: {logs:?}"
    );
}

#[test]
fn paged_large_file_keeps_current_page_on_external_reload() {
    let f = Fixture::new();
    let path = f.0.join("large-paged.md");
    // Build a >16 MiB valid UTF-8 Markdown file with distinct section headings.
    let target_size = (nomder_core::files::MAX_BYTES as usize) + 512 * 1024;
    let mut buf = String::with_capacity(target_size + 4096);
    let mut i = 0usize;
    while buf.len() < target_size {
        buf.push_str(&format!(
            "## Large Section {i:05}\n\nThis is synthetic body text for large paged file reload verification in section {i:05}. {}\n\n",
            "Large markdown content block. ".repeat(12)
        ));
        i += 1;
    }
    fs::write(&path, &buf).unwrap();

    let mut rt = runtime(std::slice::from_ref(&path));
    settle(&mut rt);
    assert!(rt.state.docs[1].large.is_some(), "expected >16 MiB paged large file");

    // Wait for page indexer to cover at least 6 pages.
    for _ in 0..200 {
        let count = rt.state.docs[1].large.as_mut().map(|r| {
            let _ = r.poll_index();
            r.pages.len()
        }).unwrap_or(0);
        if count >= 6 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(rt.state.docs[1].large.as_ref().unwrap().pages.len() >= 5);

    // Navigate to page 4 (index 3) and scroll within page 4.
    rt.update(|s, _| {
        s.docs[1].load_reader_page(3).unwrap();
    });
    settle(&mut rt);
    let doc_id = rt.state.docs[1].id;
    scroll_preview(&mut rt, doc_id, -600.);
    let page_start_before = rt.state.docs[1].large.as_ref().unwrap().pages[3].start;
    let scroll_before = rt.scroll_offset_f64(&format!("scroll-{doc_id}")).unwrap().1 as f32;
    assert!(scroll_before > 100.0);

    // Perform a small edit at the top of the >16 MiB file (shifting offsets by ~120 bytes).
    let log_start = crate::app_log::captured().len();
    let prepended = "## Top Edit Banner\n\nSmall external update prepended at the top of the large file.\n\n";
    let mut updated = String::with_capacity(buf.len() + prepended.len());
    updated.push_str(prepended);
    updated.push_str(&buf);
    fs::write(&path, &updated).unwrap();

    let canon = fs::canonicalize(&path).unwrap();
    rt.update(|s, _| {
        s.refresh_watched(&HashSet::from([canon]));
    });
    // Poll indexer + reload restorer until page 4 is loaded and scroll restored.
    for _ in 0..200 {
        rt.update(|s, tx| {
            if let Some(r) = s.docs[1].large.as_mut() {
                let _ = r.poll_index();
            }
            s.poll_reload_restore(tx);
        });
        settle(&mut rt);
        if rt.state.docs[1].reading_position.pending_reload.is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    let reader = rt.state.docs[1].large.as_ref().unwrap();
    assert_eq!(reader.current, 3, "paged large file must stay on page 4 (index 3), not reset to page 0");
    let page_range = reader.pages[reader.current];
    let expected_byte = page_start_before + prepended.len() as u64;
    assert!(
        expected_byte >= page_range.start && expected_byte < page_range.end + 4096,
        "loaded page {:?} should cover relocated byte {expected_byte}",
        page_range
    );
    let scroll_after = rt.scroll_offset_f64(&format!("scroll-{doc_id}")).unwrap().1 as f32;
    assert!(
        (scroll_after - scroll_before).abs() < 40.0,
        "intra-page offset should be preserved: {scroll_before} -> {scroll_after}"
    );

    let logs = reload_logs_since(log_start);
    assert!(
        logs.iter().any(|l| l.contains(r#""event":"disk_refresh""#) && l.contains(r#""tier":"paged""#) && l.contains(r#""outcome":"reloaded_clean""#)),
        "missing paged disk_refresh log: {logs:?}"
    );
    assert!(
        logs.iter().any(|l| l.contains(r#""event":"preview_reload_anchor""#) && l.contains(r#""tier":"paged""#) && l.contains(r#""restore":"restored""#)),
        "missing paged restore log: {logs:?}"
    );
}

#[test]
fn manual_user_scroll_cancels_pending_reload_restore() {
    let f = Fixture::new();
    let original = chapters(0..40, "", 3);
    let path = f.file("cancel-scroll.md", &original);
    let mut rt = runtime(std::slice::from_ref(&path));
    settle(&mut rt);

    let doc_id = rt.state.docs[1].id;
    scroll_preview(&mut rt, doc_id, -2000.);

    let log_start = crate::app_log::captured().len();
    let updated = format!("{}{}", chapters(0..10, "CancelTop ", 3), original);
    fs::write(&path, &updated).unwrap();
    let canon = fs::canonicalize(&path).unwrap();
    rt.update(|s, _| {
        s.refresh_watched(&HashSet::from([canon]));
    });
    assert!(rt.state.docs[1].reading_position.pending_reload.is_some());

    // Immediately issue a manual wheel scroll before restore completes.
    let (x, y) = rt.find(&format!("scroll-{doc_id}")).unwrap();
    rt.wheel(x, y, 300.);
    settle(&mut rt);

    assert!(rt.state.docs[1].reading_position.pending_reload.is_none());
    let logs = reload_logs_since(log_start);
    assert!(
        logs.iter().any(|l| l.contains(r#""event":"preview_reload_anchor""#) && l.contains(r#""restore":"cancelled_by_user_scroll""#)),
        "expected cancelled_by_user_scroll log: {logs:?}"
    );
}

#[test]
fn deleted_file_keeps_last_copy_and_recreation_restores_pre_error_anchor() {
    let f = Fixture::new();
    let original = chapters(0..40, "", 3);
    let path = f.file("recreate.md", &original);
    let mut rt = runtime(std::slice::from_ref(&path));
    settle(&mut rt);

    let doc_id = rt.state.docs[1].id;
    scroll_preview(&mut rt, doc_id, -2200.);
    let (before_idx, _) = top_visible_heading_index(&rt, 1).unwrap();
    let before_title = rt.state.docs[1].outline[before_idx].title.clone();

    let log_start = crate::app_log::captured().len();
    fs::remove_file(&path).unwrap();
    // Poll twice to verify repeated unreadable failure logs are deduplicated.
    rt.update(|s, _| { s.refresh(false); });
    rt.update(|s, _| { s.refresh(false); });
    assert!(rt.state.docs[1].disk_changed);
    assert_eq!(rt.state.docs[1].preview_source(), original);

    let delete_logs = reload_logs_since(log_start);
    let unreadable_count = delete_logs
        .iter()
        .filter(|l| l.contains(r#""outcome":"unreadable_kept_last""#))
        .count();
    assert_eq!(unreadable_count, 1, "repeated unreadable polls must be deduplicated: {delete_logs:?}");

    // Recreate the file with 6 new chapters prepended.
    let recreated = format!("{}{}", chapters(0..6, "Recreated ", 3), original);
    fs::write(&path, &recreated).unwrap();
    watch_reload(&mut rt, &path);

    assert!(!rt.state.docs[1].disk_changed);
    let (after_idx, _) = top_visible_heading_index(&rt, 1).unwrap();
    assert_eq!(rt.state.docs[1].outline[after_idx].title, before_title);
}

#[test]
fn dirty_buffer_conflict_and_privacy_invariants_hold() {
    let f = Fixture::new();
    let secret = "SECRET_PRIVATE_HEADING_987654321";
    let original = format!("# {secret}\n\nPrivate body content {secret}.\n");
    let path = f.file("SECRET_FILENAME_987654321.md", &original);
    let mut rt = runtime(std::slice::from_ref(&path));
    settle(&mut rt);

    // 1. Clean reload with secret content -> verify zero privacy leaks in logs.
    let log_start = crate::app_log::captured().len();
    let updated = format!("# Prefix {secret}\n\n{original}");
    fs::write(&path, &updated).unwrap();
    watch_reload(&mut rt, &path);

    // 2. Dirty buffer -> must NOT auto-overwrite, emits conflict_dirty.
    edit(&mut rt, "LOCAL_EDIT ");
    let local_text = rt.state.active_doc().unwrap().editor().text.clone();
    fs::write(&path, format!("# External overwrite {secret}\n")).unwrap();
    watch_reload(&mut rt, &path);

    let d = rt.state.active_doc().unwrap();
    assert!(d.dirty() && d.disk_changed);
    assert_eq!(d.editor().text, local_text, "dirty buffer must never be auto-overwritten");

    let logs = reload_logs_since(log_start);
    assert!(
        logs.iter().any(|l| l.contains(r#""event":"disk_refresh""#) && l.contains(r#""outcome":"conflict_dirty""#)),
        "missing conflict_dirty log: {logs:?}"
    );
    for line in &logs {
        assert!(!line.contains(secret), "privacy leak (content): {line}");
        assert!(!line.contains("SECRET_FILENAME_987654321"), "privacy leak (filename): {line}");
        assert!(!line.contains(&f.0.display().to_string()), "privacy leak (path): {line}");
    }
}

#[test]
fn burst_reloads_coalesce_to_latest_version_preserving_original_anchor() {
    let f = Fixture::new();
    let original = chapters(0..40, "", 3);
    let path = f.file("burst.md", &original);
    let mut rt = runtime(std::slice::from_ref(&path));
    settle(&mut rt);

    let doc_id = rt.state.active_doc().unwrap().id;
    scroll_preview(&mut rt, doc_id, -2400.);
    let (before_idx, before_local) = top_visible_heading_index(&rt, 1).unwrap();
    let before_title = rt.state.docs[1].outline[before_idx].title.clone();

    let canon = fs::canonicalize(&path).unwrap();
    // 3 rapid external writes without letting the UI settle between them.
    for n in [3usize, 7, 12] {
        let updated = format!("{}{}", chapters(0..n, "Burst ", 3), original);
        fs::write(&path, &updated).unwrap();
        rt.update(|s, _| {
            s.refresh_watched(&HashSet::from([canon.clone()]));
        });
    }
    for _ in 0..6 {
        settle(&mut rt);
        rt.update(|s, tx| { s.poll_reload_restore(tx); });
    }
    settle(&mut rt);

    let (after_idx, after_local) = top_visible_heading_index(&rt, 1).unwrap();
    assert_eq!(rt.state.docs[1].outline[after_idx].title, before_title);
    assert!((after_local - before_local).abs() < 8.0);
    assert!(rt.state.docs[1].reading_position.pending_reload.is_none());
}

#[test]
fn active_ime_preedit_defers_automatic_reload_without_losing_composition() {
    let f = Fixture::new();
    let original = "# Heading\n\nClean body text.\n";
    let path = f.file("ime-preedit.md", original);
    let mut rt = runtime(std::slice::from_ref(&path));
    rt.click("mode-editor");
    settle(&mut rt);

    let log_start = crate::app_log::captured().len();
    rt.update(|s, _| {
        s.active_doc_mut().unwrap().editor_mut().ime(&rune::Ime::Preedit("zhongwen".into(), Some((0, 8)), Vec::new()));
    });
    fs::write(&path, "# External Change\n\nOverwritten on disk.\n").unwrap();
    watch_reload(&mut rt, &path);

    let d = rt.state.active_doc().unwrap();
    assert_eq!(d.editor().text, original, "active IME preedit must not be auto-overwritten");
    assert!(d.disk_changed);
    let logs = reload_logs_since(log_start);
    assert!(
        logs.iter().any(|l| l.contains(r#""event":"disk_refresh""#) && l.contains(r#""outcome":"preedit_deferred""#)),
        "missing preedit_deferred log: {logs:?}"
    );
}
