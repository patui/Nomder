use super::*;
use std::path::Path;

#[test]
fn stable_ids_never_collide_for_two_roots_with_same_basename() {
    let r1 = RootId(1);
    let r2 = RootId(2);
    assert_ne!(stable_node_id(r1, Path::new("")), stable_node_id(r2, Path::new("")));
    assert_ne!(
        stable_node_id(r1, Path::new("docs/note.md")),
        stable_node_id(r2, Path::new("docs/note.md"))
    );
    assert_eq!(stable_node_id(r1, Path::new("docs/note.md")), "r1:docs/note.md");
    assert_eq!(stable_node_id(r2, Path::new("docs/note.md")), "r2:docs/note.md");
}

#[test]
fn projection_caches_flattened_rows_and_rebuilds_only_when_dirty() {
    let mut proj = MultiRootProjection::new();
    let (r1, r1_id, _) = proj.add_root(true, true);
    let d1 = stable_node_id(r1, Path::new("docs"));
    let f1 = stable_node_id(r1, Path::new("readme.md"));
    let outcome = proj.reconcile_children(
        &r1_id,
        &[
            ChildSpec { id: d1.clone(), is_dir: true },
            ChildSpec { id: f1.clone(), is_dir: false },
        ],
    );
    assert!(matches!(outcome, Some(DiffOutcome::AppendOnly { .. })));

    assert_eq!(proj.visible_len(), 3);
    assert_eq!(proj.rebuild_count(), 1);
    // Repeated reads hit cache with zero rebuilds.
    assert_eq!(proj.visible_len(), 3);
    assert_eq!(proj.row_index_of(&f1), Some(2));
    assert_eq!(proj.rebuild_count(), 1);

    // No-op reconcile does not mark dirty or trigger rebuild.
    let noop = proj.reconcile_children(
        &r1_id,
        &[
            ChildSpec { id: d1.clone(), is_dir: true },
            ChildSpec { id: f1.clone(), is_dir: false },
        ],
    );
    assert_eq!(noop, Some(DiffOutcome::NoChange));
    assert!(!proj.is_dirty());
    assert_eq!(proj.visible_len(), 3);
    assert_eq!(proj.rebuild_count(), 1);
}

#[test]
fn stale_result_guard_rejects_outdated_collapse_and_root_removal() {
    let mut proj = MultiRootProjection::new();
    let (r1, r1_id, r1_gen) = proj.add_root(true, true);
    let docs = stable_node_id(r1, Path::new("docs"));
    proj.reconcile_children(&r1_id, &[ChildSpec { id: docs.clone(), is_dir: true }]);

    // Simulate async expand capturing generation.
    let expand_gen = proj.set_expanded(&docs, true).unwrap();
    assert!(!proj.is_stale(r1, r1_gen, Some(&docs), Some(expand_gen)));

    // User collapses folder while async scan is in flight.
    let collapse_gen = proj.set_expanded(&docs, false).unwrap();
    assert!(collapse_gen > expand_gen);
    assert!(proj.is_stale(r1, r1_gen, Some(&docs), Some(expand_gen)));
    assert!(!proj.is_stale(r1, r1_gen, Some(&docs), Some(collapse_gen)));

    // User removes root rapidly while another scan is in flight.
    assert!(proj.remove_root(&r1_id).is_some());
    assert!(proj.is_stale(r1, r1_gen, None, None));
    assert!(proj.is_stale(r1, r1_gen, Some(&docs), Some(collapse_gen)));
}

#[test]
fn coalescer_deduplicates_bursty_notifications_and_removes_stale_roots() {
    let mut c = RefreshCoalescer::with_capacity(64);
    let burst: Vec<String> = (0..500)
        .map(|i| format!("r{}:folder-{}", (i % 2) + 1, i % 5))
        .collect();
    let report = c.enqueue_batch(burst);
    assert_eq!(report.queued_new, 10);
    assert_eq!(report.coalesced, 490);
    assert_eq!(report.dropped, 0);
    assert_eq!(c.len(), 10);

    // Removing root r1 drops only r1's pending refreshes, keeping r2 intact.
    let removed = c.remove_matching(|id| id.starts_with("r1:"));
    assert_eq!(removed, 5);
    assert_eq!(c.len(), 5);
    while let Some(next) = c.pop_next() {
        assert!(next.starts_with("r2:"));
    }
    assert!(c.is_empty());
}

#[test]
fn stress_12k_entries_and_deep_nesting_realizes_only_viewport_window() {
    let mut proj = MultiRootProjection::new();
    let (r1, r1_id, _) = proj.add_root(true, true);
    let (r2, r2_id, _) = proj.add_root(true, true);

    // 100 directories x 100 files under root 1 = 10,100 nodes + root.
    let mut r1_dirs = Vec::with_capacity(100);
    for d in 0..100 {
        r1_dirs.push(ChildSpec {
            id: stable_node_id(r1, Path::new(&format!("dir-{d:03}"))),
            is_dir: true,
        });
    }
    proj.reconcile_children(&r1_id, &r1_dirs);
    for d in 0..100 {
        let dir_id = &r1_dirs[d].id;
        proj.set_expanded(dir_id, true);
        let files: Vec<ChildSpec> = (0..100)
            .map(|f| ChildSpec {
                id: stable_node_id(r1, Path::new(&format!("dir-{d:03}/note-{f:03}.md"))),
                is_dir: false,
            })
            .collect();
        proj.reconcile_children(dir_id, &files);
    }

    // Deeply nested chain (depth 30) + 2,000 files under root 2.
    let mut parent = r2_id.clone();
    let mut rel = String::new();
    for depth in 0..30 {
        if !rel.is_empty() {
            rel.push('/');
        }
        rel.push_str(&format!("lvl-{depth:02}"));
        let id = stable_node_id(r2, Path::new(&rel));
        proj.reconcile_children(&parent, &[ChildSpec { id: id.clone(), is_dir: true }]);
        proj.set_expanded(&id, true);
        parent = id;
    }
    let leaf_files: Vec<ChildSpec> = (0..2000)
        .map(|i| ChildSpec {
            id: stable_node_id(r2, Path::new(&format!("{rel}/deep-{i:04}.md"))),
            is_dir: false,
        })
        .collect();
    proj.reconcile_children(&parent, &leaf_files);

    let total = proj.visible_len();
    assert_eq!(total, 1 + 100 + 10_000 + 1 + 30 + 2_000);
    assert_eq!(proj.node_count(), total);

    // Viewport 600px tall, 24px rows, overscan 4 -> only ~30-35 realized rows out of 12,132!
    let (win_top, slice_top) = proj.visible_window(0.0, 600.0, 24.0, 4);
    assert_eq!(win_top.total_rows, total);
    assert_eq!(slice_top.len(), win_top.realized_count());
    assert!(win_top.realized_count() <= 40, "realized {} rows", win_top.realized_count());

    // Rapid scroll to middle (row ~6000) realizes only a tiny window and does NOT rebuild projection.
    let rebuilds_before = proj.rebuild_count();
    let (win_mid, slice_len) = {
        let (win, slice) = proj.visible_window(6000.0 * 24.0, 600.0, 24.0, 4);
        (win, slice.len())
    };
    assert_eq!(proj.rebuild_count(), rebuilds_before);
    assert_eq!(win_mid.start, 5996);
    assert_eq!(slice_len, win_mid.realized_count());
    assert!(win_mid.realized_count() <= 40);

    // Incremental refresh of ONE folder modifies only that folder, preserving all other 12,000+ nodes.
    let dir0 = &r1_dirs[0].id;
    let mut updated_dir0: Vec<ChildSpec> = (0..100)
        .map(|f| ChildSpec {
            id: stable_node_id(r1, Path::new(&format!("dir-000/note-{f:03}.md"))),
            is_dir: false,
        })
        .collect();
    updated_dir0.push(ChildSpec {
        id: stable_node_id(r1, Path::new("dir-000/note-added.md")),
        is_dir: false,
    });
    let diff = proj.reconcile_children(dir0, &updated_dir0);
    assert!(matches!(diff, Some(DiffOutcome::AppendOnly { ref added }) if added.len() == 1));
    assert_eq!(proj.visible_len(), total + 1);
}
