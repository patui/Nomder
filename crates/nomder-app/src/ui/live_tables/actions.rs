//! Table-local native menu; no global formatting-toolbar entry is resurrected.
use super::*;
use crate::{
    ui::table_actions::{ALIGN, COLUMNS, ROWS},
    workspace::{
        live_edit::{LiveTableMenu, TableActionAnchor},
        table_edit::Command,
    },
};
use rune::el;
use rune_kit::{Menu, MenuItem, Placement};

fn entries(mut menu: Menu, s: &State, choice: &LiveTableMenu) -> Menu {
    let serial = choice.serial;
    let context = choice.context_label();
    menu = menu
        .label(format!("Table actions: {context}"))
        .min_width(206.)
        .group_label(context)
        .modal_secondary_repost(false)
        .modal_wheel_outside(true)
        .on_close_tx(move |s: &mut State, tx| s.close_live_table_actions(serial, tx));
    for (i, group) in [&ROWS[..], &COLUMNS[..], &ALIGN[..]]
        .into_iter()
        .enumerate()
    {
        if i != 0 {
            menu = menu.separator();
        }
        for &(key, label, command) in group {
            let enabled = choice.action(s, command).is_some();
            let caption = if matches!(command, Command::DeleteRow) {
                "Delete row…"
            } else {
                label
            };
            menu = menu.item(
                MenuItem::new(caption)
                    .key(format!("live-{key}"))
                    .aria_disabled(!enabled)
                    .danger(matches!(
                        command,
                        Command::DeleteColumn | Command::DeleteRow
                    ))
                    .close_on_select(false)
                    .on_select_tx(move |s: &mut State, tx| {
                        if enabled {
                            s.live_table_command(serial, command, tx);
                        }
                    }),
            );
        }
    }
    menu
}

pub(in crate::ui) fn trigger(
    s: &State,
    k: &Kit,
    target: InputTarget,
    overlays: &mut Vec<El>,
) -> Option<El> {
    let d = s.active_doc()?;
    let address = d.live.as_ref()?.cell.as_ref()?.lens.address;
    let hit = CellHitTarget::bind(d, target, address)?;
    let button = super::super::controls::button(
        "live-table-actions",
        "Table actions…",
        s.is_dark(),
        move |s, tx| s.open_live_table_actions(hit, TableActionAnchor::Footer, tx),
    )
    .label("Table actions (Shift+F10)")
    .preserve_focus_on_press(true)
    .disabled(!s.live_table_actions_available(hit))
    .py(2.)
    .px(6.);
    Some(
        if let Some(menu) = s
            .live_table_menu()
            .filter(|m| m.anchor == TableActionAnchor::Footer)
        {
            entries(
                Menu::new("live-table-menu")
                    .trigger(button)
                    .placement(Placement::TopStart)
                    .gutter(4.)
                    .open(true),
                s,
                menu,
            )
            .build(k, overlays)
        } else {
            button
        },
    )
}

pub(in crate::ui) fn context(s: &State, k: &Kit, overlays: &mut Vec<El>) -> El {
    let Some(m) = s.live_table_menu() else {
        return el().size(0., 0.);
    };
    let TableActionAnchor::Pointer(p) = m.anchor else {
        return el().size(0., 0.);
    };
    entries(
        rune_kit::context_menu("live-table-menu", el().size(0., 0.), Some(p)),
        s,
        m,
    )
    .build(k, overlays)
}

pub(in crate::ui) fn confirm(s: &State, k: &Kit, overlays: &mut Vec<El>) {
    let Some(c) = s.live_table_confirmation() else {
        return;
    };
    let serial = c.serial();
    let note = format!(
        "{}: remove this {}? {} cells contain text. You can undo this.",
        c.context_label(),
        c.label,
        c.nonempty
    );
    let cancel = super::super::controls::button(
        "live-table-delete-cancel",
        "Cancel",
        s.is_dark(),
        move |s, tx| s.finish_live_table_delete(serial, false, tx),
    );
    let remove = super::super::controls::button(
        "live-table-delete-confirm",
        format!("Delete {}", c.label),
        s.is_dark(),
        move |s, tx| s.finish_live_table_delete(serial, true, tx),
    );
    crate::ui::overlay::dialog(
        "live-table-delete-dialog",
        format!("Delete table {}?", c.label),
        crate::ui::overlay::DialogSize::Compact,
    )
    .body_padded(true)
    .body_scrollable(true)
    .open(true)
    // Don't give a static focus-return key to another tab. The validated
    // ticket restores the actual mounted owner on Cancel.
    .on_close_tx(move |s: &mut State, tx| s.finish_live_table_delete(serial, false, tx))
    .child(text(note).font(k.ty.body).color(k.c.text_base))
    .footer(row().gap(6.).child(cancel).child(remove))
    .build(k, overlays);
}
