//! Choose the Outline presentation (drawer or inline) before issuing focus.
//! The width resolver owns the host, and the document owns the caret and anchor.
use super::{Origin, available, blocked, hold_visible_heading, no_headings, return_to_document,
            rows, scope, shown, supports_inline_outline};
use crate::ui::{motion, narrow};
use crate::workspace::{Mode, State};
use rune::Tx;

/// The command requests focus, never toggle. Both activation paths open through
/// the same responsive host before asking Rune to focus a not-yet-mounted row.
pub(crate) fn focus(s: &mut State, tx: &mut Tx) -> &'static str {
    focus_with_visibility(s, tx, true)
}

fn focus_with_visibility(s: &mut State, tx: &mut Tx, keyboard: bool) -> &'static str {
    if blocked(s) { return "refused_surface"; }
    if !available(s) { return "refused_unavailable"; }
    narrow::flush_noted_width(s);
    let drawer = narrow::is_narrow(s);
    let Some(doc) = s.active_doc() else { return "refused_unavailable" };
    let id = doc.id;
    let initial_mode = doc.mode;
    if s.outline_nav.within == Some(id) && shown(s) {
        return "already_focused";
    }
    let origin = if s.find_open && s.query.focused {
        Origin::Find
    } else if initial_mode == Mode::Live {
        Origin::Live
    } else if initial_mode.editor() && (doc.editor().focused || !initial_mode.preview()) {
        Origin::Source
    } else {
        Origin::Preview
    };
    if drawer {
        // The overlaid drawer needs no inline preview pane (including Source).
        narrow::open_outline(s, tx);
    } else {
        hold_visible_heading(s, tx);
        if initial_mode == Mode::Editor {
            s.request_mode(Mode::Split, tx);
        }
        if !s.active_doc().is_some_and(|d| supports_inline_outline(d.mode)) {
            return "refused_no_inline_host";
        }
        s.outline = true;
        motion::begin_sidebar_transition(s, tx, motion::TransitionKind::OutlineSidebar);
    }
    s.outline_nav.origin = Some((id, origin));
    s.menu.close("outline");
    let doc = s.active_doc().expect("active outline document");
    let final_mode = doc.mode;
    crate::op_log::operation(crate::app_log::Level::Info, "outline_open", &[
        ("doc", crate::app_log::Value::Count(id)),
        ("mode", crate::app_log::Value::Code(crate::op_log::mode_name(initial_mode))),
        ("target_mode", crate::app_log::Value::Code(crate::op_log::mode_name(final_mode))),
        ("preserved_mode", crate::app_log::Value::Flag(initial_mode == final_mode)),
        ("headings", crate::app_log::Value::Count(rows(doc).len() as u64)),
        ("input", crate::app_log::Value::Code(if keyboard { "keyboard" } else { "pointer" })),
        ("host", crate::app_log::Value::Code(if drawer { "drawer" } else { "inline" })),
    ]);
    if rows(doc).len() == 0 {
        tx.focus(no_headings(id), keyboard);
    } else {
        tx.focus_next_in(scope(id), keyboard);
    }
    "requested"
}

pub(in crate::ui) fn toggle(s: &mut State, tx: &mut Tx) {
    toggle_with_visibility(s, tx, false);
}

pub(super) fn toggle_with_visibility(s: &mut State, tx: &mut Tx, keyboard: bool) {
    if blocked(s) { return; }
    narrow::flush_noted_width(s);
    if narrow::outline_drawer_open(s) {
        narrow::dismiss_outline(s, tx);
    } else if shown(s) {
        hold_visible_heading(s, tx);
        return_to_document(s, tx, keyboard);
        s.outline = false;
        motion::begin_sidebar_transition(s, tx, motion::TransitionKind::OutlineSidebar);
    } else {
        focus_with_visibility(s, tx, keyboard);
    }
}

pub(crate) fn leave_focus(s: &mut State, tx: &mut Tx) -> bool {
    !blocked(s) && shown(s) && return_to_document(s, tx, true)
}

#[cfg(test)]
mod tests {
    use crate::{app, menu_tests::{Fixture, settle}, workspace::{Mode, State}};
    use rune::{Env, Key, KeyEvent, Mods};

    #[test]
    fn narrow_shortcut_is_idempotent_and_preserves_scrolled_document_and_selection() {
        let fixture = Fixture::new();
        let bytes = (0..32).map(|i| format!("# Section {i}\n\nParagraph.\n\n"))
            .collect::<String>();
        let path = fixture.file("outline.md", &bytes);
        for mode in [Mode::Editor, Mode::Live, Mode::Split, Mode::Preview] {
            let mut rt = app::build().with_state(State::default())
                .headless_runtime((580., 500.), Env::new(false, 1.));
            rt.update(|s, _| s.open(std::slice::from_ref(&path)));
            rt.frame(0.);
            rt.update(|s, tx| s.request_mode(mode, tx));
            settle(&mut rt);
            let doc = rt.state.active_doc().unwrap();
            let id = doc.id;
            let scroll = match mode {
                Mode::Editor => format!("editor-scroll-{id}"),
                Mode::Live => format!("live-rows-scroll-{id}-{}", doc.live.as_ref().unwrap().field.model_id()),
                Mode::Preview | Mode::Split => format!("scroll-{id}"),
            };
            rt.update(|s, _| s.active_doc_mut().unwrap().editor_mut().set_selection(8, 2));
            settle(&mut rt);
            let (x, y) = rt.find(&scroll).unwrap();
            rt.wheel(x, y, -330.);
            settle(&mut rt);
            let before = rt.scroll_offset_f64(&scroll).unwrap().1;
            assert!(before > 1., "{mode:?} fixture did not scroll");
            for _ in 0..2 {
                rt.key(KeyEvent {key: Key::Command('o'), mods: Mods {cmd:true, shift:true,
                    ctrl: !cfg!(target_os="macos"), logo: cfg!(target_os="macos"), ..Mods::default()}});
                settle(&mut rt);
                assert!(rt.find("narrow-outline-drawer").is_some(), "{mode:?}");
                assert!(rt.elements().iter().any(|e| e.focused &&
                    e.key.as_deref().is_some_and(|k| k.starts_with("toc-"))));
                let d = rt.state.active_doc().unwrap();
                assert_eq!((d.id, d.mode, d.editor().anchor, d.editor().focus), (id, mode, 8, 2));
                assert_eq!(d.editor().text, bytes);
                assert!(!d.dirty());
                let after = rt.scroll_offset_f64(&scroll).unwrap().1;
                assert!((after - before).abs() < 1., "{mode:?}: {before} -> {after}");
            }
            rt.key(Key::Escape.into());
            settle(&mut rt);
            assert!(rt.find("narrow-outline-drawer").is_none());
            assert!(rt.elements().iter().any(|e| e.focused && e.key.as_deref() == Some("outline-direct")));
        }
    }
}
