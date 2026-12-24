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


fn long_document() -> String {
    (0..160)
        .map(|i| format!("Paragraph {i} with enough text to make the document scroll.\n\n"))
        .collect()
}

fn long_rt(name: &str) -> (Fixture, Runtime<State>) {
    let f = Fixture::new();
    let path = f.file(name, &long_document());
    let mut rt = rt();
    rt.update(|s, _| s.open(&[path]));
    settle(&mut rt);
    (f, rt)
}

fn ctrl_wheel(rt: &mut Runtime<State>, key: &str, dy: f32) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
    rt.pointer_move(x, y);
    rt.wheel_event(
        rune::WheelEvent::new(0.0, dy)
            .at(x, y)
            .mods(Mods {
                ctrl: true,
                ..Default::default()
            })
            .ticks(Some(dy.signum()))
            .notch(true),
    );
    settle(rt);
}

fn plain_wheel(rt: &mut Runtime<State>, key: &str, dy: f32) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
    rt.pointer_move(x, y);
    rt.wheel(x, y, dy);
    settle(rt);
}

fn offset(rt: &Runtime<State>, key: &str) -> f64 {
    rt.scroll_offset_f64(key).unwrap_or_else(|| panic!("missing {key}")).1
}

#[derive(Clone, Copy)]
enum Pane {
    Editor,
    Preview,
}

/// With the zoom already at its maximum, Ctrl+wheel up changes nothing about layout, so the
/// scroll offset must stay exactly where it was; an unconsumed wheel would scroll.
fn no_scroll_at_limits(rt: &mut Runtime<State>, key: &str, pane: Pane) {
    use nomder_core::appearance::{EDITOR_MAX, PREVIEW_MAX};
    let mut prefs = rt.state.appearance.current().clone();
    match pane {
        Pane::Editor => prefs.editor_size = EDITOR_MAX,
        Pane::Preview => prefs.preview_percent = PREVIEW_MAX,
    }
    rt.update(move |s, _| s.appearance.apply(prefs).unwrap());
    settle(rt);
    plain_wheel(rt, key, -300.);
    let before = offset(rt, key);
    assert!(before > 0.);
    for _ in 0..3 {
        ctrl_wheel(rt, key, 120.);
        assert_eq!(offset(rt, key), before, "{key}: Ctrl+wheel up scrolled at the zoom limit");
    }
    // Precise Ctrl+scroll that stays below one step must not scroll either.
    let (x, y) = rt.find(key).unwrap();
    rt.wheel_event(
        rune::WheelEvent::new(0.0, -10.)
            .at(x, y)
            .mods(Mods { ctrl: true, ..Default::default() })
            .precise(true),
    );
    settle(rt);
    assert_eq!(offset(rt, key), before, "{key}: small precise Ctrl+scroll scrolled");
}

fn preview_percent(rt: &Runtime<State>) -> u16 {
    rt.state.appearance.current().preview_percent
}

fn editor_size(rt: &Runtime<State>) -> u8 {
    rt.state.appearance.current().editor_size
}

fn indicator_label(rt: &Runtime<State>) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some("zoom-indicator-label"))
        .and_then(|e| e.text.map(|t| t.to_string()))
}

#[test]
fn ctrl_wheel_zooms_the_preview_without_scrolling_and_plain_wheel_still_scrolls() {
    let (_f, mut rt) = long_rt("wheel-preview.md");
    rt.click("mode-preview");
    settle(&mut rt);
    plain_wheel(&mut rt, "scroll-1", -600.);
    let scrolled = offset(&rt, "scroll-1");
    assert!(scrolled > 100., "plain wheel must scroll the preview: {scrolled}");
    assert_eq!(preview_percent(&rt), PREVIEW_DEFAULT);
    assert!(indicator_label(&rt).is_none(), "plain wheel must not show the zoom pill");

    ctrl_wheel(&mut rt, "scroll-1", 120.);
    assert_eq!(preview_percent(&rt), PREVIEW_DEFAULT + 10, "Ctrl+wheel up zooms in");
    // Zooming re-wraps the preview and keeps the reading anchor, so the raw offset moves
    // exactly as it does for Ctrl+= (checked separately below at the zoom limit).
    assert!(offset(&rt, "scroll-1") > 0.);
    assert_eq!(editor_size(&rt), EDITOR_DEFAULT);
    assert_eq!(indicator_label(&rt).as_deref(), Some("110%"));

    ctrl_wheel(&mut rt, "scroll-1", -120.);
    ctrl_wheel(&mut rt, "scroll-1", -120.);
    assert_eq!(preview_percent(&rt), PREVIEW_DEFAULT - 10, "Ctrl+wheel down zooms out");
    assert_eq!(indicator_label(&rt).as_deref(), Some("90%"));

    // Precise trackpad deltas accumulate into whole steps instead of stepping per event.
    let (x, y) = rt.find("scroll-1").unwrap();
    let ctrl = Mods { ctrl: true, ..Default::default() };
    for _ in 0..3 {
        rt.wheel_event(rune::WheelEvent::new(0.0, 20.).at(x, y).mods(ctrl).precise(true));
        settle(&mut rt);
    }
    assert_eq!(preview_percent(&rt), PREVIEW_DEFAULT, "60 pt of precise travel is one step");
    no_scroll_at_limits(&mut rt, "scroll-1", Pane::Preview);
}

#[test]
fn ctrl_wheel_zooms_the_editor_without_scrolling_in_editor_and_split_modes() {
    let (_f, mut rt) = long_rt("wheel-editor.md");
    rt.click("mode-editor");
    settle(&mut rt);
    plain_wheel(&mut rt, "editor-scroll-1", -600.);
    let scrolled = offset(&rt, "editor-scroll-1");
    assert!(scrolled > 100., "plain wheel must scroll the editor: {scrolled}");
    assert_eq!(editor_size(&rt), EDITOR_DEFAULT);

    ctrl_wheel(&mut rt, "editor-scroll-1", 120.);
    assert_eq!(editor_size(&rt), EDITOR_DEFAULT + 1);
    assert_eq!(preview_percent(&rt), PREVIEW_DEFAULT);
    assert_eq!(indicator_label(&rt).as_deref(), Some(&*format!("{} pt", EDITOR_DEFAULT + 1)));
    ctrl_wheel(&mut rt, "editor-scroll-1", -120.);
    ctrl_wheel(&mut rt, "editor-scroll-1", -120.);
    assert_eq!(editor_size(&rt), EDITOR_DEFAULT - 1);
    no_scroll_at_limits(&mut rt, "editor-scroll-1", Pane::Editor);

    rt.click("mode-split");
    settle(&mut rt);
    command(&mut rt, '0');
    let editor_before = editor_size(&rt);
    ctrl_wheel(&mut rt, "editor-scroll-1", 120.);
    assert_eq!(editor_size(&rt), editor_before + 1, "Split: Ctrl+wheel over the editor resizes the editor");
    assert_eq!(preview_percent(&rt), PREVIEW_DEFAULT);
    ctrl_wheel(&mut rt, "scroll-1", 120.);
    assert_eq!(preview_percent(&rt), PREVIEW_DEFAULT + 10, "Split: Ctrl+wheel over the preview zooms the preview");
    assert_eq!(editor_size(&rt), editor_before + 1);
    assert_eq!(indicator_label(&rt).as_deref(), Some("110%"));
}

#[test]
fn ctrl_wheel_is_ignored_while_settings_or_the_image_viewer_is_open() {
    let (_f, mut rt) = long_rt("wheel-guards.md");
    rt.click("mode-preview");
    settle(&mut rt);
    command(&mut rt, ',');
    assert!(rt.state.settings.is_open());
    let (w, h) = (540., 380.);
    rt.pointer_move(w, h);
    rt.wheel_event(
        rune::WheelEvent::new(0.0, 120.)
            .at(w, h)
            .mods(Mods { ctrl: true, ..Default::default() })
            .ticks(Some(1.))
            .notch(true),
    );
    settle(&mut rt);
    assert_eq!(preview_percent(&rt), PREVIEW_DEFAULT, "Settings must ignore Ctrl+wheel zoom");
    assert!(!super::typography::indicator_visible(&rt.state));
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    assert!(!rt.state.settings.is_open());

    rt.update(|s, _| {
        s.viewing_image = Some(crate::ui::preview_media::ImageView {
            image: None,
            size: [100., 100.],
            alt: String::new(),
            src: String::new(),
            items: Vec::new(),
            index: 0,
        });
    });
    settle(&mut rt);
    ctrl_wheel(&mut rt, "image-viewer-backdrop", 120.);
    assert_eq!(preview_percent(&rt), PREVIEW_DEFAULT, "the image viewer must ignore Ctrl+wheel zoom");
    assert!(!super::typography::indicator_visible(&rt.state));
    rt.update(|s, _| s.viewing_image = None);
    settle(&mut rt);
    ctrl_wheel(&mut rt, "scroll-1", 120.);
    assert_eq!(preview_percent(&rt), PREVIEW_DEFAULT + 10);
}

#[test]
fn zoom_indicator_follows_shortcuts_and_hides_after_the_idle_timeout() {
    let mut rt = rt();
    settle(&mut rt);
    rt.click("mode-preview");
    settle(&mut rt);
    assert!(indicator_label(&rt).is_none());
    command(&mut rt, '=');
    assert_eq!(indicator_label(&rt).as_deref(), Some("110%"));
    // Still visible shortly before the timeout, refreshed by another step.
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(indicator_label(&rt).as_deref(), Some("110%"));
    command(&mut rt, '-');
    command(&mut rt, '-');
    assert_eq!(indicator_label(&rt).as_deref(), Some("90%"));
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(indicator_label(&rt).as_deref(), Some("90%"), "a new zoom step refreshes the timeout");
    command(&mut rt, '0');
    assert_eq!(indicator_label(&rt).as_deref(), Some("100%"));
    for _ in 0..120 {
        rt.frame(1.0 / 60.0);
    }
    assert!(indicator_label(&rt).is_none(), "the zoom pill hides after ~1.5 s idle");
    assert!(!super::typography::indicator_visible(&rt.state));

    rt.click("mode-editor");
    settle(&mut rt);
    command(&mut rt, '+');
    assert_eq!(indicator_label(&rt).as_deref(), Some(&*format!("{} pt", EDITOR_DEFAULT + 1)));
}

/// Rendered Live Edit geometry: laid-out text `[width, height]`, caret height and resolved
/// font size of the single native Live input.
#[derive(Clone, Copy, Debug)]
struct LiveGeometry {
    text_width: f32,
    text_height: f32,
    caret_height: f32,
    font_size: f32,
}

fn live_geometry(rt: &Runtime<State>) -> LiveGeometry {
    let input = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some("input"))
        .expect("mounted Live Edit input");
    let [text_width, text_height] = input.text_size.expect("laid-out Live Edit text");
    let caret_height = input.caret.expect("caret of the focused Live Edit input")[3];
    let font_size = input.text_style.expect("resolved Live Edit typography").size;
    LiveGeometry { text_width, text_height, caret_height, font_size }
}

/// Source bytes, source and display caret/selection, and the mounted task checkboxes
/// (key, label) that must keep their identity across a zoom reflow.
#[derive(Debug, PartialEq)]
struct LiveIdentity {
    source: String,
    source_selection: (usize, usize),
    display_selection: (usize, usize),
    input_range: Option<[usize; 2]>,
    tasks: Vec<(String, Option<String>)>,
}

fn live_identity(rt: &Runtime<State>) -> LiveIdentity {
    let d = rt.state.active_doc().unwrap();
    assert_eq!(d.mode, crate::workspace::Mode::Live);
    let live = d.live.as_ref().expect("mounted Live Edit");
    let mut tasks: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting && e.role == "checkbox")
        .filter_map(|e| e.key.clone().filter(|k| k.starts_with("live-task-")).map(|k| (k, e.label.clone())))
        .collect();
    tasks.sort();
    LiveIdentity {
        source: d.editor().text.clone(),
        source_selection: (d.editor().anchor, d.editor().focus),
        display_selection: (live.field.anchor, live.field.focus),
        input_range: rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("input"))
            .and_then(|e| e.edit_range),
        tasks,
    }
}

fn assert_live_zoom(rt: &Runtime<State>, percent: u16, pill: &str, step: &str) -> LiveGeometry {
    assert_eq!(preview_percent(rt), percent, "{step}: Live Edit zoom must change the preview zoom");
    assert_eq!(editor_size(rt), EDITOR_DEFAULT, "{step}: Live Edit zoom must not change the editor font size");
    assert_eq!(indicator_label(rt).as_deref(), Some(pill), "{step}: the Live Edit zoom pill shows the preview percentage");
    live_geometry(rt)
}

fn assert_scaled(before: LiveGeometry, after: LiveGeometry, ratio: f32, step: &str) {
    for (name, b, a) in [
        ("laid-out text width", before.text_width, after.text_width),
        ("laid-out text height", before.text_height, after.text_height),
        ("caret height", before.caret_height, after.caret_height),
        ("font size", before.font_size, after.font_size),
    ] {
        // Glyph advances are hinted, so the laid-out width only scales approximately.
        let tolerance = if name == "laid-out text width" { 0.05 } else { 0.02 };
        assert!(
            (a / b - ratio).abs() < tolerance,
            "{step}: rendered Live Edit {name} must scale by {ratio}: {b} -> {a} (x{})",
            a / b
        );
    }
}

/// Live Edit renders with the preview typography, so Ctrl+wheel, pinch and the zoom shortcuts
/// must zoom the preview percentage there and really resize the rendered Live document.
#[test]
fn live_edit_zoom_resizes_rendered_text_with_the_preview_zoom() {
    let f = Fixture::new();
    let doc = "# Title\n\nParagraph text here.\n\n```rust\nfn main() { println!(\"hello world\"); }\n```\n\n- [ ] task one\n- [x] task two\n";
    let path = f.file("live-zoom.md", doc);
    let mut rt = rt();
    rt.update(|s, _| s.open(std::slice::from_ref(&path)));
    settle(&mut rt);
    rt.click("mode-live");
    settle(&mut rt);
    rt.click("input");
    settle(&mut rt);
    // Put the caret on the fenced code line, as in the reported reproduction.
    key(&mut rt, Key::Down);
    settle(&mut rt);
    let identity = live_identity(&rt);
    assert_eq!(identity.source, doc);
    assert_eq!(
        identity.tasks,
        vec![
            ("live-task-8".to_owned(), Some("Task: task one".to_owned())),
            ("live-task-9".to_owned(), Some("Task: task two".to_owned())),
        ]
    );
    let base = live_geometry(&rt);
    assert_eq!(base.font_size, 15.);
    println!("MEASURE base 100%: {base:?}");

    // Ctrl+wheel up over the Live document zooms in.
    ctrl_wheel(&mut rt, "input", 120.);
    let wheel_in = assert_live_zoom(&rt, PREVIEW_DEFAULT + 10, "110%", "Ctrl+wheel up");
    println!("MEASURE Ctrl+wheel up 110%: {wheel_in:?}");
    assert_scaled(base, wheel_in, 1.1, "Ctrl+wheel up");
    assert_eq!(live_identity(&rt), identity, "Ctrl+wheel up keeps source, caret and task checkboxes");

    // Ctrl+wheel down twice zooms out below the default.
    ctrl_wheel(&mut rt, "input", -120.);
    ctrl_wheel(&mut rt, "input", -120.);
    let wheel_out = assert_live_zoom(&rt, PREVIEW_DEFAULT - 10, "90%", "Ctrl+wheel down");
    println!("MEASURE Ctrl+wheel down 90%: {wheel_out:?}");
    assert_scaled(base, wheel_out, 0.9, "Ctrl+wheel down");
    assert!(wheel_out.text_width < base.text_width && wheel_out.caret_height < base.caret_height);
    assert_eq!(live_identity(&rt), identity, "Ctrl+wheel down keeps source, caret and task checkboxes");

    // Keyboard shortcuts in Live Edit.
    command(&mut rt, '0');
    let reset = assert_live_zoom(&rt, PREVIEW_DEFAULT, "100%", "Ctrl+0");
    println!("MEASURE Ctrl+0 100%: {reset:?}");
    assert_scaled(base, reset, 1.0, "Ctrl+0");
    command(&mut rt, '=');
    let key_in = assert_live_zoom(&rt, PREVIEW_DEFAULT + 10, "110%", "Ctrl+=");
    println!("MEASURE Ctrl+= 110%: {key_in:?}");
    assert_scaled(base, key_in, 1.1, "Ctrl+=");
    command(&mut rt, '+');
    let key_in2 = assert_live_zoom(&rt, PREVIEW_DEFAULT + 20, "120%", "Ctrl++");
    println!("MEASURE Ctrl++ 120%: {key_in2:?}");
    assert_scaled(base, key_in2, 1.2, "Ctrl++");
    for _ in 0..3 {
        command(&mut rt, '-');
    }
    let key_out = assert_live_zoom(&rt, PREVIEW_DEFAULT - 10, "90%", "Ctrl+-");
    println!("MEASURE Ctrl+- 90%: {key_out:?}");
    assert_scaled(base, key_out, 0.9, "Ctrl+-");
    assert_eq!(live_identity(&rt), identity, "keyboard zoom keeps source, caret and task checkboxes");
    command(&mut rt, '0');
    let reset = assert_live_zoom(&rt, PREVIEW_DEFAULT, "100%", "Ctrl+0 after keyboard zoom");
    assert_scaled(base, reset, 1.0, "Ctrl+0 after keyboard zoom");

    // Ctrl+wheel over Live chrome outside the input uses the same preview route.
    ctrl_wheel(&mut rt, "live-viewport", 120.);
    let chrome_in = assert_live_zoom(&rt, PREVIEW_DEFAULT + 10, "110%", "Ctrl+wheel over the Live viewport");
    assert_scaled(base, chrome_in, 1.1, "Ctrl+wheel over the Live viewport");
    command(&mut rt, '0');
    settle(&mut rt);

    // Zoom limits clamp to the preview range and the pill keeps showing the percentage.
    for _ in 0..30 {
        command(&mut rt, '=');
    }
    let max = nomder_core::appearance::PREVIEW_MAX;
    let at_max = assert_live_zoom(&rt, max, &format!("{max}%"), "Ctrl+= at the maximum");
    println!("MEASURE max {max}%: {at_max:?}");
    assert_scaled(base, at_max, f32::from(max) / 100., "Ctrl+= at the maximum");
    for _ in 0..40 {
        command(&mut rt, '-');
    }
    let min = nomder_core::appearance::PREVIEW_MIN;
    let at_min = assert_live_zoom(&rt, min, &format!("{min}%"), "Ctrl+- at the minimum");
    println!("MEASURE min {min}%: {at_min:?}");
    assert_scaled(base, at_min, f32::from(min) / 100., "Ctrl+- at the minimum");
    command(&mut rt, '0');
    let reset = assert_live_zoom(&rt, PREVIEW_DEFAULT, "100%", "final Ctrl+0");
    println!("MEASURE final Ctrl+0 100%: {reset:?}");
    assert_scaled(base, reset, 1.0, "final Ctrl+0");
    assert_eq!(live_identity(&rt), identity, "reset keeps source, caret and task checkboxes");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), doc, "zooming never writes the file");

    // Leaving Live Edit, the source editor keeps its own editor font-size zoom.
    rt.click("mode-editor");
    settle(&mut rt);
    command(&mut rt, '=');
    assert_eq!(editor_size(&rt), EDITOR_DEFAULT + 1);
    assert_eq!(preview_percent(&rt), PREVIEW_DEFAULT);
    assert_eq!(indicator_label(&rt).as_deref(), Some(&*format!("{} pt", EDITOR_DEFAULT + 1)));
}
