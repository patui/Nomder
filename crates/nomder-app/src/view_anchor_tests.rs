use crate::{
    menu_tests::{Fixture, runtime, settle},
    workspace::Mode,
};
use rune::{Key, KeyEvent, Mods};

fn long_doc(sections: usize, secret: Option<&str>) -> String {
    let mut s = String::new();
    for i in 0..sections {
        if let Some(tok) = secret {
            s.push_str(&format!("# Section {i:02} {tok}\n\n"));
        } else {
            s.push_str(&format!("# Section {i:02}\n\n"));
        }
        for p in 0..3 {
            s.push_str(&format!(
                "Paragraph {p} of section {i:02}. This is a multi-line sample paragraph with enough words to give every view mode realistic vertical height and clean block landmarks.\n\n"
            ));
        }
    }
    s
}

fn settle_more(rt: &mut rune::Runtime<crate::workspace::State>) {
    for _ in 0..6 {
        settle(rt);
        rt.update(|s, tx| crate::ui::scroll_sync::poll_view_anchor_restores(s, tx));
        rt.frame(1. / 60.);
    }
    settle(rt);
}

fn live_scroll_key(rt: &rune::Runtime<crate::workspace::State>) -> String {
    let d = rt.state.active_doc().expect("active doc");
    let fm = d.live.as_ref().expect("live surface").field.model_id();
    format!("live-rows-scroll-{}-{fm}", d.id)
}

fn wheel_key(rt: &mut rune::Runtime<crate::workspace::State>, key: &str, delta_y: f32) {
    let (cx, cy) = rt.find(key).unwrap_or_else(|| panic!("missing scroll viewport {key}"));
    rt.wheel(cx, cy, delta_y);
    settle(rt);
}

fn mode_button(mode: Mode) -> &'static str {
    match mode {
        Mode::Preview => "mode-preview",
        Mode::Live => "mode-live",
        Mode::Split => "mode-split",
        Mode::Editor => "mode-editor",
    }
}

fn scroll_offset_for_mode(rt: &rune::Runtime<crate::workspace::State>, mode: Mode, id: u64) -> f64 {
    match mode {
        Mode::Preview => rt.scroll_offset_f64(&format!("scroll-{id}")).unwrap().1,
        Mode::Editor => rt.scroll_offset_f64(&format!("editor-scroll-{id}")).unwrap().1,
        Mode::Live => rt.scroll_offset_f64(&live_scroll_key(rt)).unwrap().1,
        Mode::Split => rt.scroll_offset_f64(&format!("scroll-{id}")).unwrap().1,
    }
}

fn wheel_active_mode(rt: &mut rune::Runtime<crate::workspace::State>, mode: Mode, id: u64, steps: usize) {
    let key = match mode {
        Mode::Preview | Mode::Split => format!("scroll-{id}"),
        Mode::Editor => format!("editor-scroll-{id}"),
        Mode::Live => live_scroll_key(rt),
    };
    for _ in 0..steps {
        wheel_key(rt, &key, -360.);
    }
    settle_more(rt);
}

fn cmd_shift_o() -> KeyEvent {
    KeyEvent {
        key: Key::Command('o'),
        mods: Mods {
            cmd: true,
            ctrl: !cfg!(target_os = "macos"),
            logo: cfg!(target_os = "macos"),
            shift: true,
            ..Mods::default()
        },
    }
}

#[test]
fn outline_open_in_live_edit_preserves_live_mode_and_jumps_headings() {
    let f = Fixture::new();
    let content = long_doc(30, None);
    let path = f.file("live-outline.md", &content);
    let mut rt = runtime(&[path]);
    let id = rt.state.active_id().unwrap();

    rt.click("mode-live");
    settle_more(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Live);

    // Clicking Show Outline in Live Edit MUST preserve Mode::Live (fix #108).
    rt.click("outline-direct");
    settle_more(&mut rt);
    assert!(rt.state.outline, "outline should open");
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Live, "opening outline must stay in Live Edit");
    assert!(rt.find(&format!("outline-panel-{id}")).is_some(), "outline panel should mount in Live Edit");
    assert!(rt.find(&format!("toc-{id}-0")).is_some(), "outline headings should be listed in Live Edit");

    // Clicking a lower heading scrolls Live Edit to that heading and stays in Live Edit.
    let before = rt.scroll_offset_f64(&live_scroll_key(&rt)).unwrap().1;
    rt.click(&format!("toc-{id}-10"));
    settle_more(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Live);
    let after = rt.scroll_offset_f64(&live_scroll_key(&rt)).unwrap().1;
    assert!(after > before + 200., "Live Edit did not scroll on outline click: before={before}, after={after}");
    assert_eq!(rt.state.active_doc().unwrap().editor().text, content);

    // Closing Outline keeps Mode::Live.
    rt.click("outline-direct");
    settle_more(&mut rt);
    assert!(!rt.state.outline);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Live);

    // Keyboard shortcut Ctrl+Shift+O in Live Edit also preserves Mode::Live, and Esc returns focus.
    rt.key(cmd_shift_o());
    settle_more(&mut rt);
    assert!(rt.state.outline);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Live);
    rt.key(Key::Escape.into());
    settle_more(&mut rt);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Live);
    assert_eq!(rt.state.active_doc().unwrap().editor().text, content);
}

#[test]
fn preview_live_round_trip_preserves_middle_and_bottom_positions() {
    let f = Fixture::new();
    let content = long_doc(36, None);
    let path = f.file("roundtrip.md", &content);
    let mut rt = runtime(&[path]);
    let id = rt.state.active_id().unwrap();
    settle_more(&mut rt);

    // Scroll Preview to ~middle.
    wheel_active_mode(&mut rt, Mode::Preview, id, 8);
    let mid_preview = scroll_offset_for_mode(&rt, Mode::Preview, id);
    assert!(mid_preview > 400., "preview should scroll to middle: {mid_preview}");

    // Preview -> Live Edit preserves position (fix #95).
    rt.click("mode-live");
    settle_more(&mut rt);
    let mid_live = scroll_offset_for_mode(&rt, Mode::Live, id);
    assert!(mid_live > 200., "Preview -> Live jumped to top: mid_preview={mid_preview}, mid_live={mid_live}");

    // Live Edit -> Preview round-trip preserves position.
    rt.click("mode-preview");
    settle_more(&mut rt);
    let back_preview = scroll_offset_for_mode(&rt, Mode::Preview, id);
    assert!(
        (back_preview - mid_preview).abs() < 350. && back_preview > 200.,
        "Live -> Preview drifted: mid_preview={mid_preview}, back_preview={back_preview}"
    );

    // Scroll Preview near bottom.
    wheel_active_mode(&mut rt, Mode::Preview, id, 25);
    let bot_preview = scroll_offset_for_mode(&rt, Mode::Preview, id);
    assert!(bot_preview > mid_preview + 400., "preview should scroll near bottom: {bot_preview}");

    rt.click("mode-live");
    settle_more(&mut rt);
    let bot_live = scroll_offset_for_mode(&rt, Mode::Live, id);
    assert!(
        bot_live > mid_live + 200.,
        "Preview(bottom) -> Live did not preserve near-bottom position: mid_live={mid_live}, bot_live={bot_live}"
    );

    rt.click("mode-preview");
    settle_more(&mut rt);
    let bot_back = scroll_offset_for_mode(&rt, Mode::Preview, id);
    assert!(
        bot_back > mid_preview + 200.,
        "Live(bottom) -> Preview did not preserve near-bottom position: mid_preview={mid_preview}, bot_back={bot_back}"
    );
    assert_eq!(rt.state.active_doc().unwrap().editor().text, content);
}

#[test]
fn scrolling_destination_overrides_stale_preview_snapshot() {
    let f = Fixture::new();
    let content = long_doc(36, None);
    let path = f.file("stale-override.md", &content);
    let mut rt = runtime(&[path]);
    let id = rt.state.active_id().unwrap();
    settle_more(&mut rt);

    // Position Preview at region A (~top-third).
    wheel_active_mode(&mut rt, Mode::Preview, id, 4);
    let preview_a = scroll_offset_for_mode(&rt, Mode::Preview, id);
    assert!(preview_a > 150., "region A: {preview_a}");

    // Switch to Live Edit, then manually scroll much further down to region B.
    rt.click("mode-live");
    settle_more(&mut rt);
    let live_a = scroll_offset_for_mode(&rt, Mode::Live, id);
    assert!(live_a > 100., "live region A: {live_a}");

    wheel_active_mode(&mut rt, Mode::Live, id, 14);
    let live_b = scroll_offset_for_mode(&rt, Mode::Live, id);
    assert!(live_b > live_a + 400., "live region B: {live_a} -> {live_b}");

    // Return to Preview: MUST reflect region B, NOT stale preview_a and NOT 0.
    rt.click("mode-preview");
    settle_more(&mut rt);
    let preview_b = scroll_offset_for_mode(&rt, Mode::Preview, id);
    assert!(
        preview_b > preview_a + 350.,
        "Return to Preview restored stale snapshot or top: preview_a={preview_a}, preview_b={preview_b}"
    );
    assert_eq!(rt.state.active_doc().unwrap().editor().text, content);
}

#[test]
fn all_twelve_directed_mode_transitions_preserve_position_and_split_alignment() {
    let modes = [Mode::Preview, Mode::Live, Mode::Split, Mode::Editor];
    let content = long_doc(32, None);

    for from in modes {
        for to in modes {
            if from == to {
                continue;
            }
            let f = Fixture::new();
            let path = f.file("matrix.md", &content);
            let mut rt = runtime(&[path]);
            let id = rt.state.active_id().unwrap();
            if from != Mode::Preview {
                rt.click(mode_button(from));
                settle_more(&mut rt);
            } else {
                settle_more(&mut rt);
            }

            wheel_active_mode(&mut rt, from, id, 8);
            let before = scroll_offset_for_mode(&rt, from, id);
            assert!(before > 200., "{from:?}->{to:?}: source did not scroll ({before})");

            rt.click(mode_button(to));
            settle_more(&mut rt);
            assert_eq!(rt.state.active_doc().unwrap().mode, to);

            if to == Mode::Split {
                let ed = rt.scroll_offset_f64(&format!("editor-scroll-{id}")).unwrap().1;
                let pv = rt.scroll_offset_f64(&format!("scroll-{id}")).unwrap().1;
                assert!(
                    ed > 100. && pv > 100.,
                    "{from:?}->Split: both panes must preserve position (ed={ed}, pv={pv})"
                );
            } else {
                let after = scroll_offset_for_mode(&rt, to, id);
                assert!(
                    after > 100.,
                    "{from:?}->{to:?}: target reset to top (before={before}, after={after})"
                );
            }
            assert_eq!(rt.state.active_doc().unwrap().editor().text, content);
        }
    }
}

#[test]
fn view_anchor_and_outline_diagnostics_are_structured_and_privacy_safe() {
    let secret = "SECRET_DOC_TOKEN_98765";
    let f = Fixture::new();
    let content = long_doc(24, Some(secret));
    let path = f.file("private-anchor-check.md", &content);
    let mut rt = runtime(&[path]);
    let id = rt.state.active_id().unwrap();
    settle_more(&mut rt);

    wheel_active_mode(&mut rt, Mode::Preview, id, 6);
    let start = crate::app_log::captured().len();

    rt.click("mode-live");
    settle_more(&mut rt);
    rt.click("outline-direct");
    settle_more(&mut rt);
    rt.click(&format!("toc-{id}-12"));
    settle_more(&mut rt);

    let logs: Vec<String> = crate::app_log::captured().into_iter().skip(start).collect();
    assert!(
        logs.iter().any(|l| l.contains("view_anchor_capture") && l.contains("\"from_mode\":\"preview\"") && l.contains("\"to_mode\":\"live\"")),
        "missing view_anchor_capture log: {logs:?}"
    );
    assert!(
        logs.iter().any(|l| l.contains("view_anchor_restore") && l.contains("\"pane\":\"live\"") && l.contains("\"outcome\":\"restored\"")),
        "missing view_anchor_restore log: {logs:?}"
    );
    assert!(
        logs.iter().any(|l| l.contains("outline_open") && l.contains("\"mode\":\"live\"") && l.contains("\"preserved_mode\":true")),
        "missing outline_open log: {logs:?}"
    );
    assert!(
        logs.iter().any(|l| l.contains("outline_navigate") && l.contains("\"mode\":\"live\"") && l.contains("\"outcome\":\"jumped\"")),
        "missing outline_navigate log: {logs:?}"
    );
    assert!(
        logs.iter().all(|l| !l.contains(secret) && !l.contains("private-anchor-check")),
        "privacy leak detected in diagnostics: {logs:?}"
    );
}

/// Long mixed document: headings, paragraphs, lists, tables, fenced code and quotes.
fn mixed_doc(sections: usize) -> String {
    let mut s = String::new();
    for i in 1..=sections {
        s.push_str(&format!("## Section {i:02}\n\n"));
        for p in 0..3 {
            s.push_str(&format!(
                "Paragraph {p} of section {i:02}. Some text that wraps across the line to make realistic heights. Some text that wraps across the line to make realistic heights.\n\n"
            ));
        }
        for k in 0..4 {
            s.push_str(&format!("- List item {k} in section {i:02}\n"));
        }
        s.push_str("\n| Col A | Col B | Col C |\n|---|---|---|\n");
        for k in 0..4 {
            s.push_str(&format!("| a{k} | b{k} | c{k} |\n"));
        }
        s.push_str("\n```rust\n");
        for k in 0..8 {
            s.push_str(&format!("let value_{k} = {k};\n"));
        }
        s.push_str("```\n\n");
        s.push_str(&format!("> Quote in section {i:02}.\n\n"));
    }
    s
}

fn anchor_captures() -> Vec<(String, String, usize)> {
    crate::app_log::captured()
        .into_iter()
        .filter(|l| l.contains("view_anchor_capture"))
        .filter_map(|l| {
            let field = |name: &str| -> Option<String> {
                let key = format!("\"{name}\":");
                let start = l.find(&key)? + key.len();
                let rest = &l[start..];
                if let Some(r) = rest.strip_prefix('"') {
                    Some(r[..r.find('"')?].to_owned())
                } else {
                    Some(rest[..rest.find([',', '}'])?].to_owned())
                }
            };
            Some((
                field("from_mode")?,
                field("to_mode")?,
                field("source_line")?.parse().ok()?,
            ))
        })
        .collect()
}

/// Wheel-scroll without moving the caret, then switch modes. Editor -> Split narrows
/// the source pane after the restore ran against the previous full-width layout, so
/// the Split source pane (and the next capture from it) used to drift upward; leaving
/// Split for Preview then landed far above the reading position (#95).
#[test]
fn wheel_scroll_then_editor_split_preview_keeps_source_line_anchor() {
    for (sections, steps) in [(32usize, 80usize), (32, 16), (96, 200), (96, 30)] {
        let f = Fixture::new();
        let content = mixed_doc(sections);
        let total_lines = content.lines().count();
        let path = f.file("mixed-anchor.md", &content);
        let mut rt = runtime(&[path]);
        let id = rt.state.active_id().unwrap();
        settle_more(&mut rt);

        wheel_active_mode(&mut rt, Mode::Preview, id, steps);
        rt.click("mode-editor");
        settle_more(&mut rt);
        assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Editor);

        let start = anchor_captures().len();
        rt.click("mode-split");
        settle_more(&mut rt);
        settle_more(&mut rt);
        rt.click("mode-preview");
        settle_more(&mut rt);
        rt.click("mode-editor");
        settle_more(&mut rt);
        rt.click("mode-split");
        settle_more(&mut rt);
        settle_more(&mut rt);
        rt.click("mode-editor");
        settle_more(&mut rt);

        let caps = anchor_captures();
        let caps = &caps[start.min(caps.len())..];
        let line_of = |from: &str, to: &str| -> usize {
            caps.iter()
                .find(|(f, t, _)| f == from && t == to)
                .unwrap_or_else(|| panic!("missing capture {from}->{to}: {caps:?}"))
                .2
        };
        let editor_line = line_of("editor", "split");
        let split_line = line_of("split", "preview");
        assert!(
            split_line + 3 >= editor_line && split_line <= editor_line + 3,
            "sections={sections} steps={steps}: Split -> Preview captured line {split_line}, but Source was at line {editor_line} (total {total_lines}): {caps:?}"
        );
        let split_back = caps
            .iter()
            .rfind(|(f, t, _)| f == "split" && t == "editor")
            .map(|c| c.2)
            .unwrap();
        assert!(
            split_back + 3 >= editor_line && split_back <= editor_line + 3,
            "sections={sections} steps={steps}: Split -> Editor captured line {split_back}, expected about {editor_line}: {caps:?}"
        );
        if steps >= 80 {
            assert!(
                editor_line * 10 >= total_lines * 9,
                "bottom scroll should leave the viewport top near the end: line {editor_line} of {total_lines}"
            );
        }
        assert_eq!(rt.state.active_doc().unwrap().editor().text, content);
    }
}
