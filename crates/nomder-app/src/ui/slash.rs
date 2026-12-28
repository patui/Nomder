//! A Rune Kit popup which leaves input, caret and scrolling with CodeEditor.
use crate::workspace::{State, formatting::slash::ENTRIES};
use rune::{Cx, El, text};
use rune_kit::{Kit, Placement, PopupItem, PopupList};

pub(super) fn show(s: &State, cx: &Cx<State>, k: &Kit, overlays: &mut Vec<El>) {
    let Some(menu) = s.slash_menu() else { return };
    let (width, height) = cx.window_size();
    let caret = cx.caret("input").filter(|rect| {
        rect.iter().all(|v| v.is_finite()) && rect[0] >= 0. && rect[0] <= width
            && rect[1] + rect[3] > 0. && rect[1] < height
    });
    let serial = menu.serial;
    let mut list = PopupList::<State>::new("source-slash", "input")
        .open(true)
        .label("Insert Markdown")
        .placement(Placement::BottomStart)
        .gutter(5.)
        .width(226.)
        .max_height(236.)
        .non_blocking_dismiss(true)
        .header(text("Insert Markdown").font(k.ty.body).color(k.c.text_base).px(8.).py(5.))
        .footer(text("↑↓ Select  ·  Enter Insert  ·  Esc Keep /")
            .font(k.ty.small).color(k.c.text_muted).wrap().px(8.).py(5.))
        .items(ENTRIES.iter().filter_map(|entry| crate::keymap::slash_label(entry.key).map(|label| PopupItem::new(entry.key, label))))
        .active(menu.active)
        .on_active_tx(move |s, index, _| s.set_slash_active(serial, index))
        .on_choose(move |s, key, tx| s.pick_slash(serial, key, tx))
        .on_close(move |s| s.close_slash(serial));
    // A newly mounted editor's caret may not be measured for its first
    // frame. Anchor to the native source input until its live caret arrives.
    if let Some(rect) = caret { list = list.anchor_rect(rect); }
    list.build(k, overlays);
}
