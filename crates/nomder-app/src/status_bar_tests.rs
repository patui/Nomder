//! The status bar reading statistics from #16 are removed (#43): the status
//! bar only appears for messages and the link "← Back" button, as before #16.
use crate::menu_tests::{Fixture, runtime, settle};

fn stats_like_text(text: &str) -> bool {
    text.contains(" CJK") || text.contains(" words") || text.contains(" chars") || text.contains(" min")
}

fn assert_no_reading_stats(rt: &rune::Runtime<crate::workspace::State>) {
    assert!(rt.find("reading-stats").is_none(), "reading statistics element must not exist");
    let leftovers: Vec<_> = rt
        .elements()
        .iter()
        .filter_map(|e| e.text.clone())
        .filter(|t| stats_like_text(t))
        .collect();
    assert!(leftovers.is_empty(), "statistics-like text rendered: {leftovers:?}");
}

#[test]
fn open_document_shows_no_status_bar_or_reading_statistics() {
    let f = Fixture::new();
    let a = f.file("a.md", "# 标题\n\nHello 世界, this is a mixed document.\n");
    let b = f.file("b.md", "中文文档内容\n");
    let mut rt = runtime(&[a, b]);
    settle(&mut rt);
    assert_no_reading_stats(&rt);
    assert!(rt.find("workspace-status").is_none(), "no message and no Back: status bar stays hidden");

    for mode in ["mode-editor", "mode-split", "mode-preview"] {
        rt.click(mode);
        settle(&mut rt);
        assert_no_reading_stats(&rt);
        assert!(rt.find("workspace-status").is_none(), "{mode}");
    }

    rt.click("mode-editor");
    settle(&mut rt);
    rt.update(|s, _| {
        let d = s.active_doc_mut().unwrap();
        d.editor_mut().set_caret(usize::MAX);
        d.editor_mut().insert(" 中文内容 four");
    });
    settle(&mut rt);
    assert_no_reading_stats(&rt);
    assert!(rt.find("workspace-status").is_none(), "editing does not bring back statistics");

    rt.click("select-1");
    settle(&mut rt);
    assert_no_reading_stats(&rt);
    assert!(rt.find("workspace-status").is_none(), "tab switch does not bring back statistics");
}

#[test]
fn welcome_document_shows_no_status_bar_or_reading_statistics() {
    let mut rt = runtime(&[]);
    settle(&mut rt);
    assert_no_reading_stats(&rt);
    assert!(rt.find("workspace-status").is_none());
}

#[test]
fn status_messages_still_show_the_status_bar_without_statistics() {
    let f = Fixture::new();
    let path = f.file("msg.md", "status message test");
    let mut rt = runtime(&[path]);
    rt.update(|s, _| s.status = "Copied link address".into());
    settle(&mut rt);
    assert!(rt.find("workspace-status").is_some());
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Copied link address")));
    assert!(rt.find("clear-status").is_some());
    assert_no_reading_stats(&rt);

    rt.click("clear-status");
    settle(&mut rt);
    assert!(rt.state.status.is_empty());
    assert!(rt.find("workspace-status").is_none(), "cleared message hides the status bar again");
}
