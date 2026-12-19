use super::controls::button;
use crate::workspace::{Mode, State};
use rune::{
    El, TextEdit, Tx, row, text, text_input,
    tok::{self, type_},
};
use rune_kit::{
    Markdown,
    markdown::{self, Case},
};

pub(super) fn find_panel(s: &State, count: usize) -> El {
    let t = tok::theme(s.dark);
    row()
        .w_full()
        .h(37.)
        .items_center()
        .gap(4.)
        .px(12.)
        .fill(t.card)
        .child(
            text_input(&s.query, type_::LABEL)
                .key("find")
                .label("Find in preview")
                .single_line()
                .w(235.)
                .h(27.)
                .px(8.)
                .align_y(rune::Align::Center)
                .placeholder("Find in preview", t.text_secondary)
                .color(t.text)
                .fill(t.bg)
                .radius(4.)
                .on_edit(|s: &mut State| &mut s.query)
                .on_input_change(|s: &mut State, _| {
                    s.search_index = None;
                }),
        )
        .child(
            text(format!("{count}"))
                .key("find-count")
                .font(type_::LABEL)
                .color(t.text_secondary),
        )
        .child(button("prev", "↑", s.dark, |s, tx| {
            find_step(s, tx, false)
        }))
        .child(button("next", "↓", s.dark, |s, tx| {
            find_step(s, tx, true)
        }))
        .child(button("close-find", "×", s.dark, |s, _| {
            s.find_open = false;
            s.query = TextEdit::new("");
            s.search_index = None;
        }))
}

pub(crate) fn reveal_find(s: &mut State, tx: &mut Tx) {
    s.menu = false;
    s.find_open = true;
    if !s.docs[s.active].mode.preview() {
        s.set_mode(Mode::Split, tx);
    }
    tx.focus("find", true);
}
pub(crate) fn find_step(s: &mut State, tx: &mut Tx, forward: bool) {
    let d = &s.docs[s.active];
    if !d.mode.preview() {
        return;
    }
    let count = markdown::find(&d.edit.text, &s.query.text, Case::Insensitive).len();
    if count == 0 {
        return;
    }
    let index = match (s.search_index, forward) {
        (None, true) => 0,
        (None, false) => count - 1,
        (Some(current), true) => (current % count + 1) % count,
        (Some(current), false) => (current % count + count - 1) % count,
    };
    s.search_index = Some(index);
    tx.scroll_into_view(Markdown::highlight_key(index));
}
