//! Native Files sidebar. The tree owns disclosure, selection, keyboard and virtualization.
use super::{Palette, controls::button, settings};
use crate::workspace::State;
use rune::{El, FileDialogOptions, Tx, col, el, icon, row, text};
use rune_kit::{Kit, Tree, TreeItem, glyphs};

pub(super) fn width(window_width: f32) -> f32 {
    (window_width * 0.24).clamp(146., 248.)
}

pub(super) fn pane(s: &State, k: &Kit, p: &Palette) -> El {
    let current = if s.dark { super::theme::rgb(44, 61, 91) } else { super::theme::rgb(223, 234, 255) };
    let tree = Tree::new(
        |s: &State| &s.folders.tree,
        |s: &mut State| &mut s.folders.tree,
        |node| node.title.as_str(),
    )
    .row(|node, row| {
        let glyph = if node.dir {
            if row.expanded == Some(true) { &glyphs::FOLDER_OPEN } else { &glyphs::FOLDER }
        } else { &glyphs::FILE_TEXT };
        TreeItem::new(node.title.clone()).icon(glyph)
    })
    .row_el(move |s, node, _, el| {
        if !node.dir && s.active_doc().and_then(|d| d.path.as_ref()) == Some(&node.path) {
            el.fill(current)
        } else { el }
    })
    .open_on_click(true)
    .on_open(open_file)
    .on_toggle(|s, id, open, tx| { if open { s.folders.expand(id, tx); } })
    .scroll_bar(true)
    .build(s, k)
    .label("Local folder files")
    .w_full().grow(1.).min_h(0.);
    let mut pane = col().key("files-panel").w_full().grow(1.).min_h(0.)
        .gap(4.).px(8.).py(8.).fill(p.sidebar)
        .child(row().h(28.).px(5.).items_center()
            .child(text("Files").font(k.ty.ui_medium).color(k.c.text_base)));
    if s.folders.tree.is_empty() {
        pane = pane.child(col().grow(1.).min_h(0.).px(5.).child(
            text(if s.folders.notice.is_some() { "" } else { "No folder open" })
                .font(k.ty.small).color(k.c.text_muted),
        ));
    } else {
        // No outer ScrollSpec: Rune Tree needs a bounded viewport for its virtual rows.
        pane = pane.child(tree);
    }
    if let Some(notice) = &s.folders.notice {
        pane = pane.child(text(notice.clone()).key("files-notice").font(k.ty.small).color(k.c.text_muted));
    }
    pane.child(el().h(1.).w_full().fill(p.divider))
        .child(row().w_full().items_center().gap(3.)
            .child(icon(&glyphs::FOLDER_OPEN, 14.).color(k.c.icon_muted).a11y_hidden())
            .child(button("files-open-folder", "Open folder…", s.dark, open_folder)
                .label("Open folder").help("Choose a local folder")))
}

fn open_folder(s: &mut State, tx: &mut Tx) {
    if s.file_picker_is_open() || s.pending_close.is_some() { return; }
    s.open_picker_pending = true;
    s.menu = false;
    tx.open_folder(FileDialogOptions { title: "Open Folder".into(), ..Default::default() },
        |s: &mut State, result, tx| {
            s.open_picker_pending = false;
            match result {
                Ok(Some(path)) => s.folders.begin(path, tx),
                Ok(None) => (),
                Err(error) => s.folders.notice = Some(format!("Could not open the folder picker: {error}")),
            }
        });
}

fn open_file(s: &mut State, id: &str, tx: &mut Tx) {
    if s.file_picker_is_open() || s.pending_close.is_some() { return; }
    match s.folders.checked_file(id) {
        Ok(path) => {
            if s.active_doc().and_then(|doc| doc.path.as_ref()) != Some(&path) {
                settings::open_files(s, &[path], tx);
            }
        }
        Err(error) => s.folders.notice = Some(error),
    }
}
