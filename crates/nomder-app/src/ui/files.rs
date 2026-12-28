//! Native Files sidebar. The tree owns disclosure, selection, keyboard and virtualization.
use super::{Palette, controls::button, settings};
use crate::workspace::State;
use rune::{Cursor, El, FileDialogOptions, Icon, Key, Tx, col, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Field, Kit, Menu, MenuItem, Placement, TextInput, Tree, TreeItem, TreeStyle, glyphs};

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

static MORE: Icon = Icon{name:"nomder-files-more",view:16.,body:r#"<path d="M8 2.5h.01M8 8h.01M8 13.5h.01" stroke="currentColor" stroke-width="2" stroke-linecap="round"/>"#};

fn folder_menu(s:&State,k:&Kit,overlays:&mut Vec<El>)->El{
    let trigger=row().key("files-more").role("button").label("Workspace folders").help("Workspace folders")
        .w(25.).h(25.).items_center().justify_center().radius(4.).cursor(Cursor::Pointer).focusable(true).press_on_return()
        .hover(k.c.hover).press(rune::tok::theme(s.dark).press).child(icon(&MORE,15.).color(k.c.icon_muted))
        .on_press(|s:&mut State|s.folders.menu_open=!s.folders.menu_open);
    let target=s.folders.selected_root();
    let label=target.as_ref().and_then(|id|s.folders.tree.get(id)).map(|node|format!("Remove {} from workspace",node.title)).unwrap_or_else(||"Remove folder from workspace".into());
    Menu::new("files-workspace-actions").trigger(trigger).placement(Placement::BottomStart).min_width(220.)
        .item(MenuItem::new("Add folder…").key("workspace-add-folder").on_select_tx(|s:&mut State,tx|{s.folders.menu_open=false;open_folder(s,tx);}))
        .item(MenuItem::new("Import…").key("files-import").a11y_label("Import Markdown")
            .help("Copy selected files into the chosen folder without moving or overwriting originals")
            .disabled(!s.folders.can_create() || s.file_picker_is_open() || s.pending_close.is_some())
            .on_select_tx(|s:&mut State,tx|{s.folders.menu_open=false;s.folders.begin_import(tx);}))
        .item(MenuItem::new(label).key("workspace-remove-root").disabled(target.is_none()||!s.folders.can_remove_root())
            .on_select_tx(move|s:&mut State,_|{s.folders.menu_open=false;if let Some(id)=&target{if s.folders.remove_root(id){s.persist_folder_workspace();}} }))
        .open(s.folders.menu_open).on_close(|s:&mut State|s.folders.menu_open=false).build(k,overlays)
}

pub(super) fn pane(s: &State, k: &Kit, p: &Palette,overlays:&mut Vec<El>) -> El {
    let current = if s.dark { super::theme::rgb(52, 54, 57) } else { super::theme::rgb(233, 234, 235) };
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
    .on_select(|s,_,_|s.folders.user_selected())
    .on_menu(|s,id,point,_|{
        if s.file_picker_is_open()||s.pending_close.is_some()||s.folders.create_dialog_open()||s.folders.trash.is_some(){return}
        s.folders.tree.select(id);s.folders.user_selected();
        s.folders.menu_open=false;s.folders.context=Some((id.to_owned(),point));
    })
    .on_toggle(|s, id, open, tx| { if open { s.folders.expand(id, tx); } else { s.folders.collapsed(id); } })
    .scroll_bar(true)
    .build(s, k)
    .label("Local folder files")
    .w_full().grow(1.).min_h(0.);
    let mut pane = col().key("files-panel").w_full().grow(1.).min_h(0.)
        .gap(4.).px(8.).py(8.).fill(p.sidebar)
        .child(row().h(32.).px(5.).items_center()
            .child(text("Files").font(k.ty.ui_medium).color(k.c.text_base).grow(1.))
            .child(create_button(s,k,"files-new-markdown","New Markdown file",&NEW_NOTE,false))
            .child(create_button(s,k,"files-new-folder","New folder",&NEW_FOLDER,true))
            .child(folder_menu(s,k,overlays)));
    // Keep the virtual tree bounded, but do not draw a nested card around it.
    let frame = col().key("files-tree-frame").w_full().grow(1.).min_h(0.);
    if s.folders.tree.is_empty() {
        // Empty-state call to action while no workspace folder is added yet.
        pane = pane.child(frame.px(5.).py(5.).gap(6.).items_start()
            .child(text(if s.folders.notice.is_some() { "" } else { "No folder open" })
                .font(k.ty.small).color(k.c.text_muted))
            .child(text(if s.folders.notice.is_some() { "" } else { "Add a folder to get started." })
                .key("files-empty-hint").font(k.ty.small).color(k.c.text_muted).w_full().wrap())
            // Import needs a destination folder, so it is offered in the header menu once a folder exists.
            .child(row().items_center().gap(3.)
                .child(icon(&glyphs::FOLDER_OPEN, 14.).color(k.c.icon_muted).a11y_hidden())
                .child(button("files-open-folder", "Add folder…", s.dark, open_folder)
                    .label("Add folder").help("Add a local project folder without moving files"))));
    } else {
        // No outer ScrollSpec: Rune Tree needs a bounded viewport for its virtual rows.
        pane = pane.child(frame.child(tree));
    }
    if let Some(notice) = &s.folders.notice {
        pane = pane.child(text(notice.clone()).key("files-notice").font(k.ty.small).color(k.c.text_muted).w_full().wrap());
    }
    if let Some(error)=&s.folders.persistence_error {
        pane=pane.child(text(error.clone()).key("files-persistence-error").font(k.ty.small).color(k.c.text_base).w_full().wrap());
    }
    if let Some(message)=&s.folders.action_notice {
        pane=pane.child(row().key("files-action-result").w_full().items_center().gap(3.)
            .child(text(message.clone()).key("files-action-message").font(k.ty.small).color(k.c.text_muted).grow(1.).wrap())
            .child(button("files-action-dismiss","×",s.dark,|s,_|s.folders.action_notice=None)));
    }
    if let Some(menu)=context_menu(s,k,overlays){pane=pane.child(menu);}
    // No bottom footer: Add folder and Import live in the Files header menu, and the
    // tree extends to the bottom of the sidebar.
    pane
}

#[derive(Clone,Copy)]
enum Action{Open,Rename,NewNote,NewFolder,Import,CopyPath,Reveal,RemoveRoot,Trash}
fn matches_trash(path:&std::path::Path, directory:bool, candidate:&std::path::Path)->bool{
    if directory { candidate.starts_with(path) } else { candidate==path }
}
fn trash_has_unsaved_or_conflict(s:&State,id:&str)->bool{
    let Some(node)=s.folders.tree.get(id)else{return true};
    s.docs.iter().any(|d|d.path.as_ref().is_some_and(|p|matches_trash(&node.path,node.dir,p))
        && (d.dirty()||d.disk_changed||d.live_guarded()))
}
fn can_trash(s:&State,id:&str)->bool{
    let Some(node)=s.folders.tree.get(id)else{return false};
    !s.folders.is_root(id)&&!s.folders.trash_running&&!s.folders.create_dialog_open()&&
        !s.folders.root_is_nested_under(&node.path)&&!trash_has_unsaved_or_conflict(s,id)
}
fn context_menu(s:&State,k:&Kit,overlays:&mut Vec<El>)->Option<El>{
    let (id,point)=s.folders.context.as_ref()?;
    let node=s.folders.tree.get(id)?;
    let directory=node.dir;let root=s.folders.is_root(id);let allowed=s.folders.can_create();
    let action=|key:&str,title:&str,action:Action|{
        let id=id.clone();
        MenuItem::new(title).key(key).on_select_tx(move|s:&mut State,tx|{
            s.folders.context=None;perform_action(s,&id,action,tx);
        })
    };
    let mut menu=rune_kit::context_menu("files-row-actions",el().size(0.,0.),Some(*point))
        .label("File and folder actions").min_width(205.);
    if directory{
        menu=menu.item(action("files-context-new-markdown","New Markdown…",Action::NewNote).disabled(!allowed))
            .item(action("files-context-new-folder","New Folder…",Action::NewFolder).disabled(!allowed))
            .item(action("files-context-import","Import…",Action::Import).disabled(!allowed));
    }else{
        menu=menu.item(action("files-context-open","Open",Action::Open))
            .item(action("files-context-rename","Rename…",Action::Rename));
    }
    menu=menu.separator().item(action("files-context-copy-path","Copy Path",Action::CopyPath))
        .item(action("files-context-reveal","Show in File Manager",Action::Reveal));
    if root{
        menu=menu.separator().item(action("files-context-remove-root","Remove from Workspace",Action::RemoveRoot).disabled(!s.folders.can_remove_root()));
    }else{
        let enabled=can_trash(s,id);
        menu=menu.separator().item(action("files-context-trash",if enabled{"Move to Trash…"}else if trash_has_unsaved_or_conflict(s,id){"Move to Trash… (unsaved changes or conflict)"}else{"Move to Trash… (item in use)"},Action::Trash).disabled(!enabled));
    }
    Some(menu.on_close(|s:&mut State|s.folders.context=None).build(k,overlays))
}
fn perform_action(s:&mut State,id:&str,action:Action,tx:&mut Tx){
    if s.file_picker_is_open()||s.pending_close.is_some()||s.folders.create_dialog_open()||s.folders.trash.is_some(){return}
    if !s.folders.tree.contains(id){return}
    s.folders.tree.select(id);s.folders.user_selected();
    match action{
        Action::Open=>open_file(s,id,tx),
        Action::NewNote=>s.folders.begin_create(false,tx),
        Action::NewFolder=>s.folders.begin_create(true,tx),
        Action::Import=>s.folders.begin_import(tx),
        Action::RemoveRoot=>{if s.folders.remove_root(id){s.persist_folder_workspace();}},
        Action::CopyPath|Action::Reveal=>match s.folders.checked_node(id){
            Ok((path,_))=>if matches!(action,Action::CopyPath){tx.copy(path.to_string_lossy().into_owned());}else if let Err(e)=tx.reveal_path(&path){s.folders.action_notice=Some(e.to_string());},
            Err(error)=>s.folders.action_notice=Some(error),
        },
        Action::Rename=>match s.folders.checked_file(id){
            Ok(path)=>{
                // Reuse the application path/history/conflict transaction even for
                // a previously unopened Markdown file. No alternate disk writer.
                if !s.docs.iter().any(|d|d.path.as_deref()==Some(path.as_path())){
                    settings::open_files(s,&[path.clone()],tx);s.set_workspace_visible(true);
                }
                if let Some(tab)=s.docs.iter().find(|d|d.path.as_deref()==Some(path.as_path())).map(|d|d.id){s.begin_tab_rename(tab,tx);}
            }
            Err(e)=>s.folders.action_notice=Some(e),
        },
        Action::Trash=>{
            if !can_trash(s,id){s.folders.action_notice=Some("Save unsaved changes or resolve file conflicts first; remove nested project roots from the workspace.".into());return}
            if let Err(e)=s.folders.prepare_trash(id){s.folders.action_notice=Some(e);}
        }
    }
}

pub(super) fn trash_dialog(s:&State,k:&Kit,overlays:&mut Vec<El>){
    if s.folders.trash_running {
        super::overlay::dialog("files-trash-progress","Moving to Trash…",super::overlay::DialogSize::Compact).open(true)
            .click_outside(false).close_button(false).close_disabled(true).on_close(|_:&mut State|{})
            .child(text("Waiting for the system Trash to finish.").font(k.ty.ui).w_full().wrap())
            .build(k,overlays);
        return;
    }
    let Some(prompt)=s.folders.trash.as_ref()else{return};
    let explanation=if prompt.directory{"This folder and its contents will be moved to the system Trash."}else{"This file will be moved to the system Trash."};
    let count=s.docs.iter().filter(|d|d.path.as_ref().is_some_and(|p|matches_trash(&prompt.path,prompt.directory,p))).count();
    let closure=if count==0{String::new()}else{format!("{count} open tab{} will close only after the move succeeds.",if count==1{""}else{"s"})};
    super::overlay::dialog("files-trash-confirm","Move to Trash?",super::overlay::DialogSize::Small).body_padded(true).open(true).click_outside(false)
        .focus_return("workspace-files-tree").on_close_tx(|s:&mut State,_|s.folders.trash=None)
        .child(col().gap(8.).child(text(explanation).font(k.ty.ui).color(k.c.text_base).w_full().wrap())
            .child(text(prompt.path.display().to_string()).font(k.ty.small).color(k.c.text_muted).w_full().wrap())
            .child(text(closure).font(k.ty.small).color(k.c.text_base).w_full().wrap()))
        .footer(row().gap(7.)
            .child(Button::new("Cancel").variant(ButtonVariant::Outline).control_size(ControlSize::Large)
                .on_press(|s:&mut State|s.folders.trash=None).build(k).key("files-trash-cancel"))
            .child(Button::new("Move to Trash").variant(ButtonVariant::Submit).control_size(ControlSize::Large)
                .on_press(confirm_trash).build(k).key("files-trash-apply")))
        .build(k,overlays);
}
fn confirm_trash(s:&mut State,tx:&mut Tx){
    if !s.folders.trash_node().is_some_and(|id|can_trash(s,id)){
        s.folders.trash=None;s.folders.action_notice=Some("Save or resolve changes in affected tabs before moving to Trash.".into());return
    }
    let directory=s.folders.trash.as_ref().is_some_and(|p|p.directory);
    let (root,path)=match s.folders.verified_trash(){Ok(result)=>result,Err(e)=>{s.folders.action_notice=Some(e);return}};
    let affected=s.docs.iter().filter_map(|d|d.path.as_ref().filter(|p|matches_trash(&path,directory,p))
        .map(|p|(d.id,p.clone()))).collect::<Vec<_>>();
    s.dismiss_source_insert();s.dismiss_slash();s.dismiss_table_grid(crate::workspace::formatting::table_grid::DismissReason::ModeChange);
    s.folders.trash_running=true;
    let destination=path.clone();
    if let Err(e)=tx.trash_paths([path],move|s:&mut State,result,tx|{
        let success=result.is_ok();
        s.folders.finish_trash(&root,&destination,result.map_err(|e|e.to_string()),tx);
        tx.cancel_quit();
        if success{
            let kept=s.close_trashed_clean_tabs(&affected);
            if kept { s.folders.action_notice=Some("Moved to Trash; unsaved edits were kept as an open conflict.".into()); }
            s.reveal_active_tab(tx);
        }
    }){
        s.folders.trash_running=false;s.folders.action_notice=Some(e.to_string());
    }
}

fn open_folder(s: &mut State, tx: &mut Tx) {
    if s.file_picker_is_open() || s.pending_close.is_some() || s.folders.create_dialog_open() { return; }
    let request = s.issue_open_picker(crate::workspace::picker_receipt::PickerKind::AddFolder);
    s.menu.close("files");
    tx.open_folder(FileDialogOptions { title: "Add Workspace Folder".into(), ..Default::default() },
        move |s: &mut State, result, tx| {
            use crate::workspace::picker_receipt::{PickerKind, PickerReceipt};
            if s.consume_open_picker(PickerKind::AddFolder, request) != PickerReceipt::Accepted {
                return;
            }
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

fn open_import_picker(s:&mut State,tx:&mut Tx){
    let Some(form)=s.folders.create_form.as_ref().filter(|f|f.import&&f.ready())else{return};
    if s.file_picker_is_open(){return}
    let title=format!("Copy Markdown files into {}",form.parent_label);
    let request=s.issue_open_picker(crate::workspace::picker_receipt::PickerKind::ImportFiles);
    tx.open_files(FileDialogOptions{title,filters:vec![("Markdown and text".into(),nomder_core::files::MARKDOWN_EXTENSIONS.into_iter().map(str::to_owned).collect())],..Default::default()},
        move |s:&mut State,result,tx|{
            use crate::workspace::picker_receipt::{PickerKind, PickerReceipt};
            if s.consume_open_picker(PickerKind::ImportFiles, request)!=PickerReceipt::Accepted {return}
            match result{
                Ok(Some(paths))=>s.folders.submit_import(paths,tx),
                Ok(None)=>{},
                Err(e)=>if let Some(form)=s.folders.create_form.as_mut(){form.error=Some(format!("Could not open file picker: {e}"));},
            }
        });
}

fn import_dialog(s:&State,k:&Kit,overlays:&mut Vec<El>){
    let Some(form)=s.folders.create_form.as_ref()else{return};
    let mut body=col().gap(10.).w_full().child(text(format!("Copy into {}",form.parent_label)).font(k.ty.ui_medium).color(k.c.text_base))
        .child(text("Original files stay where they are. Existing filenames are never overwritten.").font(k.ty.small).color(k.c.text_muted).w_full().wrap());
    if form.preparing(){body=body.child(text("Checking the selected folder…").font(k.ty.ui).color(k.c.text_muted));}
    if form.writing{body=body.child(text("Importing Markdown files…").font(k.ty.ui).color(k.c.text_muted));}
    if let Some(error)=&form.error{body=body.child(text(error.clone()).key("files-import-error").font(k.ty.small).color(k.c.danger.fg).w_full().wrap());}
    super::overlay::dialog("files-import-dialog","Import Markdown",super::overlay::DialogSize::Small).body_padded(true).open(true).click_outside(false).focus_return("files-more")
        .on_close_tx(|s:&mut State,_|s.folders.cancel_create()).child(body).footer(row().gap(6.)
            .child(Button::new("Cancel").variant(ButtonVariant::Outline).control_size(ControlSize::Large).disabled(form.writing||s.file_picker_is_open())
                .on_press(|s:&mut State|s.folders.cancel_create()).build(k).key("files-import-cancel"))
            .child(Button::new("Choose files…").variant(ButtonVariant::Submit).control_size(ControlSize::Large).disabled(!form.ready()||s.file_picker_is_open())
                .on_press(open_import_picker).build(k).key("files-import-choose")))
        .build(k,overlays);
}

pub(super) fn create_dialog(s:&State,k:&Kit,overlays:&mut Vec<El>) {
    let Some(form)=s.folders.create_form.as_ref().filter(|f|!f.cancelled)else{return};
    if form.import{import_dialog(s,k,overlays);return}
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
    super::overlay::dialog("files-create",title,super::overlay::DialogSize::Small).body_padded(true).open(true).click_outside(false)
        .focus_return("files-new-markdown").on_close_tx(|s:&mut State,_:&mut Tx|s.folders.cancel_create())
        .child(body).footer(row().gap(6.)
            .child(Button::new("Cancel").variant(ButtonVariant::Outline).control_size(ControlSize::Large).disabled(form.writing)
                .on_press(|s:&mut State,_:&mut Tx|s.folders.cancel_create()).build(k).key("files-create-cancel"))
            .child(Button::new("Create").variant(ButtonVariant::Submit).control_size(ControlSize::Large).disabled(!form.ready())
                .on_press(|s:&mut State,tx:&mut Tx|s.folders.submit_create(tx)).build(k).key("files-create-submit")))
        .build(k,overlays);
}
