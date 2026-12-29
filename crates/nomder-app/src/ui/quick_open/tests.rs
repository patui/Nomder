use crate::menu_tests::{Fixture, key, runtime, settle};
use rune::{Key, KeyEvent, Mods};
use std::fs;

fn cmd_p() -> KeyEvent {
    KeyEvent {
        key: Key::Command('p'),
        mods: Mods {
            ctrl: !cfg!(target_os = "macos"),
            cmd: true,
            ..Mods::NONE
        },
    }
}

#[test]
fn quick_open_lists_workspace_and_recent_without_logging_paths() {
    let f = Fixture::new();
    let root = f.0.join("ws-root");
    fs::create_dir_all(root.join("docs")).unwrap();
    let a = root.join("Alpha.md");
    let b = root.join("docs").join("Beta.md");
    fs::write(&a, "# Alpha").unwrap();
    fs::write(&b, "# Beta").unwrap();
    let recent = f.file("RecentOnly.md", "# Recent");
    let mut rt = runtime(&[recent.clone()]);
    rt.update(|s, tx| {
        s.folders.begin(root.clone(), tx);
    });
    for _ in 0..60 {
        settle(&mut rt);
        if rt.state.folders.root_count() > 0 {
            break;
        }
    }
    assert!(rt.state.folders.root_count() > 0, "workspace root failed to load");
    let start = crate::app_log::captured().len();
    rt.key(cmd_p());
    settle(&mut rt);
    assert!(rt.state.search_host().is_open(), "Quick Open should open on Mod+P");
    assert!(rt.find("quick-open-query").is_some());
    assert!(
        !rt.state.search_host().hits.is_empty(),
        "expected ranked hits, got none"
    );

    rt.click("quick-open-query");
    settle(&mut rt);
    key(&mut rt, Key::Text("alpha".into()));
    settle(&mut rt);
    let hits = rt.state.search_host().hits.clone();
    assert!(
        hits.iter().any(|h| h.abs_path.ends_with("Alpha.md")),
        "alpha query should rank Alpha.md: {hits:?}"
    );

    key(&mut rt, Key::Enter);
    settle(&mut rt);
    assert!(!rt.state.search_host().is_open());
    assert!(
        rt.state
            .docs
            .iter()
            .any(|d| d.path.as_ref().is_some_and(|p| p.ends_with("Alpha.md"))),
        "Enter should open the ranked file"
    );

    let logs: Vec<_> = crate::app_log::captured()[start..]
        .iter()
        .filter(|l| l.contains("search_index") || l.contains("modal"))
        .cloned()
        .collect();
    assert!(
        logs.iter().any(|l| l.contains("search_index") && l.contains("build")),
        "missing index build log: {logs:?}"
    );
    assert!(
        logs.iter().any(|l| l.contains("latency_bucket")),
        "missing latency bucket: {logs:?}"
    );
    for needle in [
        a.to_string_lossy().as_ref(),
        b.to_string_lossy().as_ref(),
        recent.to_string_lossy().as_ref(),
        "Alpha.md",
        "alpha",
        "ws-root",
    ] {
        assert!(
            logs.iter().all(|l| !l.contains(needle)),
            "privacy canary failed for {needle}: {logs:?}"
        );
    }
}

#[test]
fn quick_open_escape_closes_and_root_removal_evicts_index() {
    let f = Fixture::new();
    let root = f.0.join("evict-root");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("Keep.md"), "# Keep").unwrap();
    let mut rt = runtime(&[]);
    rt.update(|s, tx| s.folders.begin(root.clone(), tx));
    for _ in 0..60 {
        settle(&mut rt);
        if rt.state.folders.root_count() > 0 {
            break;
        }
    }
    rt.key(cmd_p());
    settle(&mut rt);
    assert!(rt.state.search_host().is_open());
    let start = crate::app_log::captured().len();
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    assert!(!rt.state.search_host().is_open());

    let root_id = rt
        .state
        .folders
        .tree
        .children(None)
        .next()
        .map(str::to_owned)
        .expect("root");
    rt.update(|s, _| {
        assert!(s.folders.remove_root(&root_id));
        s.note_workspace_root_removed();
    });
    settle(&mut rt);
    let logs: Vec<_> = crate::app_log::captured()[start..]
        .iter()
        .filter(|l| l.contains("search_index") || l.contains("modal"))
        .cloned()
        .collect();
    assert!(
        logs.iter().any(|l| l.contains("evict")),
        "missing evict log: {logs:?}"
    );
    assert!(logs.iter().all(|l| !l.contains("Keep.md") && !l.contains("evict-root")));
}
