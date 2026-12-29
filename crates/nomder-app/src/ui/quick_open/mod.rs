//! Quick Open (Go to File) dialog (#201).
//!
//! Entry point is Mod+P / the More-menu command. No existing toolbar button,
//! icon, or control is added or repositioned.

use super::overlay::{DialogSize, dialog};
use super::path_label::display_path;
use crate::workspace::State;
use crate::workspace::modal::ModalCloseReason;
use crate::workspace::search_index::QuickHit;
use rune::{Color, Cursor, El, Key, KeyEvent, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Field, Kit, TextInput};

pub(crate) fn render(s: &State, k: &Kit, overlays: &mut Vec<El>) {
    if !s.search_host().is_open() {
        return;
    }
    let host = s.search_host();
    let hits = host.hits.clone();
    let active = host.active;
    let empty = hits.is_empty();

    let mut list = col().key("quick-open-list").w_full().gap(2.).min_h(0.);
    if empty {
        list = list.child(
            text("No matching files")
                .key("quick-open-empty")
                .font(k.ty.ui)
                .color(k.c.text_muted)
                .w_full(),
        );
    } else {
        for (i, hit) in hits.iter().enumerate().take(32) {
            list = list.child(row_el(k, i, hit, i == active));
        }
    }

    let body = col()
        .gap(10.)
        .w_full()
        .min_h(0.)
        .child(
            Field::new()
                .label("Go to File")
                .control(
                    TextInput::new(&host.query)
                        .width(None)
                        .label("Go to File")
                        .placeholder("Search workspace files…")
                        .on_edit(|s: &mut State| &mut s.search_host_mut().query)
                        .on_change(|s: &mut State, _tx| {
                            let recent = s.recent.paths().to_vec();
                            {
                                let host = s.search_host_mut();
                                host.active = 0;
                                host.refresh_hits(&recent);
                            }
                            s.touch_search_host();
                        })
                        .on_submit(|s: &mut State, tx| {
                            let idx = s.search_host().active;
                            if s.search_host().hits.get(idx).is_some() {
                                s.quick_open_choose(idx, tx);
                            }
                        })
                        .build(k)
                        .key("quick-open-query"),
                )
                .build(k),
        )
        .child(list);

    dialog("quick-open", "Go to File", DialogSize::Tall)
        .body_padded(true)
        .body_scrollable(true)
        .open(true)
        .click_outside(true)
        .focus_return("")
        .on_close_tx(|s: &mut State, tx| {
            s.close_quick_open(ModalCloseReason::CloseButton, tx);
        })
        .child(body)
        .footer(
            row()
                .gap(7.)
                .child(
                    Button::new("Cancel")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Large)
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            s.close_quick_open(ModalCloseReason::CancelButton, tx);
                        })
                        .build(k)
                        .key("quick-open-cancel"),
                )
                .child(
                    Button::new("Open")
                        .variant(ButtonVariant::Submit)
                        .control_size(ControlSize::Large)
                        .disabled(empty)
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            let idx = s.search_host().active;
                            s.quick_open_choose(idx, tx);
                        })
                        .build(k)
                        .key("quick-open-confirm"),
                ),
        )
        .build(k, overlays);
}

fn row_el(k: &Kit, index: usize, hit: &QuickHit, active: bool) -> El {
    let title = hit
        .abs_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| hit.rel_path.clone());
    let detail = display_path(&hit.abs_path);
    let bg = if active {
        k.c.layer_02
    } else {
        Color::TRANSPARENT
    };
    row()
        .key(format!("quick-open-hit-{index}"))
        .w_full()
        .min_w(0.)
        .px(8.)
        .py(6.)
        .gap(8.)
        .items_center()
        .radius(4.)
        .fill(bg)
        .hover(k.c.hover)
        .cursor(Cursor::Pointer)
        .role("option")
        .label(title.clone())
        .focusable(true)
        .on_press(move |s: &mut State, tx: &mut Tx| {
            s.quick_open_choose(index, tx);
        })
        .child(
            col()
                .min_w(0.)
                .grow(1.)
                .child(text(title).font(k.ty.ui_medium).color(k.c.text_base).truncate().w_full())
                .child(text(detail).font(k.ty.small).color(k.c.text_muted).truncate().w_full()),
        )
}

/// Keyboard handling while Quick Open owns the modal layer.
pub(crate) fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.search_host().is_open() {
        return false;
    }
    match ev.key {
        Key::Escape => {
            s.close_quick_open(ModalCloseReason::Escape, tx);
            true
        }
        Key::Down if !ev.mods.shift && !ev.mods.cmd && !ev.mods.alt => {
            let host = s.search_host_mut();
            if !host.hits.is_empty() {
                host.active = (host.active + 1) % host.hits.len();
            }
            s.touch_search_host();
            true
        }
        Key::Up if !ev.mods.shift && !ev.mods.cmd && !ev.mods.alt => {
            let host = s.search_host_mut();
            if !host.hits.is_empty() {
                host.active = if host.active == 0 {
                    host.hits.len() - 1
                } else {
                    host.active - 1
                };
            }
            s.touch_search_host();
            true
        }
        Key::Enter if !ev.mods.shift && !ev.mods.cmd && !ev.mods.alt => {
            let idx = s.search_host().active;
            if s.search_host().hits.get(idx).is_some() {
                s.quick_open_choose(idx, tx);
                true
            } else {
                false
            }
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests;
