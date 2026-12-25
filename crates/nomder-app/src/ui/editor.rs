use super::{scroll_sync, theme::rgb};
use crate::workspace::{Mode, State};
use rune::{Color, El, ScrollSpec, col};
use rune_kit::{CodeEditor, Kit, ScrollBar, ScrollBarStyle};

pub(super) fn pane(s: &State, k: &Kit, reading_bg: Color) -> El {
    let d = s.active_doc().expect("pane requires an active tab");

    let id = d.id;
    let mut source = CodeEditor::new(d.editor())
        .key(format!("source-{id}"))
        .label("Markdown source")
        .style(super::typography::editor_style(s.appearance.current()))
        .language("markdown")
        .wrap(true)
        .plain()
        .internal_scroll(false)
        .on_edit_opt(move |s: &mut State| {
            s.docs.iter_mut().find(|d| d.id == id).and_then(|d| d.loaded_editor_mut())
        })
        .on_key(move |s: &mut State, ev, tx| {
            if s.slash_key(id, ev, tx) { return true; }
            if super::typography::keyboard(s, ev, tx) || super::formatting_toolbar::source_key(s, id, ev, tx) { return true; }
            if ev.key == rune::Key::Tab && ev.mods.ctrl {
                s.cycle_tab(ev.mods.shift, tx);
                true
            } else {
                false
            }
        })
        .on_input_paste(move |s: &mut State, content, tx| s.paste_image(id, content, tx))
        .on_input_press(|s: &mut State, _, _| {
            s.dismiss_slash();
            false
        })
        .on_blur(|s: &mut State, _| s.dismiss_slash())
        .on_input_selection(move |s: &mut State, tx| {
            s.dismiss_stale_slash();
            if s.docs.iter().any(|d| d.id == id && d.draft_key.is_some()) {
                // A checkpointed draft has no stable filename in the tab session.
                // Keep its caret current after movement even when the text is unchanged.
                s.note_edit(id, tx);
            }
        })
        .on_change(move |s: &mut State, tx| s.note_slash_source_change(id, tx));
    if d.mode == Mode::Split || d.session_caret.is_some() || d.editor().text.len() <= 256 * 1024 {
        // A full source-layout snapshot is already used in split mode.
        // Do not add that per-frame work to ordinary editing of multi-MiB files.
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
        .child(source.build(k).on_layout_tx(move |s: &mut State, _, tx| {
            tx.live_only();
            let _ = super::scroll_sync::restore_editor_font(s, id, None, tx);
            if let Some(d) = s.active_doc_mut().filter(|d| d.id == id && d.scroll_sync.outline_reveal.is_some()) {
                super::outline::reveal_split_source(d, tx);
            }
            if let Some(d) = s.active_doc_mut().filter(|d| d.id == id && d.view_anchor.pending.as_ref().is_some_and(|p| p.need_editor)) {
                super::scroll_sync::try_apply_editor_restore(d, None, tx);
            }
            if let Some(d) = s.active_doc_mut().filter(|d| d.id == id) {
                super::scroll_sync::reconcile_editor_anchor_after_layout(d, tx);
            }
        }));
    // The outer container owns scrolling, so it also owns the scrollbar. Match the
    // preview and continuous reading viewports: native, inside, always visible, 8 px.
    scroll_sync::viewport(pane, id, 0)
        .scroll_bar_styled(
            ScrollBarStyle::native(
                if s.dark {
                    rgb(95, 98, 105)
                } else {
                    rgb(211, 211, 211)
                },
                if s.dark {
                    rgb(125, 128, 135)
                } else {
                    rgb(173, 175, 179)
                },
            )
            .inside()
            .always_visible()
            .width(8.),
        )
        .grow(1.)
        .h_full()
        .min_w(0.)
}
