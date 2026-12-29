//! Integration, boundary, stale-guard, 10k+ virtualization stress, and
//! privacy-canary tests for the multi-root file tree (#224).

use super::{FolderTree, Load, Node};
use crate::menu_tests::{Fixture, runtime, settle};
use nomder_core::file_tree::{ChildSpec, stable_node_id};
use rune::Runtime;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn poll_until(rt: &mut Runtime<crate::workspace::State>, pred: impl Fn(&Runtime<crate::workspace::State>) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !pred(rt) {
        assert!(Instant::now() < deadline, "timed out waiting for folder tree condition");
        rt.update(|s, tx| {
            s.folders.poll(tx);
            s.folders.resume_restore(tx);
        });
        settle(rt);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn child_by_title(rt: &Runtime<crate::workspace::State>, parent: Option<&str>, title: &str) -> Option<String> {
    rt.state
        .folders
        .tree
        .children(parent)
        .find(|id| rt.state.folders.tree.get(id).is_some_and(|n| n.title == title))
        .map(str::to_owned)
}

#[test]
fn two_roots_with_identical_basename_never_collide_and_preserve_order() {
    let f = Fixture::new();
    let root_a = f.0.join("alpha").join("Notes");
    let root_b = f.0.join("beta").join("Notes");
    fs::create_dir_all(&root_a).unwrap();
    fs::create_dir_all(&root_b).unwrap();
    fs::write(root_a.join("shared.md"), "# A").unwrap();
    fs::write(root_b.join("shared.md"), "# B").unwrap();

    let mut rt = runtime(&[]);
    settle(&mut rt);
    rt.update(|s, tx| {
        s.folders.begin(root_a.clone(), tx);
        s.folders.begin(root_b.clone(), tx);
    });
    poll_until(&mut rt, |rt| rt.state.folders.root_count() == 2);

    let roots: Vec<String> = rt.state.folders.tree.children(None).map(str::to_owned).collect();
    assert_eq!(roots.len(), 2);
    assert_ne!(roots[0], roots[1], "same-basename roots must have distinct stable IDs");
    assert_eq!(rt.state.folders.tree.get(&roots[0]).unwrap().title, "Notes");
    assert_eq!(rt.state.folders.tree.get(&roots[1]).unwrap().title, "Notes");

    let child_a = child_by_title(&rt, Some(&roots[0]), "shared.md").unwrap();
    let child_b = child_by_title(&rt, Some(&roots[1]), "shared.md").unwrap();
    assert_ne!(child_a, child_b, "same-relative-path children under distinct roots must not collide");

    // Removing the first root leaves the second root and its children untouched.
    rt.update(|s, _| {
        assert!(s.folders.remove_root(&roots[0]));
    });
    assert_eq!(rt.state.folders.root_count(), 1);
    assert!(rt.state.folders.tree.contains(&roots[1]));
    assert!(rt.state.folders.tree.contains(&child_b));
}

#[test]
fn bursty_watcher_notifications_coalesce_and_refresh_only_affected_folder() {
    let f = Fixture::new();
    let root_a = f.0.join("RootA");
    let root_b = f.0.join("RootB");
    fs::create_dir_all(root_a.join("sub")).unwrap();
    fs::create_dir_all(&root_b).unwrap();
    fs::write(root_a.join("sub/a.md"), "# a").unwrap();
    fs::write(root_b.join("b.md"), "# b").unwrap();

    let mut rt = runtime(&[]);
    settle(&mut rt);
    rt.update(|s, tx| {
        s.folders.begin(root_a.clone(), tx);
        s.folders.begin(root_b.clone(), tx);
    });
    poll_until(&mut rt, |rt| rt.state.folders.root_count() == 2);

    let a_id = child_by_title(&rt, None, "RootA").unwrap();
    let b_id = child_by_title(&rt, None, "RootB").unwrap();
    let b_file_before = child_by_title(&rt, Some(&b_id), "b.md").unwrap();
    let sub_id = child_by_title(&rt, Some(&a_id), "sub").unwrap();

    rt.update(|s, tx| {
        s.folders.tree.set_expanded(&sub_id, true);
        s.folders.expand(&sub_id, tx);
    });
    poll_until(&mut rt, |rt| child_by_title(rt, Some(&sub_id), "a.md").is_some());

    // Watched dirs dirty tracking: first take returns Some, immediate second returns None.
    rt.update(|s, _| {
        assert!(s.folders.take_watched_dirs_if_changed().is_some());
        assert!(s.folders.take_watched_dirs_if_changed().is_none());
    });

    // Add a file in RootA/sub and blast 150 duplicate notifications for that single folder.
    let sub_canonical = fs::canonicalize(root_a.join("sub")).unwrap();
    fs::write(sub_canonical.join("z_added.md"), "# z").unwrap();
    let invalidations_before = rt.state.folders.invalidated_folders_total();

    rt.update(|s, tx| {
        let ready = HashSet::from([sub_canonical.clone()]);
        for _ in 0..150 {
            s.folders.refresh_notified(&ready, tx);
        }
    });
    poll_until(&mut rt, |rt| child_by_title(rt, Some(&sub_id), "z_added.md").is_some());

    // Only RootA/sub was invalidated (append-only fast path), RootB remained untouched.
    assert!(rt.state.folders.invalidated_folders_total() >= invalidations_before + 1);
    assert!(rt.state.folders.coalescer().total_coalesced() > 0);
    assert_eq!(child_by_title(&rt, Some(&b_id), "b.md").as_deref(), Some(b_file_before.as_str()));
}

#[test]
fn user_collapse_during_inflight_expand_drops_stale_result_and_wins() {
    let f = Fixture::new();
    let root = f.0.join("Workspace");
    fs::create_dir_all(root.join("docs")).unwrap();
    fs::write(root.join("docs/one.md"), "# one").unwrap();

    let mut rt = runtime(&[]);
    settle(&mut rt);
    rt.update(|s, tx| s.folders.begin(root.clone(), tx));
    poll_until(&mut rt, |rt| rt.state.folders.root_count() == 1);

    let root_id = child_by_title(&rt, None, "Workspace").unwrap();
    let docs_id = child_by_title(&rt, Some(&root_id), "docs").unwrap();

    // Start async expand, then immediately collapse before polling the worker result.
    rt.update(|s, tx| {
        s.folders.tree.set_expanded(&docs_id, true);
        s.folders.expand(&docs_id, tx);
        // User immediately collapses while background scan is in flight.
        s.folders.tree.set_expanded(&docs_id, false);
        s.folders.collapsed(&docs_id);
    });

    // Wait for background worker to finish and be polled.
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        rt.update(|s, tx| {
            s.folders.poll(tx);
        });
        if rt.state.folders.stale_dropped_count() > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }

    assert!(rt.state.folders.stale_dropped_count() >= 1, "stale background expand must be dropped");
    assert!(!rt.state.folders.tree.is_expanded(&docs_id), "user collapse must win over stale scan");
    assert!(!rt.state.folders.tree.has_children(&docs_id), "stale children must not be published");
}

#[test]
fn atomic_replace_delete_and_missing_root_are_handled_safely() {
    let f = Fixture::new();
    let root = f.0.join("AtomicRoot");
    fs::create_dir_all(&root).unwrap();
    let keep = root.join("keep.md");
    let doomed = root.join("doomed.md");
    fs::write(&keep, "# v1").unwrap();
    fs::write(&doomed, "# doomed").unwrap();

    let mut rt = runtime(&[]);
    settle(&mut rt);
    rt.update(|s, tx| s.folders.begin(root.clone(), tx));
    poll_until(&mut rt, |rt| rt.state.folders.root_count() == 1);

    let root_id = child_by_title(&rt, None, "AtomicRoot").unwrap();
    let doomed_id = child_by_title(&rt, Some(&root_id), "doomed.md").unwrap();
    rt.update(|s, _| {
        s.folders.tree.select(&doomed_id);
    });

    // Atomic replacement of keep.md + deletion of doomed.md.
    let tmp = root.join(".keep.tmp");
    fs::write(&tmp, "# v2").unwrap();
    fs::rename(&tmp, &keep).unwrap();
    fs::remove_file(&doomed).unwrap();

    let root_canonical = fs::canonicalize(&root).unwrap();
    rt.update(|s, tx| {
        s.folders.refresh_notified(&HashSet::from([root_canonical.clone()]), tx);
    });
    poll_until(&mut rt, |rt| child_by_title(rt, Some(&root_id), "doomed.md").is_none());

    // Nearest surviving ancestor (root_id) is selected when selected file is deleted.
    assert_eq!(rt.state.folders.tree.cursor(), Some(root_id.as_str()));
    assert!(child_by_title(&rt, Some(&root_id), "keep.md").is_some());

    // Removing the entire root directory on disk clears stale children cleanly without panicking.
    fs::remove_dir_all(&root).unwrap();
    rt.update(|s, tx| {
        s.folders.refresh_notified(&HashSet::from([root_canonical]), tx);
    });
    poll_until(&mut rt, |rt| !rt.state.folders.tree.has_children(&root_id));
    assert!(rt.state.folders.notice.is_some());
}

#[test]
fn stress_10k_plus_synthetic_entries_realize_only_viewport_window_in_native_tree() {
    let mut rt = runtime(&[]);
    settle(&mut rt);

    // Populate 10,101 synthetic visible rows across 2 roots (100 dirs x 100 files + deep chain).
    let mut total_inserted = 0usize;
    rt.update(|s, _| {
        s.set_workspace_visible(true);
        let folders: &mut FolderTree = &mut s.folders;
        let (r1, r1_id, _) = folders.projection.add_root(true, true);
        let r1_path = PathBuf::from("/synthetic/root-one");
        folders.tree.insert_branch(
            None,
            r1_id.clone(),
            Node { path: r1_path.clone(), title: "root-one".into(), dir: true, load: Load::Loaded },
        );
        folders.tree.set_expanded(&r1_id, true);

        let mut dir_specs = Vec::with_capacity(100);
        for d in 0..100 {
            let rel = format!("dir-{d:03}");
            let dir_id = stable_node_id(r1, Path::new(&rel));
            dir_specs.push(ChildSpec { id: dir_id.clone(), is_dir: true });
            folders.tree.insert_branch(
                Some(&r1_id),
                dir_id.clone(),
                Node {
                    path: r1_path.join(&rel),
                    title: rel.clone(),
                    dir: true,
                    load: Load::Loaded,
                },
            );
            folders.tree.set_expanded(&dir_id, true);
        }
        folders.projection.reconcile_children(&r1_id, &dir_specs);

        for (d, dir_spec) in dir_specs.iter().enumerate() {
            folders.projection.set_expanded(&dir_spec.id, true);
            let mut file_specs = Vec::with_capacity(100);
            for f in 0..100 {
                let rel = format!("dir-{d:03}/note-{f:03}.md");
                let file_id = stable_node_id(r1, Path::new(&rel));
                file_specs.push(ChildSpec { id: file_id.clone(), is_dir: false });
                folders.tree.insert(
                    Some(&dir_spec.id),
                    file_id,
                    Node {
                        path: r1_path.join(&rel),
                        title: format!("note-{f:03}.md"),
                        dir: false,
                        load: Load::Unseen,
                    },
                );
            }
            folders.projection.reconcile_children(&dir_spec.id, &file_specs);
        }

        let visible = folders.projection.visible_len();
        assert_eq!(visible, 10_101);
        assert_eq!(folders.tree.visible_len(), 10_101);
        total_inserted = visible;
    });

    settle(&mut rt);
    assert_eq!(total_inserted, 10_101);
    assert!(rt.find("workspace-files-tree").is_some());

    // Verify viewport windowing realizes only ~30-35 rows out of 10,101.
    let mut top_realized = 0usize;
    let mut mid_realized = 0usize;
    rt.update(|s, _| {
        let top = s.folders.visible_window(0.0, 600.0, 24.0, 4);
        let mid = s.folders.visible_window(5000.0 * 24.0, 600.0, 24.0, 4);
        top_realized = top.realized_count();
        mid_realized = mid.realized_count();
    });
    assert!(top_realized > 0 && top_realized <= 40, "top realized = {top_realized}");
    assert!(mid_realized > 0 && mid_realized <= 40, "mid realized = {mid_realized}");
}

#[test]
fn privacy_canary_files_tree_diagnostics_never_log_paths_or_names() {
    let f = Fixture::new();
    let secret_root = f.0.join("SECRET_CANARY_ROOT_224");
    let secret_sub = secret_root.join("SECRET_CANARY_SUBDIR");
    fs::create_dir_all(&secret_sub).unwrap();
    fs::write(secret_sub.join("SECRET_CANARY_FILE.md"), "# canary").unwrap();

    let before_len = crate::app_log::captured().len();
    let mut rt = runtime(&[]);
    settle(&mut rt);
    rt.update(|s, tx| s.folders.begin(secret_root.clone(), tx));
    poll_until(&mut rt, |rt| rt.state.folders.root_count() == 1);

    let root_id = child_by_title(&rt, None, "SECRET_CANARY_ROOT_224").unwrap();
    let sub_id = child_by_title(&rt, Some(&root_id), "SECRET_CANARY_SUBDIR").unwrap();
    rt.update(|s, tx| {
        s.folders.tree.set_expanded(&sub_id, true);
        s.folders.expand(&sub_id, tx);
    });
    poll_until(&mut rt, |rt| child_by_title(rt, Some(&sub_id), "SECRET_CANARY_FILE.md").is_some());

    // Trigger incremental refresh + root removal.
    let sub_canon = fs::canonicalize(&secret_sub).unwrap();
    fs::write(sub_canon.join("SECRET_SECOND_FILE.md"), "# second").unwrap();
    rt.update(|s, tx| {
        s.folders.refresh_notified(&HashSet::from([sub_canon]), tx);
    });
    poll_until(&mut rt, |rt| child_by_title(rt, Some(&sub_id), "SECRET_SECOND_FILE.md").is_some());
    rt.update(|s, _| {
        assert!(s.folders.remove_root(&root_id));
    });

    let records: Vec<String> = crate::app_log::captured()
        .into_iter()
        .skip(before_len)
        .filter(|line| line.contains(r#""target":"files_tree""#))
        .collect();
    assert!(!records.is_empty(), "expected files_tree app_log records");
    for line in &records {
        assert!(
            !line.contains("SECRET_CANARY_ROOT_224")
                && !line.contains("SECRET_CANARY_SUBDIR")
                && !line.contains("SECRET_CANARY_FILE")
                && !line.contains("SECRET_SECOND_FILE"),
            "privacy canary leaked into files_tree log: {line}"
        );
    }
}
