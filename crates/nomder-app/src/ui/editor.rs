use crate::workspace::State;
use nomder_core::outline::headings;
use rune::{Color, El, ScrollSpec, TextStyle, col};
use rune_kit::{CodeEditor, Kit};

pub(super) fn pane(s: &State, k: &Kit, reading_bg: Color) -> El {
    let d = &s.docs[s.active];

    let id = d.id;
    let source = CodeEditor::new(&d.edit)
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
        .on_change(move |s: &mut State, _| {
            if let Some(d) = s.docs.iter_mut().find(|d| d.id == id) {
                d.outline = headings(&d.edit.text);
            }
        })
        .build(k);
    col()
        .key(format!("editor-scroll-{id}"))
        .grow(1.)
        .h_full()
        .min_w(0.)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .fill(reading_bg)
        .child(source)
}
