use crate::{
    app,
    menu_tests::{Fixture, key, settle},
    workspace::State,
};
use nomder_core::appearance::{EDITOR_DEFAULT, PREVIEW_DEFAULT, Store};
use rune::{Env, Key, KeyEvent, Mods, ResolvedTextStyle, Runtime};

fn rt() -> Runtime<State> {
    app::build()
        .with_state(State::default())
        .headless_runtime((1080., 760.), Env::new(false, 1.))
}

fn command(rt: &mut Runtime<State>, c: char) {
    rt.key(KeyEvent {
        key: Key::Command(c),
        mods: Mods {
            ctrl: !cfg!(target_os = "macos"),
            cmd: true,
            ..Default::default()
        },
    });
    settle(rt);
}

fn style(rt: &Runtime<State>, id: &str) -> ResolvedTextStyle {
    rt.elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some(id))
        .and_then(|e| e.text_style)
        .unwrap_or_else(|| panic!("No text style for {id}"))
}

fn preview_sample_style(rt: &Runtime<State>) -> ResolvedTextStyle {
    rt.elements()
        .into_iter()
        .find(|e| !e.exiting && e.text.as_deref() == Some("Field notes"))
        .and_then(|e| e.text_style)
        .expect("the rendered font sample must contain an actual styled heading")
}

#[test]
fn shortcuts_resize_the_focused_pane_only_and_preserve_shell_style() {
    let mut rt = rt();
    settle(&mut rt);
    rt.click("mode-split");
    settle(&mut rt);
    let editor = style(&rt, "input");
    let heading = style(&rt, "heading-0-0");
    assert_eq!((editor.size, heading.size), (13., 28.));
    let prev = rt.state.active_doc().unwrap().editor().text.clone();
    let caret = rt.state.active_doc().unwrap().editor().focus;
    let header_geometry = rt.find("window-close").unwrap();
    command(&mut rt, '=');
    assert_eq!(style(&rt, "input").size, 14.);
    assert_eq!(style(&rt, "heading-0-0"), heading);
    assert_eq!(rt.state.active_doc().unwrap().editor().focus, caret);
    command(&mut rt, '0');
    assert_eq!(style(&rt, "input").size, 13.);
    rt.click("mode-preview");
    settle(&mut rt);
    command(&mut rt, '+');
    assert!((style(&rt, "heading-0-0").size - 30.8).abs() < 0.01);
    assert_eq!(rt.state.appearance.current().editor_size, EDITOR_DEFAULT);
    assert_eq!(rt.find("window-close").unwrap(), header_geometry);
    command(&mut rt, '0');
    assert_eq!(style(&rt, "heading-0-0"), heading);
    assert_eq!(
        rt.state.appearance.current().preview_percent,
        PREVIEW_DEFAULT
    );
    assert_eq!(rt.state.active_doc().unwrap().editor().text, prev);
}

#[cfg(target_os = "linux")]
#[test]
fn settings_apply_named_faces_and_persist_both_choices() {
    let f = Fixture::new();
    let path = f.0.join("appearance");
    let mut rt = rt();
    rt.state.appearance = Store::load(path.clone());
    settle(&mut rt);
    command(&mut rt, ',');
    let select = |rt: &mut Runtime<State>, pane: &str, name: &str| {
        let trigger = format!("settings-{pane}-family-value-trigger");
        rt.update(|_, tx| tx.scroll_into_view(trigger.clone()));
        settle(rt);
        rt.click(&trigger);
        settle(rt);
        assert!(
            rt.find("search").is_some(),
            "the chooser search must be visible"
        );
        key(rt, Key::Text(name.into()));
        settle(rt);
        rt.click(&format!("settings-{pane}-family-option-{name}"));
        settle(rt);
    };
    select(&mut rt, "editor", "DejaVu Serif");
    assert_eq!(
        style(&rt, "settings-editor-sample-text").family.as_deref(),
        Some("DejaVu Serif")
    );
    assert!(rt.state.appearance.current().preview_family.is_empty());
    select(&mut rt, "preview", "DejaVu Sans Mono");
    assert_eq!(
        preview_sample_style(&rt).family.as_deref(),
        Some("DejaVu Sans Mono")
    );
    rt.update(|_, tx| tx.scroll_into_view("settings-preview-larger"));
    settle(&mut rt);
    rt.click("settings-preview-larger");
    settle(&mut rt);
    let saved = Store::load(path);
    assert_eq!(saved.current().editor_family, "DejaVu Serif");
    assert_eq!(saved.current().preview_family, "DejaVu Sans Mono");
    assert_eq!(saved.current().preview_percent, 110);
    rt.click("settings-back");
    settle(&mut rt);
    assert_eq!(
        style(&rt, "heading-0-0").family.as_deref(),
        Some("DejaVu Sans Mono")
    );
    rt.click("mode-editor");
    settle(&mut rt);
    assert_eq!(style(&rt, "input").family.as_deref(), Some("DejaVu Serif"));
    assert!(rt.state.active_doc().unwrap().editor().text.contains("中文"));
}

#[test]
fn font_picker_escape_and_default_selection_preserve_settings_navigation() {
    let f = Fixture::new();
    let mut rt = rt();
    rt.state.appearance = Store::load(f.0.join("font-default"));
    let mut prefs = rt.state.appearance.current().clone();
    prefs.editor_family = "Missing Test Font".into();
    rt.state.appearance.apply(prefs).unwrap();
    settle(&mut rt);
    command(&mut rt, ',');
    let trigger = "settings-editor-family-value-trigger";
    rt.click(trigger);
    settle(&mut rt);
    assert!(rt.find("settings-editor-family-option-:default").is_some());
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    assert!(rt.state.settings.is_open());
    assert!(rt.find("search").is_none());
    assert_eq!(
        rt.state.appearance.current().editor_family,
        "Missing Test Font"
    );
    rt.click(trigger);
    settle(&mut rt);
    rt.click("settings-editor-family-option-:default");
    settle(&mut rt);
    assert!(rt.state.appearance.current().editor_family.is_empty());
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    assert!(!rt.state.settings.is_open());
}

#[test]
fn live_samples_follow_each_pane_size_without_changing_the_other() {
    let f = Fixture::new();
    let mut rt = rt();
    rt.state.appearance = Store::load(f.0.join("sample-appearance"));
    settle(&mut rt);
    command(&mut rt, ',');
    let editor = "settings-editor-sample-text";
    let editor_before = style(&rt, editor);
    let preview_before = preview_sample_style(&rt);
    assert_eq!(editor_before.size, f32::from(EDITOR_DEFAULT));
    rt.click("settings-editor-larger");
    settle(&mut rt);
    assert_eq!(style(&rt, editor).size, editor_before.size + 1.);
    assert_eq!(preview_sample_style(&rt), preview_before);

    rt.update(|_, tx| tx.scroll_into_view("settings-preview-larger"));
    settle(&mut rt);
    rt.click("settings-preview-larger");
    settle(&mut rt);
    assert_eq!(style(&rt, editor).size, editor_before.size + 1.);
    assert!((preview_sample_style(&rt).size - preview_before.size * 1.1).abs() < 0.01);
    assert_eq!(rt.state.appearance.current().preview_percent, 110);
}

#[test]
fn editor_reflow_stays_on_the_same_source_row_and_preserves_caret() {
    let f = Fixture::new();
    let document = (0..180)
        .map(|i| format!("Section {i} with 中文 text and enough words to wrap.\n"))
        .collect::<String>();
    let path = f.file("long.md", &document);
    let mut rt = rt();
    rt.update(|s, _| s.open(&[path]));
    settle(&mut rt);
    rt.click("mode-editor");
    settle(&mut rt);
    let (x, y) = rt.find("editor-scroll-1").unwrap();
    rt.wheel(x, y, -1500.);
    settle(&mut rt);
    settle(&mut rt);
    let anchor = |rt: &Runtime<State>| {
        let y = rt.scroll_offset_f64("editor-scroll-1").unwrap().1 as f32;
        rt.state
            .active_doc()
            .unwrap()
            .scroll_sync
            .source
            .read_anchor_at(y)
            .unwrap()
            .line
    };
    let before = anchor(&rt);
    assert!(before > 4);
    let caret = rt.state.active_doc().unwrap().editor().focus;
    command(&mut rt, '=');
    assert!(
        anchor(&rt).abs_diff(before) <= 1,
        "{before} -> {}",
        anchor(&rt)
    );
    assert_eq!(rt.state.active_doc().unwrap().editor().focus, caret);
}

#[test]
fn preview_reflow_keeps_position_at_high_zoom_and_wraps_content() {
    let file = Fixture::new();
    let content = (0..95)
        .map(|i| {
            format!(
                "## Chapter {i}\n\n{}\n\n",
                "中文 Markdown body with a rather long paragraph that has to wrap. ".repeat(6)
            )
        })
        .collect::<String>();
    let path = file.file("large-preview.md", &content);
    let mut rt = rt();
    rt.update(|s, _| s.open(&[path]));
    settle(&mut rt);
    let (x, y) = rt.find("scroll-1").unwrap();
    rt.wheel(x, y, -3100.);
    settle(&mut rt);
    settle(&mut rt);
    let ratio = |rt: &Runtime<State>| {
        let pos = rt
            .state
            .active_doc()
            .unwrap()
            .reading_position
            .snapshot
            .as_ref()
            .unwrap()
            .position;
        pos.offset[1] / pos.max[1]
    };
    let before = ratio(&rt);
    assert!(before > 0.02 && before < 0.8, "{before}");
    for _ in 0..10 {
        command(&mut rt, '=');
    }
    assert_eq!(rt.state.appearance.current().preview_percent, 200);
    assert_eq!(style(&rt, "heading-1-0").size, 48.);
    assert!(
        (ratio(&rt) - before).abs() < 0.08,
        "reading position: {before} -> {}",
        ratio(&rt)
    );
    assert!(!rt.state.active_doc().unwrap().dirty());
}
