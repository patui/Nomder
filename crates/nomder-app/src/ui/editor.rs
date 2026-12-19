use super::scroll_sync;
use crate::workspace::{Mode, State};
use rune::{Color, El, ScrollSpec, TextStyle, col};
use rune_kit::{CodeEditor, Kit};

pub(super) fn pane(s: &State, k: &Kit, reading_bg: Color) -> El {
    let d = &s.docs[s.active];

    let id = d.id;
    let mut source = CodeEditor::new(&d.edit)
        .key(format!("source-{id}"))
        .label("Markdown source")
        .style(TextStyle::new(13., 400.).mono().lh(19.))
        .language("markdown")
        .wrap(true)
        .plain()
        .internal_scroll(false)
        .on_edit_opt(move |s: &mut State| {
            s.docs.iter_mut().find(|d| d.id == id).map(|d| &mut d.edit)
        })
        .on_key(|s: &mut State, ev, tx| {
            if ev.key == rune::Key::Tab && ev.mods.ctrl {
                s.cycle_tab(ev.mods.shift, tx);
                true
            } else {
                false
            }
        })
        .on_input_selection(move |s: &mut State, tx| {
            if s.docs.iter().any(|d| d.id == id && d.draft_key.is_some()) {
                // A checkpointed draft has no stable filename in the tab session.
                // Keep its caret current after movement even when the text is unchanged.
                s.note_edit(id, tx);
            }
        })
        .on_change(move |s: &mut State, tx| {
            if let Some(d) = s.docs.iter_mut().find(|d| d.id == id) {
                if let Some(delay) = d.edit_preview(std::time::Instant::now()) {
                    tx.wake_after(delay);
                } else {
                    s.search_index = None;
                }
                s.note_edit(id, tx);
            }
        });
    if d.mode == Mode::Split || d.session_caret.is_some() {
        source = source.layout_handle(&d.scroll_sync.source);
    }
    let pane = col()
        .key(format!("editor-scroll-{id}"))
        .grow(1.)
        .h_full()
        .min_w(0.)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .fill(reading_bg)
        .child(source.build(k));
    if d.mode == Mode::Split {
        scroll_sync::viewport(pane, id, 0)
    } else {
        pane
    }
}
