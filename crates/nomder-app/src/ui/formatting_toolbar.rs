//! A native document toolbar. It never owns a document buffer, caret or undo stack.
mod icons;
mod insert;
mod table_grid;
#[cfg(feature = "table-structure-edit")]
mod table;
use super::Palette;
use crate::workspace::{State, formatting::editor_commands::{self as commands, Spec, Glyph, ACTIONS, HEADINGS, CHECKED_TASK, RULE, LINK, IMAGE, TEMPLATES}};
use rune::{Cursor, El, Icon, Key, KeyEvent, Tx, el, icon, row, text, tok};
use rune_kit::{Kit, Menu, MenuItem, Placement};

/// The owner asked to hide the "More ▾" and "Table ▾" toolbar entries for now (#42).
/// Set to `true` to restore both entries; their menus, commands and planners stay implemented.
pub(super) const SHOW_MORE_AND_TABLE_ENTRIES: bool = false;

fn open_menu(s:&mut State,heading:bool){
    s.menu=false;
    let same=s.formatting.menu.is_some()&&s.formatting.heading_menu==heading;
    s.formatting.heading_menu=heading;
    s.formatting.menu=if same{None}else{s.format_target()};
}
fn separator(p:&Palette)->El{el().w(1.).h(19.).fill(p.divider)}

pub(super) fn source_key(s: &mut State, id: u64, ev: &KeyEvent, tx: &mut Tx) -> bool {
    // Observe (never consume) source-editor Undo/Redo shortcuts for diagnostics.
    if ev.is_command('z') && !ev.mods.alt {
        crate::op_log::operation(crate::app_log::Level::Info, if ev.mods.shift { "redo" } else { "undo" },
            &[("trigger", crate::app_log::Value::Code("shortcut")), ("mode", crate::app_log::Value::Code("source"))]);
    } else if ev.is_command('y') && !ev.mods.alt && !cfg!(target_os = "macos") {
        crate::op_log::operation(crate::app_log::Level::Info, "redo",
            &[("trigger", crate::app_log::Value::Code("shortcut")), ("mode", crate::app_log::Value::Code("source"))]);
    }
    if ev.key == Key::Escape && s.table_grid_picker().is_some() {
        s.dismiss_table_grid(crate::workspace::formatting::table_grid::DismissReason::Escape);
        return true;
    }
    if !s.can_format_source() || s.active_id() != Some(id) { return false; }
    if ev.key == Key::Function(6) && !ev.mods.shift && !ev.mods.alt && !ev.mods.ctrl && !ev.mods.cmd {
        let target = if s.formatting.hidden || !SHOW_MORE_AND_TABLE_ENTRIES { "format-visibility" } else { "format-menu-trigger" };
        tx.focus(target, true);
        return true;
    }
    #[cfg(feature = "table-structure-edit")]
    if table::source_key(s, id, ev, tx) { return true; }
    if ev.key == Key::Enter && !ev.mods.shift && !ev.mods.alt && !ev.mods.ctrl && !ev.mods.cmd && !ev.mods.logo
        && s.run_list_enter(id, tx) {
            crate::op_log::enter_key(s, "applied");
            return true;
        } else if ev.key == Key::Enter && !ev.mods.shift && !ev.mods.alt && !ev.mods.ctrl && !ev.mods.cmd && !ev.mods.logo {
            crate::op_log::enter_key(s, "native");
        }
    let Some(spec) = ev.edit_command().and_then(commands::shortcut) else { return false; };
    if s.active_doc().is_some_and(|d| d.editor().is_composing()) { return false; }
    s.run_editor_command_from(id, spec, "shortcut", tx);
    true
}

pub(super) fn toolbar(s: &State, k: &Kit, p: &Palette, width: f32, overlays: &mut Vec<El>) -> El {
    let id = s.active_id().expect("toolbar only for a document");
    let enabled = s.format_target().is_some();
    let scale = k.text_scale().max(1.);
    let usable = width / scale;
    let wide = if cfg!(feature = "table-structure-edit") { 680. } else { 550. };
    let display_count = if usable >= wide { ACTIONS.len() } else if usable >= 330. { 2 } else { 0 };
    let wide_layout=display_count==ACTIONS.len();
    let templates_layout=usable>=if cfg!(feature="table-structure-edit"){840.}else{720.};
    let visible = !s.formatting.hidden;
    let mut body = row().key("markdown-format-toolbar").role("toolbar").label("Markdown formatting")
        .w_full().min_w(0.).min_h(if visible { 37. } else { 30. }).px(8.).gap(3.).items_center()
        .fill(p.top).border_sides([0., 0., 1., 0.], p.divider)
        .on_key(|s: &mut State, ev, tx| {
            if ev.key == Key::Escape || (ev.key == Key::Function(6) && ev.mods.shift) {
                let key=s.active_doc().and_then(|d|d.live.as_ref()).map(|l|l.focus_key()).unwrap_or_else(||"input".into());
                tx.focus(key, true);
                true
            } else { false }
        });
    // The collapsed Source outline affordance stays in the document toolbar,
    // so it never paints above editable source line numbers. It is placed at
    // the toolbar's right end below.
    if visible {
        let direct=|spec:Spec| {
            let cell=spec.cell_inline_action().and_then(|a|s.live_cell_format_target(a));
            command_control(k,spec,enabled||cell.is_some(),id,cell)
        };
        for a in ACTIONS.into_iter().take(if wide_layout{3}else{display_count}){
            body=body.child(direct(a));
        }
        if wide_layout{
            body=body.child(separator(p));
            let heading_target=s.formatting.menu.filter(|t|s.formatting.heading_menu&&Some(*t)==s.format_target());
            let heading_trigger=control(k,"format-heading-trigger","H","Heading",enabled,|s,_|open_menu(s,true))
                .preserve_focus_on_press(true);
            let mut headings=Menu::new("markdown-heading-menu").trigger(heading_trigger).label("Heading")
                .placement(Placement::BottomStart).gutter(4.).min_width(140.).open(heading_target.is_some())
                .on_close(|s:&mut State|{if s.formatting.heading_menu{s.formatting.menu=None;}});
            for spec in HEADINGS{
                headings=headings.item(MenuItem::new(spec.label).key(format!("format-heading-{}",spec.key)).on_select_tx(move |s:&mut State,tx|{
                    if let Some(target)=heading_target{s.run_editor_menu_command(target,spec,tx);}
                }));
            }
            body=body.child(headings.build(k,overlays));
            body=body.child(direct(RULE));
            for a in ACTIONS.into_iter().skip(3).take(4){body=body.child(direct(a));}
            if templates_layout{body=body.child(direct(CHECKED_TASK));}
            body=body.child(separator(p));
            for spec in [LINK,IMAGE]{body=body.child(direct(spec));}
            body=body.child(direct(ACTIONS[7]));
            if templates_layout{
                for (i,spec) in TEMPLATES.into_iter().enumerate(){
                    if i==2{body=body.child(separator(p));}
                    if spec.key=="table"{
                        // The Table button opens the interactive grid picker (#127).
                        let cell=spec.cell_inline_action().and_then(|a|s.live_cell_format_target(a));
                        if cell.is_some(){body=body.child(direct(spec));}
                        else{body=body.child(table_grid::trigger(k,spec,enabled,id,s,overlays));}
                    }else{
                        body=body.child(direct(spec));
                    }
                }
            }
            body=body.child(separator(p));
        }
        // Keep the accessible, keyboard-focusable command menu on all widths.
        // On narrow windows the same menu also contains all hidden actions.
        // Temporarily hidden on request (#42); see SHOW_MORE_AND_TABLE_ENTRIES.
        if SHOW_MORE_AND_TABLE_ENTRIES {
        let trigger=control(k,"format-menu-trigger","More ▾","Formatting commands",enabled,|s,_|open_menu(s,false))
            .preserve_focus_on_press(true);
        let target=s.formatting.menu.filter(|t|!s.formatting.heading_menu&&Some(*t)==s.format_target());
        let mut menu=Menu::new("markdown-format-menu").trigger(trigger).label("Formatting commands")
            .placement(Placement::BottomStart).gutter(4.).min_width(168.).open(target.is_some())
            .on_close(|s:&mut State|{if !s.formatting.heading_menu{s.formatting.menu=None;}});
        for spec in HEADINGS{menu=menu.item(item(target,spec));}
        if display_count<ACTIONS.len(){
            menu=menu.separator();
            for spec in ACTIONS.into_iter().skip(display_count){
                menu=menu.item(item(target,spec));
            }
        }
        menu=menu.separator();
        for spec in [LINK,IMAGE,RULE,CHECKED_TASK].into_iter().chain(TEMPLATES){menu=menu.item(item(target,spec));}
        body=body.child(menu.build(k,overlays));
        }
    }
    #[cfg(feature = "table-structure-edit")]
    {
        // The "Table ▾" entry is temporarily hidden on request (#42).
        if SHOW_MORE_AND_TABLE_ENTRIES && (visible || s.table_menu().is_some()) {
            body = body.child(table::menu(s, k, id, overlays));
        }
        table::confirm(s, k, overlays);
    }
    insert::dialog(s, k, overlays);
    let caption = if visible { "Hide" } else { "Show formatting toolbar" };
    let label = if visible { "Hide formatting toolbar" } else { caption };
    body = body.child(el().grow(1.).min_w(0.));
    // Right-side Outline (#185): the collapsed control sits at the right end of
    // the toolbar in Source, Split, and Live Edit, matching the top-right
    // Preview toggle and the right-side expanded panel. It follows the spacer so
    // the Hide/Show formatting control keeps its place at the far right.
    if !super::outline::shown(s) {
        body=body.child(super::outline::toggle_button(s,p,false));
    }
    body = body.child(
        control(k, "format-visibility", caption, label, true, |s, tx| {
            s.dismiss_source_insert();
            #[cfg(feature = "table-structure-edit")]
            s.dismiss_table_edit();
            s.formatting.hidden = !s.formatting.hidden;
            s.dismiss_table_grid(table_grid_reason());
            s.formatting.menu = None;
            tx.focus("format-visibility", false);
        }),
    );
    if let Some((_, notice)) = s.formatting.notice.filter(|(owner, _)| *owner == id) {
        return rune::col().w_full().shrink_by(0.).child(body).child(
            text(notice).key("format-notice").label(notice).font(k.ty.small)
                .color(k.c.text_muted).truncate().w_full().px(8.),
        );
    }
    body
}

fn item(target: Option<crate::workspace::formatting::Target>, spec: Spec) -> MenuItem {
    MenuItem::new(spec.menu_label).key(format!("format-menu-{}",spec.menu_key)).close_on_select(!spec.menu_keeps_open).on_select_tx(move |s: &mut State, tx| {
        if let Some(target) = target { s.run_editor_menu_command(target, spec, tx); }
    })
}

fn command_control(k:&Kit,spec:Spec,enabled:bool,id:u64,cell:Option<crate::workspace::live_edit::CellFormatTarget>)->El{
    let glyph=match spec.glyph{
        Glyph::Bold=>&icons::BOLD,Glyph::Italic=>&icons::ITALIC,Glyph::Strike=>&icons::STRIKE,Glyph::Code=>&icons::CODE,
        Glyph::Bullet=>&icons::BULLET,Glyph::Number=>&icons::NUMBER,Glyph::Task=>&icons::TASK,Glyph::CheckedTask=>&icons::CHECKED_TASK,
        Glyph::Quote=>&icons::QUOTE,Glyph::Heading=>&icons::HEADING,Glyph::Rule=>&icons::RULE,Glyph::Link=>&icons::LINK,
        Glyph::Image=>&icons::IMAGE,Glyph::CodeBlock=>&icons::CODE_BLOCK,Glyph::Table=>&icons::TABLE,Glyph::Math=>&icons::MATH,Glyph::Mermaid=>&icons::MERMAID,
    };
    control_with_icon(k,format!("format-{}",spec.key),spec.caption,spec.label,enabled,Some(glyph),
        move|s,tx|{if let Some(target)=cell{s.run_cell_editor_command(target,spec,"toolbar",tx)}else{s.run_editor_command(id,spec,tx)}}).preserve_focus_on_press(true)
}

fn control(k: &Kit, key: impl Into<String>, caption: &str, label: &str, enabled: bool,
    press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let glyph: Option<&'static Icon> = match label {
        "Heading"=>Some(&icons::HEADING),
        "Hide formatting toolbar"=>Some(&icons::HIDE),"Show formatting toolbar"=>Some(&icons::SHOW),
        _ => None,
    };
    control_with_icon(k,key,caption,label,enabled,glyph,press)
}

fn control_with_icon(k: &Kit, key: impl Into<String>, caption: &str, label: &str, enabled: bool,
    glyph:Option<&'static Icon>,press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let t = tok::theme(k.dark);
    let ink = if enabled { k.c.text_base } else { k.c.text_muted };
    let mut button = el().key(key.into()).min_w(29.).min_h(29.).px(if glyph.is_some(){5.}else{7.}).py(3.)
        .items_center().justify_center().radius(5.).role("button").label(label)
        .help(label).focusable(enabled).disabled(!enabled)
        .child(match glyph {
            Some(glyph) => icon(glyph, 17.).color(ink).a11y_hidden(),
            None => text(caption).font(k.ty.small).color(ink),
        });
    if enabled {
        button = k.focus_ring(button.cursor(Cursor::Pointer).hover(t.hover).press(t.press)
            .press_on_return().on_press(press), 1., -1.);
    }
    button
}


// An external replacement may make the underlying editor unavailable while
// an existing-image draft is open. Its stale, copyable form stays explicit
// even without a formatting toolbar; deliberate mode/tab changes dismiss it.
pub(super) fn detached_live_image_dialog(s:&State,k:&Kit,overlays:&mut Vec<El>){
    if s.insertion_dialog().is_some()
        &&s.active_doc().is_some_and(|d|!d.editable()||!d.mode.editor()){
        insert::dialog(s,k,overlays);
    }
}

fn table_grid_reason() -> crate::workspace::formatting::table_grid::DismissReason {
    crate::workspace::formatting::table_grid::DismissReason::ModeChange
}
