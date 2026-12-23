use crate::{
    menu_tests::{Fixture, runtime, settle},
    workspace::{Mode, State},
};
use nomder_core::reading_stats;
use rune::Runtime;

fn label(rt: &Runtime<State>) -> Option<String> {
    rt.elements()
        .iter()
        .find(|e| e.key.as_deref() == Some("reading-stats"))
        .and_then(|e| e.text.clone())
}

fn expected(text: &str) -> Option<String> {
    reading_stats::count(text).status_label()
}

fn wait_for_label(rt: &mut Runtime<State>, want: &Option<String>) {
    for _ in 0..200 {
        settle(rt);
        std::thread::sleep(std::time::Duration::from_millis(20));
        rt.frame(1.0);
        if label(rt) == *want {
            return;
        }
    }
    panic!("status bar never showed {want:?}; last {:?}", label(rt));
}

#[test]
fn status_bar_shows_reading_statistics_for_the_open_document() {
    let f = Fixture::new();
    let text = "# 标题\n\nHello 世界, this is a mixed document.\n";
    let path = f.file("mixed.md", text);
    let mut rt = runtime(&[path]);
    settle(&mut rt);
    assert_eq!(label(&rt), expected(text));
    let shown = label(&rt).unwrap();
    assert!(shown.starts_with("4 CJK · "), "{shown}");
    assert!(shown.ends_with("< 1 min"), "{shown}");
    assert!(rt.find("workspace-status").is_some());
}

#[test]
fn welcome_document_shows_statistics_and_empty_document_hides_them() {
    let mut rt = runtime(&[]);
    settle(&mut rt);
    let welcome = rt.state.active_doc().unwrap().editor().text.clone();
    assert!(!welcome.is_empty());
    assert_eq!(label(&rt), expected(&welcome));

    rt.update(|s, _| {
        let d = s.active_doc_mut().unwrap();
        d.editor_mut().replace_text_recorded(String::new());
    });
    settle(&mut rt);
    assert_eq!(label(&rt), None);
    assert!(rt.find("workspace-status").is_none(), "empty status bar stays hidden");
}

#[test]
fn statistics_update_after_edits_undo_and_mode_switches() {
    let f = Fixture::new();
    let path = f.file("edit.md", "one two three");
    let mut rt = runtime(&[path]);
    settle(&mut rt);
    assert_eq!(label(&rt).as_deref(), Some("0 CJK · 3 words · 13 chars · < 1 min"));

    rt.click("mode-editor");
    settle(&mut rt);
    rt.update(|s, _| {
        let d = s.active_doc_mut().unwrap();
        d.editor_mut().set_caret(usize::MAX);
        d.editor_mut().insert(" 中文内容 four");
    });
    settle(&mut rt);
    let edited = rt.state.active_doc().unwrap().editor().text.clone();
    assert_eq!(edited, "one two three 中文内容 four");
    assert_eq!(label(&rt), expected(&edited));
    assert!(label(&rt).unwrap().starts_with("4 CJK · 4 words · "));

    rt.update(|s, _| {
        s.active_doc_mut().unwrap().editor_mut().undo();
    });
    settle(&mut rt);
    assert_eq!(label(&rt).as_deref(), Some("0 CJK · 3 words · 13 chars · < 1 min"));

    for mode in ["mode-split", "mode-preview", "mode-editor"] {
        rt.click(mode);
        settle(&mut rt);
        assert_eq!(label(&rt).as_deref(), Some("0 CJK · 3 words · 13 chars · < 1 min"), "{mode}");
    }
}

#[test]
fn statistics_follow_tab_switches_and_reuse_the_cached_revision() {
    let f = Fixture::new();
    let a = f.file("a.md", "alpha beta gamma delta");
    let b = f.file("b.md", "中文文档内容");
    let mut rt = runtime(&[a, b]);
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().title(), "b.md");
    assert_eq!(label(&rt).as_deref(), Some("6 CJK · 0 words · 6 chars · < 1 min"));

    rt.click("select-1");
    settle(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().title(), "a.md");
    assert_eq!(label(&rt).as_deref(), Some("0 CJK · 4 words · 22 chars · < 1 min"));

    let before = rt.state.reading_stats.borrow().sync_counts;
    for _ in 0..5 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(
        rt.state.reading_stats.borrow().sync_counts,
        before,
        "unchanged revisions must be served from the cache"
    );

    rt.click("select-2");
    settle(&mut rt);
    assert_eq!(label(&rt).as_deref(), Some("6 CJK · 0 words · 6 chars · < 1 min"));
}

#[test]
fn statistics_share_the_status_bar_with_messages_without_overlap() {
    let f = Fixture::new();
    let path = f.file("msg.md", "status message test");
    let mut rt = runtime(&[path]);
    rt.update(|s, _| s.status = "Copied link address".into());
    settle(&mut rt);
    let els = rt.elements();
    let rect = |key: &str| {
        els.iter()
            .find(|e| e.key.as_deref() == Some(key))
            .map(|e| e.rect)
            .unwrap_or_else(|| panic!("missing {key}"))
    };
    let bar = rect("workspace-status");
    let stats = rect("reading-stats");
    let message = els
        .iter()
        .find(|e| e.text.as_deref() == Some("Copied link address"))
        .expect("status message")
        .rect;
    assert!(message[0] + message[2] <= stats[0] + 0.5, "message {message:?} overlaps stats {stats:?}");
    assert!(stats[0] + stats[2] <= bar[0] + bar[2] + 0.5, "stats {stats:?} exceed bar {bar:?}");
    assert!(stats[1] >= bar[1] - 0.5 && stats[1] + stats[3] <= bar[1] + bar[3] + 0.5);
    assert!(rt.find("clear-status").is_some());
}

#[test]
fn large_resident_document_is_counted_in_background_and_updates_after_idle() {
    let f = Fixture::new();
    let text = "word ".repeat(80_000) + &"汉字".repeat(1_000);
    assert!(text.len() > 256 * 1024 && text.len() < 16 * 1024 * 1024);
    let path = f.file("large-resident.md", &text);
    let mut rt = runtime(&[path]);
    wait_for_label(&mut rt, &expected(&text));
    assert_eq!(rt.state.reading_stats.borrow().background_jobs, 1);
    assert_eq!(rt.state.reading_stats.borrow().sync_counts, 0);

    rt.update(|s, _| {
        let d = s.active_doc_mut().unwrap();
        d.editor_mut().set_caret(usize::MAX);
        d.editor_mut().insert(" extra words appended");
    });
    let edited = rt.state.active_doc().unwrap().editor().text.clone();
    wait_for_label(&mut rt, &expected(&edited));
    assert_ne!(expected(&edited), expected(&text));
}

#[test]
fn read_only_paged_document_counts_the_whole_file_not_one_page() {
    let f = Fixture::new();
    let text = "段落文字 paragraph text here\r\n\r\n".repeat(500_000);
    assert!(text.len() > 16 * 1024 * 1024);
    let path = f.file("paged.md", &text);
    let mut rt = runtime(&[path]);
    settle(&mut rt);
    let d = rt.state.active_doc().unwrap();
    assert!(d.large.is_some(), "fixture must open as a paged read-only document");
    assert!(d.large.as_ref().unwrap().text.len() < text.len());
    assert_eq!(d.mode, Mode::Preview);
    wait_for_label(&mut rt, &expected(&text));
    let stats = rt.state.reading_stats_cached().unwrap();
    assert_eq!(stats, reading_stats::count(&text));
}
