use crate::{
    menu_tests::{key, more, runtime, settle},
    workspace::Mode,
};
use nomder_core::preview_style::{Store, Style};
use rune::{Key, KeyEvent, Mods};

fn command(c: char) -> KeyEvent {
    KeyEvent {
        key: Key::Command(c),
        mods: Mods {
            ctrl: !cfg!(target_os = "macos"),
            cmd: true,
            ..Default::default()
        },
    }
}

#[test]
fn from_more_settings_is_not_a_document_and_cannot_edit_or_close_the_source() {
    let mut rt = runtime(&[]);
    rt.click("mode-editor");
    settle(&mut rt);
    key(&mut rt, Key::Text("sentinel".into()));
    let docs = rt.state.docs.len();
    let doc = rt.state.active_doc().unwrap();
    let (id, source, caret) = (doc.id, doc.edit.text.clone(), doc.edit.focus);
    let active = rt.state.active;
    more(&mut rt, "settings");
    assert!(rt.find("settings-view").is_some());
    assert!(rt.find(&format!("source-{id}")).is_none());
    key(&mut rt, Key::Text("MUST NOT BE INSERTED".into()));
    rt.key(command('n'));
    rt.key(command(','));
    settle(&mut rt);
    assert_eq!(rt.state.docs.len(), docs);
    assert_eq!(rt.state.active, active);
    rt.key(command('w'));
    settle(&mut rt);
    assert!(!rt.state.settings.is_open());
    assert_eq!(rt.state.active_doc().unwrap().id, id);
    assert_eq!(rt.state.active_doc().unwrap().edit.text, source);
    assert_eq!(rt.state.active_doc().unwrap().edit.focus, caret);
    assert_eq!(rt.state.active_doc().unwrap().mode, Mode::Editor);
    assert!(rt.find(&format!("source-{id}")).is_some());
    assert!(rt.state.pending_close.is_none());
    assert!(rt.state.active_doc().unwrap().edit.focused);
    let mut expected = source;
    expected.insert(caret, '!');
    key(&mut rt, Key::Text("!".into()));
    assert_eq!(rt.state.active_doc().unwrap().edit.text, expected);
}
#[test]
fn shortcut_settings_uses_existing_preferences_and_nested_back_stays_on_settings() {
    let fixture = crate::menu_tests::Fixture::new();
    let saved = fixture.0.join("preview-style");
    let mut rt = runtime(&[]);
    rt.state.preview_style = Store::load(saved.clone());
    rt.key(command(','));
    settle(&mut rt);
    assert!(rt.state.settings.is_open());
    rt.click("settings-dark");
    settle(&mut rt);
    assert!(rt.state.dark);
    rt.click("settings-github");
    settle(&mut rt);
    assert_eq!(Store::load(saved).selected(), Style::GitHub);
    rt.click("settings-images");
    settle(&mut rt);
    rt.click("settings-clear");
    settle(&mut rt);
    assert!(rt.find("settings-keep").is_some());
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    assert!(rt.state.settings.is_open());
    assert!(!rt.state.settings.confirm_clear);
    rt.click("settings-system");
    settle(&mut rt);
    rt.click("settings-associations");
    settle(&mut rt);
    assert!(rt.state.association_panel.is_some());
    rt.key(command('w'));
    settle(&mut rt);
    assert!(rt.state.association_panel.is_none());
    assert!(rt.state.settings.is_open());
    key(&mut rt, Key::Escape);
    settle(&mut rt);
    assert!(!rt.state.settings.is_open());
    more(&mut rt, "theme");
    assert!(!rt.state.dark);
    rt.key(command(','));
    settle(&mut rt);
    assert!(rt.find("settings-light").is_some());
    assert_eq!(rt.state.preview_style.selected(), Style::GitHub);
    assert!(!rt.state.dark);
}

#[test]
fn preview_and_split_offsets_survive_settings_round_trip() {
    let fixture = crate::menu_tests::Fixture::new();
    let long = (0..180)
        .map(|i| format!("## Heading {i}\n\nParagraph {i} with a few words.\n\n"))
        .collect::<String>();
    let file = fixture.file("long.md", &long);
    let mut rt = runtime(&[file]);
    for split in [false, true] {
        if split {
            rt.click("mode-split");
            settle(&mut rt);
        }
        let (x, y) = rt.find("scroll-1").expect("mounted preview");
        rt.wheel(x, y, -450.);
        settle(&mut rt);
        settle(&mut rt);
        let preview = rt.scroll_offset_f64("scroll-1").unwrap().1;
        assert!(preview > 60.);
        let editor = if split {
            rt.scroll_offset_f64("editor-scroll-1").unwrap().1
        } else {
            0.
        };
        rt.key(command(','));
        settle(&mut rt);
        assert!(rt.find("settings-view").is_some());
        rt.click("settings-back");
        settle(&mut rt);
        settle(&mut rt);
        assert!((rt.scroll_offset_f64("scroll-1").unwrap().1 - preview).abs() < 2.);
        if split {
            assert!((rt.scroll_offset_f64("editor-scroll-1").unwrap().1 - editor).abs() < 2.);
        }
    }
}
