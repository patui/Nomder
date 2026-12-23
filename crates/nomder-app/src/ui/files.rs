//! Native Files sidebar. The tree owns disclosure, selection, keyboard and virtualization.
use super::{Palette, controls::button, settings};
use crate::workspace::State;
use rune::{Cursor, El, FileDialogOptions, Icon, Key, Tx, col, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Dialog, Field, Kit, TextInput, Tree, TreeItem, TreeStyle, glyphs};

// Original, scalable outline glyphs; one monochrome family for the Files tree.
static MARKDOWN: Icon = Icon { name:"nomder-files-markdown",view:16.,body:r#"<rect x="2.7" y="1.9" width="10.6" height="12.2" rx="1.6" fill="none" stroke="currentColor" stroke-width="1.1"/><path d="M5.1 10.6V5.6l2.9 3 2.9-3v5" fill="none" stroke="currentColor" stroke-width="1.1" stroke-linejoin="round"/>"# };
static NEW_NOTE: Icon = Icon { name:"nomder-files-new-note",view:16.,body:r#"<path d="M2.5 13.5V2.5h7l3.5 3.5v2M9.5 2.5v3.7H13M5 10h3M10.5 12h5M13 9.5v5" fill="none" stroke="currentColor" stroke-width="1.15" stroke-linecap="round" stroke-linejoin="round"/>"# };
static NEW_FOLDER: Icon = Icon { name:"nomder-files-new-folder",view:16.,body:r#"<path d="M1.7 12.5V3.2h4.5l1.6 1.6h6.5v3M1.7 12.5h7.1M10.5 12h5M13 9.5v5" fill="none" stroke="currentColor" stroke-width="1.15" stroke-linecap="round" stroke-linejoin="round"/>"# };

fn create_button(s:&State,k:&Kit,key:&str,label:&str,glyph:&'static Icon,directory:bool)->El {
    let allowed=s.folders.can_create() && !s.file_picker_is_open() && s.pending_close.is_none();
    row().key(key).role("button").label(label).help(label).w(25.).h(25.).items_center().justify_center().radius(4.)
        .focusable(allowed).disabled(!allowed).press_on_return().cursor(Cursor::Pointer)
        .hover(k.c.hover).press(rune::tok::theme(s.dark).press)
        .child(icon(glyph,15.).color(k.c.icon_muted).a11y_hidden())
        .on_press(move|s:&mut State,tx:&mut Tx|s.folders.begin_create(directory,tx))
}
pub(super) fn width(window_width: f32) -> f32 {
    (window_width * 0.24).clamp(146., 248.)
}

pub(super) fn pane(s: &State, k: &Kit, p: &Palette) -> El {
    let current = if s.dark { super::theme::rgb(44, 61, 91) } else { super::theme::rgb(223, 234, 255) };
    let mut style = TreeStyle::from_kit(k).gap(4.).radius(4.).label(k.ty.ui,k.c.text_base,k.c.text_base);
    style.row_height = 24.;
    style.indent = 10.;
    style.padding = 5.;
    style.guides = false;
    style.selected = current;
    let tree = Tree::new(
        |s: &State| &s.folders.tree,
        |s: &mut State| &mut s.folders.tree,
        |node| node.title.as_str(),
    )
    .style(style)
    .row(|node, row| {
        let glyph = if node.dir {
            if row.expanded == Some(true) { &glyphs::FOLDER_OPEN } else { &glyphs::FOLDER }
        } else if node.path.extension().and_then(|ext|ext.to_str()).is_some_and(|ext|!ext.eq_ignore_ascii_case("txt")) { &MARKDOWN } else { &glyphs::FILE_TEXT };
        TreeItem::new(node.title.clone()).icon(glyph)
    })
    .row_el(move |s, node, _, el| {
        if s.folders.tree.cursor().is_none() && !node.dir && s.active_doc().and_then(|d| d.path.as_ref()) == Some(&node.path) {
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
        .child(row().h(32.).px(5.).items_center()
            .child(text("Files").font(k.ty.ui_medium).color(k.c.text_base).grow(1.))
            .child(create_button(s,k,"files-new-markdown","New Markdown file",&NEW_NOTE,false))
            .child(create_button(s,k,"files-new-folder","New folder",&NEW_FOLDER,true)));
    let frame = col().key("files-tree-frame").w_full().grow(1.).min_h(0.).radius(6.).border(1., k.c.border_base);
    if s.folders.tree.is_empty() {
        pane = pane.child(frame.px(5.).py(5.).child(
            text(if s.folders.notice.is_some() { "" } else { "No folder open" })
                .font(k.ty.small).color(k.c.text_muted),
        ));
    } else {
        // No outer ScrollSpec: Rune Tree needs a bounded viewport for its virtual rows.
        pane = pane.child(frame.child(tree));
    }
    if let Some(notice) = &s.folders.notice {
        pane = pane.child(text(notice.clone()).key("files-notice").font(k.ty.small).color(k.c.text_muted).w_full().wrap());
    }
    pane.child(el().h(1.).w_full().fill(p.divider))
        .child(row().w_full().items_center().gap(3.)
            .child(icon(&glyphs::FOLDER_OPEN, 14.).color(k.c.icon_muted).a11y_hidden())
            .child(button("files-open-folder", "Open folder…", s.dark, open_folder)
                .label("Open folder").help("Choose a local folder")))
}

fn open_folder(s: &mut State, tx: &mut Tx) {
    if s.file_picker_is_open() || s.pending_close.is_some() || s.folders.create_dialog_open() { return; }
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
    if s.file_picker_is_open() || s.pending_close.is_some() || s.folders.create_dialog_open() { return; }
    match s.folders.checked_file(id) {
        Ok(path) => {
            if s.active_doc().and_then(|doc| doc.path.as_ref()) != Some(&path) {
                settings::open_files(s, &[path], tx);
                // Navigation from a visible folder stays visible even if the target
                // document defaults to the other reading/editing mode.
                s.set_workspace_visible(true);
            }
        }
        Err(error) => s.folders.notice = Some(error),
    }
}

pub(super) fn create_dialog(s:&State,k:&Kit,overlays:&mut Vec<El>) {
    let Some(form)=s.folders.create_form.as_ref().filter(|f|!f.cancelled)else{return};
    let title=if form.directory{"New folder"}else{"New Markdown file"};
    let hint=if form.directory{"Folder name"}else{"Filename (defaults to .md)"};
    let mut body=col().gap(8.).w_full()
        .child(text(format!("Create in {}",form.parent_label)).font(k.ty.small).color(k.c.text_muted).w_full().wrap());
    if form.preparing(){body=body.child(text("Checking the selected folder…").font(k.ty.ui).color(k.c.text_muted));}
    else{
        body=body.child(Field::new().label(hint).control(TextInput::new(&form.name).width(None).label(hint)
            .disabled(form.writing||!form.ready())
            .on_edit(|s:&mut State|&mut s.folders.create_form.as_mut().expect("active create form").name)
            .on_key_preview(|s:&mut State,ev,tx|if ev.key==Key::Enter{s.folders.submit_create(tx);true}else{false})
            .build(k).key("files-create-name")).build(k));
    }
    if let Some(error)=&form.error{body=body.child(text(error.clone()).key("files-create-error").font(k.ty.small).color(k.c.danger.fg).w_full().wrap());}
    Dialog::new("files-create",title).width(400.).fit().body_padded(true).open(true).click_outside(false)
        .focus_return("files-new-markdown").on_close_tx(|s:&mut State,_:&mut Tx|s.folders.cancel_create())
        .child(body).footer(row().gap(6.)
            .child(Button::new("Cancel").variant(ButtonVariant::Outline).control_size(ControlSize::Large).disabled(form.writing)
                .on_press(|s:&mut State,_:&mut Tx|s.folders.cancel_create()).build(k).key("files-create-cancel"))
            .child(Button::new("Create").variant(ButtonVariant::Submit).control_size(ControlSize::Large).disabled(!form.ready())
                .on_press(|s:&mut State,tx:&mut Tx|s.folders.submit_create(tx)).build(k).key("files-create-submit")))
        .build(k,overlays);
}
