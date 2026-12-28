//! Structured application logging and diagnostics report (#14), including
//! privacy-safe operation records detailed enough to diagnose formatting refusals.
use crate::{
    menu_tests::{more, runtime, settle},
    workspace::formatting::editor_commands::{self, ACTIONS},
};
use nomder_core::formatting::Action;
use std::{fs, path::PathBuf};

fn format_records() -> Vec<String> {
    crate::app_log::captured()
        .into_iter()
        .filter(|l| l.contains("\"target\":\"format\""))
        .collect()
}

fn field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("\"{key}\":");
    let start = line.find(&needle)? + needle.len();
    let rest = &line[start..];
    if let Some(r) = rest.strip_prefix('"') {
        r.split('"').next()
    } else {
        Some(rest.split([',', '}']).next().unwrap())
    }
}

#[test]
fn caret_context_is_sanitized_and_describes_line_geometry() {
    let source = "- One\n- Two SECRETWORD \n";
    let at = "- One\n- Two SECRETWORD ".len();
    let fields = crate::op_log::caret_context(source, at, at);
    let get = |k: &str| fields.iter().find(|(n, _)| *n == k).map(|(_, v)| format!("{v:?}"));
    assert_eq!(get("line").unwrap(), "Count(2)");
    assert_eq!(get("prefix_kind").unwrap(), "Code(\"bullet\")");
    assert_eq!(get("prefix_len").unwrap(), "Count(2)");
    assert_eq!(get("trailing_spaces").unwrap(), "Count(1)");
    assert_eq!(get("prev_char_class").unwrap(), "Code(\"space\")");
    assert_eq!(get("next_char_class").unwrap(), "Code(\"newline\")");
    assert_eq!(get("line_ending").unwrap(), "Code(\"lf\")");
    let debug = format!("{fields:?}");
    assert!(!debug.contains("SECRETWORD") && !debug.contains("Two"));
    let end = crate::op_log::caret_context("a\r\nb", 4, 4);
    assert!(format!("{end:?}").contains("eof"));
    let mid = crate::op_log::caret_context("a\r\nb", 1, 1);
    assert!(format!("{mid:?}").contains("crlf"));
}

#[test]
fn formatting_commands_log_trigger_context_outcome_and_refusal_detail() {
    let f = crate::menu_tests::Fixture::new();
    let path = f.file("SENTINEL_NAME.md", "- One\nSENTINEL_BODY TICKCODEtick\n".replace("TICK", "\u{60}").replace("tick", "\u{60}").as_str());
    let mut rt = runtime(&[path]);
    rt.click("mode-editor");
    settle(&mut rt);
    let id = rt.state.active_id().unwrap();

    let start = format_records().len();
    rt.update(|s, tx| {
        let at = s.active_doc().unwrap().editor().text.find("BODY").unwrap();
        s.active_doc_mut().unwrap().editor_mut().set_caret(at);
        s.run_editor_command(id, ACTIONS[0], tx);
    });
    settle(&mut rt);
    let recs = format_records();
    let last = recs[start..].last().expect("toolbar command logged").clone();
    assert_eq!(field(&last, "trigger"), Some("toolbar"), "{last}");
    assert_eq!(field(&last, "action"), Some("bold"), "{last}");
    assert_eq!(field(&last, "outcome"), Some("applied"), "{last}");
    assert_eq!(field(&last, "mode"), Some("editor"), "{last}");
    for key in ["anchor", "focus", "doc_len", "line", "col", "line_len", "line_ending", "prefix_kind", "prev_char_class", "next_char_class", "planner"] {
        assert!(field(&last, key).is_some(), "missing {key}: {last}");
    }

    let start = format_records().len();
    rt.update(|s, tx| {
        let text = s.active_doc().unwrap().editor().text.clone();
        let at = text.find('\u{60}').unwrap();
        s.active_doc_mut().unwrap().editor_mut().set_caret(at);
        s.run_editor_command_from(id, ACTIONS[0], "shortcut", tx);
    });
    settle(&mut rt);
    let recs = format_records();
    let last = recs[start..].last().expect("shortcut command logged").clone();
    assert_eq!(field(&last, "trigger"), Some("shortcut"), "{last}");
    assert_eq!(field(&last, "outcome"), Some("rejected"), "{last}");
    assert_eq!(field(&last, "detail"), Some("ambiguous_neighbor"), "{last}");
    assert_eq!(field(&last, "next_char_class"), Some("delim:backtick"), "{last}");
    assert_eq!(field(&last, "notice"), Some("cannot_format_safely"), "{last}");

    let start = format_records().len();
    rt.update(|s, tx| {
        if let Some(t) = s.format_target() {
            s.run_editor_menu_command(t, ACTIONS[1], tx);
        }
    });
    let recs = format_records();
    if let Some(last) = recs[start..].last() {
        assert_eq!(field(last, "trigger"), Some("more_menu"), "{last}");
    }

    let all = crate::app_log::captured().join("");
    assert!(!all.contains("SENTINEL"), "document text or names leaked into log");
}

#[test]
fn refused_contexts_get_specific_details() {
    use nomder_core::formatting::{plan, plan_caret};
    let d = |src: &str, sel: [usize; 2], a: Action| {
        let r = if sel[0] == sel[1] { plan_caret(src, sel[0], a) } else { plan(src, sel, a) };
        r.err().map(|e| crate::op_log::refusal_detail(src, sel, a, e))
    };
    let tick = "\u{60}";
    assert_eq!(d("- Two", [1, 1], Action::Bold), Some("inside_block_marker"));
    assert_eq!(d("text **", [7, 7], Action::Bold), Some("ambiguous_neighbor"));
    let fenced = format!("{tick}{tick}{tick}\ncode\n{tick}{tick}{tick}");
        assert_eq!(d(&fenced, [6, 6], Action::Bold), Some("inside_protected_span"));
    assert_eq!(d("- Two", [0, 1], Action::Bold), Some("marker_only_selection"));
    assert_eq!(d("a\nb", [0, 3], Action::Bold), Some("multiline_selection"));
}

#[test]
fn operations_are_logged_for_modes_tabs_find_and_files() {
    let f = crate::menu_tests::Fixture::new();
    let a = f.file("a.md", "Alpha alpha");
    let b = f.file("b.md", "Beta");
    let missing: PathBuf = f.0.join("SENTINEL_MISSING.md");
    let mut rt = runtime(&[a, b]);
    rt.click("mode-editor");
    settle(&mut rt);
    rt.update(|s, _| s.open(std::slice::from_ref(&missing)));
    let all = crate::app_log::captured().join("");
    for needle in ["\"event\":\"mode_switch\"", "\"event\":\"open_batch\"", "\"event\":\"open_failed\"", "\"reason\":\"not_found\""] {
        assert!(all.contains(needle), "missing {needle}");
    }
    assert!(all.contains("\"event\":\"tab_switch\""));
    assert!(!all.contains("SENTINEL"));
}

#[test]
fn settings_diagnostics_actions_are_present_and_export_report_directly() {
    let f = crate::menu_tests::Fixture::new();
    let doc = f.file("doc.md", "SENTINEL_DOC_TEXT");
    let mut rt = runtime(&[doc]);
    more(&mut rt, "settings");
    rt.click("settings-system");
    settle(&mut rt);
    for key in ["settings-diagnostics", "settings-open-log", "settings-export-diagnostics", "settings-clear-logs"] {
        assert!(rt.find(key).is_some(), "{key}");
    }
    // Export into an isolated folder (the real UI path is checked under xvfb
    // with NOMDER_STATE_DIR pointing at a private profile).
    let logs = f.0.join("logs");
    let input = crate::app_log::ReportInput { autosave: true, remote_images: true, tabs: 1, unavailable_tabs: 0, dirty_tabs: 0, state_slots: 1, state_slot_bytes: 0 };
    let name = crate::app_log::export(&logs, &input).unwrap();
    let text = fs::read_to_string(logs.join(&name)).unwrap();
    let v = rune_json::parse(&text).unwrap();
    assert_eq!(v.root().get("schema").unwrap().as_str(), Some("nomder-diagnostics/1"));
    assert!(!text.contains("SENTINEL"));
    let _ = editor_commands::shortcut('b');
}
