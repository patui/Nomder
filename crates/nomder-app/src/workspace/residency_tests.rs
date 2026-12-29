use super::*;
use crate::menu_tests::Fixture;
use std::time::Duration;

#[test]
fn pinned_dirty_untitled_and_save_dialog_tabs_are_protected_from_parking() {
    let f = Fixture::new();
    let pinned_path = f.file("pinned.md", &("# Pinned

Body.

".repeat(90)));
    let dirty_path = f.file("dirty.md", &("# Dirty

Body.

".repeat(90)));
    let save_path = f.file("saving.md", "# Save as in progress");
    let eligible_path = f.file("eligible.md", &("# Eligible

Sample.

".repeat(90)));
    let active_path = f.file("active.md", "# Current");
    let mut s = State::default();
    s.add_untitled(None);
    let untitled_id = s.active_id().unwrap();
    s.open(&[
        pinned_path.clone(),
        dirty_path.clone(),
        save_path.clone(),
        eligible_path.clone(),
        active_path.clone(),
    ]);
    let pinned_id = s.docs.iter().find(|d| d.path.as_ref() == Some(&pinned_path)).unwrap().id;
    let dirty_id = s.docs.iter().find(|d| d.path.as_ref() == Some(&dirty_path)).unwrap().id;
    let save_id = s.docs.iter().find(|d| d.path.as_ref() == Some(&save_path)).unwrap().id;
    let eligible_id = s.docs.iter().find(|d| d.path.as_ref() == Some(&eligible_path)).unwrap().id;
    let active_id = s.active_id().unwrap();

    assert!(s.set_tab_pinned(pinned_id, true));
    s.docs.iter_mut().find(|d| d.id == dirty_id).unwrap().editor_mut().insert("unsaved ");
    s.hold_save_dialog(save_id);

    assert_eq!(s.tab_protection_reason(active_id), Some(ProtectionReason::Active));
    assert_eq!(s.tab_protection_reason(pinned_id), Some(ProtectionReason::Pinned));
    assert_eq!(s.tab_protection_reason(dirty_id), Some(ProtectionReason::Dirty));
    assert_eq!(s.tab_protection_reason(untitled_id), Some(ProtectionReason::Untitled));
    assert_eq!(s.tab_protection_reason(save_id), Some(ProtectionReason::ActiveDialog));
    assert_eq!(s.tab_protection_reason(eligible_id), None);

    assert!(s.trim_background(0, 0));

    assert_eq!(s.tab_residency_tier(active_id), Some(ResidencyTier::Active));
    assert_eq!(s.tab_residency_tier(pinned_id), Some(ResidencyTier::Hot));
    assert_eq!(s.tab_residency_tier(dirty_id), Some(ResidencyTier::Hot));
    assert_eq!(s.tab_residency_tier(untitled_id), Some(ResidencyTier::Hot));
    assert_eq!(s.tab_residency_tier(save_id), Some(ResidencyTier::Hot));
    assert_eq!(s.tab_residency_tier(eligible_id), Some(ResidencyTier::Parked));

    let parked = s.docs.iter().find(|d| d.id == eligible_id).unwrap();
    assert_eq!(parked.saved.capacity(), 0);
    assert_eq!(parked.outline.capacity(), 0);
    assert_eq!(parked.blocks.capacity(), 0);

    // Releasing save dialog makes that tab eligible to park under pressure.
    s.release_save_dialog(save_id);
    assert!(s.trim_background(0, 0));
    assert_eq!(s.tab_residency_tier(save_id), Some(ResidencyTier::Parked));

    // Re-activating parked tab hydrates exact canonical bytes.
    assert!(s.activate_tab(eligible_id));
    assert_eq!(s.tab_residency_tier(eligible_id), Some(ResidencyTier::Active));
    assert_eq!(
        s.active_doc().unwrap().editor().text,
        fs::read_to_string(&eligible_path).unwrap()
    );
}

#[test]
fn autosave_does_not_make_a_retained_undo_history_disposable() {
    let f = Fixture::new();
    let original = f.file("edited.md", "# Original");
    let other = f.file("active.md", "# Current");
    let mut s = State::default();
    s.autosave = true;
    s.open(std::slice::from_ref(&original));
    s.active_doc_mut().unwrap().editor_mut().insert("Saved update ");
    assert!(s.auto_commit(1));
    let written = fs::read_to_string(&original).unwrap();
    assert!(written.contains("Saved update"));
    assert!(!s.active_doc().unwrap().dirty());
    s.open(&[other]);
    assert!(!s.trim_background(0, 0));
    assert!(s.docs[1].resident() && s.docs[1].editor().has_history());
    assert!(s.activate_tab(1));
    s.active_doc_mut().unwrap().editor_mut().undo();
    assert_eq!(s.active_doc().unwrap().editor().text, "# Original");
    assert_eq!(fs::read_to_string(original).unwrap(), written);
}

#[test]
fn changed_or_missing_file_keeps_its_last_good_body() {
    let f = Fixture::new();
    let a = f.file("old.md", "# Known original");
    let b = f.file("active.md", "# Current");
    let mut s = State::default();
    s.open(&[a.clone(), b]);
    fs::remove_file(a).unwrap();
    assert!(!s.trim_background(0, 0));
    assert_eq!(s.docs[1].editor().text, "# Known original");
}

#[test]
fn many_tabs_rapid_switch_close_reopen_respects_hot_budget_and_order() {
    let f = Fixture::new();
    let mut paths = Vec::new();
    for i in 0..10 {
        paths.push(f.file(&format!("tab-{i:02}.md"), &format!("# Tab {i}

Paragraph {i}.
")));
    }
    let mut s = State::default();
    s.open(&paths);
    let expected_order: Vec<Option<std::path::PathBuf>> = s.docs.iter().map(|d| d.path.clone()).collect();

    assert!(s.poll_residency());
    let hot_eligible = s
        .docs
        .iter()
        .filter(|d| d.resident() && Some(d.id) != s.active_id() && d.path.is_some())
        .count();
    assert!(hot_eligible <= HOT_DOCUMENTS, "hot background tabs ({hot_eligible}) exceeded budget");
    let parked_count = s.docs.iter().filter(|d| !d.resident()).count();
    assert!(parked_count >= 5, "expected oldest tabs to park, got {parked_count}");

    // Tab order is strictly preserved across parking.
    let order_after: Vec<Option<std::path::PathBuf>> = s.docs.iter().map(|d| d.path.clone()).collect();
    assert_eq!(order_after, expected_order);

    // Rapidly switch through parked tabs, close one, and reopen it.
    let first_id = s.docs.iter().find(|d| d.path.as_ref() == Some(&paths[0])).unwrap().id;
    let second_id = s.docs.iter().find(|d| d.path.as_ref() == Some(&paths[1])).unwrap().id;
    assert!(s.activate_tab(first_id));
    assert_eq!(s.tab_residency_tier(first_id), Some(ResidencyTier::Active));
    assert!(s.activate_tab(second_id));
    assert!(s.poll_residency());

    let close_idx = s.docs.iter().position(|d| d.id == first_id).unwrap();
    s.close(close_idx);
    assert!(!s.residency_scheduler().parked.contains_key(&first_id));

    s.open(std::slice::from_ref(&paths[0]));
    assert_eq!(s.active_doc().unwrap().editor().text, fs::read_to_string(&paths[0]).unwrap());
}

#[test]
fn park_and_hydrate_preserves_selection_reading_anchor_and_exact_unicode_bytes() {
    let f = Fixture::new();
    let body = "# 中文标题 🚀

第一段内容，包含多字节 Unicode 字符与标点。

## Second Section

End.
";
    let p_unicode = f.file("unicode.md", body);
    let p_other = f.file("other.md", "# Other");
    let mut s = State::default();
    s.open(&[p_unicode.clone()]);
    let doc_id = s.active_id().unwrap();

    // Set a non-empty UTF-8 selection spanning multi-byte CJK characters.
    let start = body.find("多字节").unwrap();
    let end = start + "多字节 Unicode".len();
    s.active_doc_mut().unwrap().editor_mut().set_selection(start, end);

    // Open another tab and park the Unicode tab.
    s.open(&[p_other]);
    assert!(s.trim_background(0, 0));
    assert_eq!(s.tab_residency_tier(doc_id), Some(ResidencyTier::Parked));

    // Re-activate and verify exact bytes and selection (anchor, focus).
    assert!(s.activate_tab(doc_id));
    let doc = s.active_doc().unwrap();
    assert_eq!(doc.editor().text, body, "exact canonical Markdown bytes must survive park -> hydrate");
    assert_eq!((doc.editor().anchor, doc.editor().focus), (start, end));
}

#[test]
fn external_disk_update_while_parked_reloads_fresh_bytes_and_surfaces_status() {
    let f = Fixture::new();
    let p = f.file("parked-ext.md", "# Before

原始长文本内容，用于测试休眠后被外部缩短。
");
    let other = f.file("other.md", "# Other");
    let mut s = State::default();
    s.open(std::slice::from_ref(&p));
    let parked_id = s.active_id().unwrap();
    let len = s.active_doc().unwrap().editor().text.len();
    s.active_doc_mut().unwrap().editor_mut().set_selection(2, len);

    s.open(&[other]);
    assert!(s.trim_background(0, 0));
    assert_eq!(s.tab_residency_tier(parked_id), Some(ResidencyTier::Parked));

    // Externally replace the file with shorter multi-byte Unicode text while parked.
    std::thread::sleep(Duration::from_millis(20));
    let updated = "# 更新

短。
";
    fs::write(&p, updated).unwrap();

    assert!(s.activate_tab(parked_id));
    let doc = s.active_doc().unwrap();
    assert_eq!(doc.editor().text, updated);
    assert!(doc.editor().focus <= updated.len());
    assert!(updated.is_char_boundary(doc.editor().focus));
    assert!(s.status.contains("Reloaded external disk changes"), "status={:?}", s.status);
    assert_eq!(s.residency_scheduler().external_updates_total, 1);
}

#[test]
fn missing_file_while_parked_never_marks_tab_available_on_hydrate_failure() {
    let f = Fixture::new();
    let p = f.file("vanished.md", "# Vanished");
    let other = f.file("other.md", "# Other");
    let mut s = State::default();
    s.open(&[p.clone(), other]);
    let vanished_id = s.docs.iter().find(|d| d.path.as_ref() == Some(&p)).unwrap().id;

    assert!(s.trim_background(0, 0));
    assert_eq!(s.tab_residency_tier(vanished_id), Some(ResidencyTier::Parked));

    fs::remove_file(&p).unwrap();
    assert!(s.activate_tab(vanished_id));
    // Must NEVER mark a sleeping document as available when hydration fails.
    assert!(s.active_doc().is_none(), "unhydrated tab must not be returned as active_doc");
    assert_eq!(s.tab_residency_tier(vanished_id), Some(ResidencyTier::Parked));
    assert!(!s.status.is_empty());
}

#[test]
fn stale_and_cancelled_background_work_rejected_on_tab_revision_or_switch() {
    let f = Fixture::new();
    let a = f.file("a.md", "# A");
    let b = f.file("b.md", "# B");
    let mut s = State::default();
    s.open(&[a.clone(), b.clone()]);
    let id_a = s.docs.iter().find(|d| d.path.as_ref() == Some(&a)).unwrap().id;
    let id_b = s.docs.iter().find(|d| d.path.as_ref() == Some(&b)).unwrap().id;

    // 1. Superseded work cancels old token and rejects old ticket.
    let (t1, stop1) = s.schedule_work(id_b, WorkKind::Find, true).unwrap();
    let (t2, stop2) = s.schedule_work(id_b, WorkKind::Find, true).unwrap();
    assert!(stop1.load(Ordering::Relaxed));
    assert!(!stop2.load(Ordering::Relaxed));
    assert_eq!(s.accept_work(t1, true, true), Err(StaleReason::Superseded));

    // 2. Canonical edit bumps revision and rejects stale ticket.
    s.active_doc_mut().unwrap().editor_mut().insert("edit ");
    assert_eq!(s.accept_work(t2, true, true), Err(StaleReason::RevisionMismatch));

    // 3. Switching tabs cancels foreground-only work and rejects inactive callback.
    let (t3, stop3) = s.schedule_work(id_b, WorkKind::Viewport, true).unwrap();
    assert!(s.activate_tab(id_a));
    assert!(stop3.load(Ordering::Relaxed));
    assert_eq!(s.accept_work(t3, true, true), Err(StaleReason::TabInactive));

    // 4. Parking a tab cancels its background work and rejects completion.
    let (t4, stop4) = s.schedule_work(id_a, WorkKind::Index, false).unwrap();
    assert!(s.activate_tab(id_b));
    assert!(s.trim_background(0, 0));
    assert!(stop4.load(Ordering::Relaxed));
    assert_eq!(s.accept_work(t4, false, true), Err(StaleReason::TabNotResident));

    // 5. Closing a tab cancels its work and rejects completion.
    let (t5, stop5) = s.schedule_work(id_b, WorkKind::Index, false).unwrap();
    let idx_b = s.docs.iter().position(|d| d.id == id_b).unwrap();
    s.close(idx_b);
    assert!(stop5.load(Ordering::Relaxed));
    assert_eq!(s.accept_work(t5, false, true), Err(StaleReason::TabClosed));
    assert!(s.residency_scheduler().cancelled_jobs_total >= 4);
    assert!(s.residency_scheduler().rejected_callbacks_total >= 5);
}

#[test]
fn derived_cache_trimming_evicts_background_preview_snapshot_without_touching_canonical_bytes() {
    let f = Fixture::new();
    let a = f.file("dirty-split.md", "# Canonical

Body text.
");
    let b = f.file("active.md", "# Active");
    let mut s = State::default();
    s.open(std::slice::from_ref(&a));
    let id_a = s.active_id().unwrap();
    {
        let doc = s.active_doc_mut().unwrap();
        doc.editor_mut().insert("Edited ");
        doc.editor_mut().set_selection(0, 6);
        doc.preview_text = Some("x".repeat(4096));
    }
    s.open(&[b]);
    // Tab A is dirty so it cannot park, but its regenerable derived preview_text can trim.
    assert!(!s.trim_background(0, 0));
    assert_eq!(s.tab_residency_tier(id_a), Some(ResidencyTier::Hot));
    assert!(s.trim_derived_caches(0));

    let doc_a = s.docs.iter().find(|d| d.id == id_a).unwrap();
    assert!(doc_a.preview_text.is_none());
    assert!(doc_a.index_dirty);
    assert!(doc_a.dirty());
    assert_eq!(doc_a.editor().text, "Edited # Canonical

Body text.
");
    assert_eq!((doc_a.editor().anchor, doc_a.editor().focus), (0, 6));
    assert_eq!(s.residency_scheduler().derived_trims_total, 1);
}

#[test]
fn all_view_modes_preserve_dormant_tabs_and_canonical_bytes() {
    let f = Fixture::new();
    let cold = f.file("cold.md", "# Cold Tab

Dormant content.
");
    let active = f.file("active.md", "# Active Tab

Live content.
");
    let mut s = State::default();
    s.open(&[cold.clone(), active.clone()]);
    let cold_id = s.docs.iter().find(|d| d.path.as_ref() == Some(&cold)).unwrap().id;
    assert!(s.trim_background(0, 0));
    assert_eq!(s.tab_residency_tier(cold_id), Some(ResidencyTier::Parked));

    for mode in [Mode::Live, Mode::Editor, Mode::Split, Mode::Preview] {
        s.active_doc_mut().unwrap().sync_mode(mode);
        assert_eq!(
            s.tab_residency_tier(cold_id),
            Some(ResidencyTier::Parked),
            "mode switch to {mode:?} must not hydrate parked background tabs"
        );
    }
    assert!(s.activate_tab(cold_id));
    assert_eq!(s.active_doc().unwrap().editor().text, fs::read_to_string(&cold).unwrap());
}

#[test]
fn privacy_canary_logs_never_leak_paths_titles_or_document_text() {
    let path_canary = "CANARY_SECRET_DIR_7913";
    let file_canary = "CANARY_FILENAME_9921.md";
    let body_canary = "CANARY_PRIVATE_MARKDOWN_BODY_4418";

    let f = Fixture::new();
    let sub = f.0.join(path_canary);
    fs::create_dir_all(&sub).unwrap();
    let secret_path = sub.join(file_canary);
    fs::write(&secret_path, format!("# {body_canary}

Secret paragraph.
")).unwrap();
    let other = f.file("other.md", "# Other");

    let before = crate::app_log::captured().len();
    let mut s = State::default();
    s.open(&[secret_path.clone(), other]);
    let secret_id = s.docs.iter().find(|d| d.path.as_ref() == Some(&secret_path)).unwrap().id;

    let (ticket, _) = s.schedule_work(secret_id, WorkKind::Index, false).unwrap();
    assert!(s.trim_background(0, 0));
    assert!(s.accept_work(ticket, false, true).is_err());

    std::thread::sleep(Duration::from_millis(20));
    fs::write(&secret_path, format!("# {body_canary}

Updated secret.
")).unwrap();
    assert!(s.activate_tab(secret_id));

    let records = crate::app_log::captured();
    let new_records = &records[before..];
    let residency_records: Vec<&String> = new_records
        .iter()
        .filter(|r| r.contains("\"target\":\"residency\"") || r.contains("residency"))
        .collect();
    assert!(
        !residency_records.is_empty(),
        "expected structured residency log records to be emitted"
    );
    for rec in new_records {
        assert!(!rec.contains(path_canary), "log leaked path canary: {rec}");
        assert!(!rec.contains(file_canary), "log leaked filename canary: {rec}");
        assert!(!rec.contains(body_canary), "log leaked body canary: {rec}");
    }
}
