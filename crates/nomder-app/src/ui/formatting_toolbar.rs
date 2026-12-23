//! A native document toolbar. It never owns a document buffer, caret or undo stack.
mod icons;
mod insert;
#[cfg(feature = "table-structure-edit")]
mod table;
use super::Palette;
use crate::workspace::State;
use nomder_core::formatting::Action;
use rune::{Cursor, El, Icon, Key, KeyEvent, Tx, el, icon, row, text, tok};
use rune_kit::{Kit, Menu, MenuItem, Placement};

const HEADING: [(&str, &str, Action); 7] = [
    ("paragraph", "Paragraph", Action::Heading(0)),
    ("h1", "Heading 1", Action::Heading(1)),
    ("h2", "Heading 2", Action::Heading(2)),
    ("h3", "Heading 3", Action::Heading(3)),
    ("h4", "Heading 4", Action::Heading(4)),
    ("h5", "Heading 5", Action::Heading(5)),
    ("h6", "Heading 6", Action::Heading(6)),
];
const ACTIONS: [(&str, &str, &str, Action); 8] = [
    ("bold", "B", "Bold", Action::Bold),
    ("italic", "I", "Italic", Action::Italic),
    ("strike", "S", "Strikethrough", Action::Strike),
    ("quote", "Quote", "Quote", Action::Quote),
    ("bullet", "List", "Bulleted list", Action::Bullet),
    ("number", "Number", "Numbered list", Action::Number),
    ("task", "Task", "Task", Action::Task),
    ("code", "Code", "Inline code", Action::Code),
];
fn open_menu(s:&mut State,heading:bool){
    s.menu=false;
    let same=s.formatting.menu.is_some()&&s.formatting.heading_menu==heading;
    s.formatting.heading_menu=heading;
    s.formatting.menu=if same{None}else{s.format_target()};
}
fn separator(p:&Palette)->El{el().w(1.).h(19.).fill(p.divider)}

pub(super) fn source_key(s: &mut State, id: u64, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.can_format_source() || s.active_id() != Some(id) { return false; }
    if ev.key == Key::Function(6) && !ev.mods.shift && !ev.mods.alt && !ev.mods.ctrl && !ev.mods.cmd {
        tx.focus(if s.formatting.hidden { "format-visibility" } else { "format-menu-trigger" }, true);
        return true;
    }
    #[cfg(feature = "table-structure-edit")]
    if table::source_key(s, id, ev, tx) { return true; }
    let action = match ev.edit_command() {
        Some('b') => Action::Bold,
        Some('i') => Action::Italic,
        _ => return false,
    };
    if s.active_doc().is_some_and(|d| d.editor().is_composing()) { return false; }
    s.format_source(id, action, tx);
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
    let templates=[
        ("format-code-block","Insert code block",nomder_core::formatting::insert::BlockTemplate::Code),
        ("format-table","Insert table",nomder_core::formatting::insert::BlockTemplate::Table),
        ("format-math","Insert math block",nomder_core::formatting::insert::BlockTemplate::Math),
        ("format-mermaid","Insert Mermaid diagram",nomder_core::formatting::insert::BlockTemplate::Mermaid),
    ];
    let visible = !s.formatting.hidden;
    let mut body = row().key("markdown-format-toolbar").role("toolbar").label("Markdown formatting")
        .w_full().min_w(0.).min_h(if visible { 37. } else { 30. }).px(8.).gap(3.).items_center()
        .fill(p.top).border_sides([0., 0., 1., 0.], p.divider)
        .on_key(|_: &mut State, ev, tx| {
            if ev.key == Key::Escape || (ev.key == Key::Function(6) && ev.mods.shift) {
                tx.focus("input", true);
                true
            } else { false }
        });
    // The collapsed Source outline affordance stays in the document toolbar,
    // so it never paints above editable source line numbers.
    if !super::outline::shown(s) {
        body=body.child(super::outline::toggle_button(s,p,false));
        if visible{body=body.child(separator(p));}
    }
    if visible {
        let direct=|a:(&str,&str,&str,Action)|{
            let (key,caption,label,action)=a;
            control(k,format!("format-{key}"),caption,label,enabled,
                move |s,tx|s.format_source(id,action,tx)).preserve_focus_on_press(true)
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
            for (key,label,action) in HEADING{
                headings=headings.item(MenuItem::new(label).key(format!("format-heading-{key}")).on_select_tx(move |s:&mut State,tx|{
                    if let Some(target)=heading_target{s.format_from_menu(target,action,tx);}
                }));
            }
            body=body.child(headings.build(k,overlays));
            body=body.child(control(k,"format-rule","Rule","Insert horizontal rule",enabled,|s,tx|{
                if let Some(target)=s.format_target(){s.insert_rule(target,tx);}
            }).preserve_focus_on_press(true));
            for a in ACTIONS.into_iter().skip(3).take(4){body=body.child(direct(a));}
            if templates_layout{body=body.child(direct(("checked-task","Checked task","Checked task",Action::TaskChecked)));}
            body=body.child(separator(p));
            for (key,label,kind) in [
                ("format-link","Insert link",nomder_core::formatting::insert::Kind::Link),
                ("format-image","Insert image",nomder_core::formatting::insert::Kind::Image),
            ]{
                body=body.child(control(k,key,label,label,enabled,move|s,tx|{
                    if let Some(target)=s.format_target(){s.begin_insert(target,kind,tx);}
                }).preserve_focus_on_press(true));
            }
            body=body.child(direct(ACTIONS[7]));
            if templates_layout{
                for (i,(key,label,kind)) in templates.into_iter().enumerate(){
                    if i==2{body=body.child(separator(p));}
                    body=body.child(control(k,key,label,label,enabled,move|s,tx|{if let Some(target)=s.format_target(){s.insert_template(target,kind,tx);}}).preserve_focus_on_press(true));
                }
            }
            body=body.child(separator(p));
        }
        // Keep the accessible, keyboard-focusable command menu on all widths.
        // On narrow windows the same menu also contains all hidden actions.
        let trigger=control(k,"format-menu-trigger","More ▾","Formatting commands",enabled,|s,_|open_menu(s,false))
            .preserve_focus_on_press(true);
        let target=s.formatting.menu.filter(|t|!s.formatting.heading_menu&&Some(*t)==s.format_target());
        let mut menu=Menu::new("markdown-format-menu").trigger(trigger).label("Formatting commands")
            .placement(Placement::BottomStart).gutter(4.).min_width(168.).open(target.is_some())
            .on_close(|s:&mut State|{if !s.formatting.heading_menu{s.formatting.menu=None;}});
        for (key,label,action) in HEADING{menu=menu.item(item(target,key,label,action));}
        if display_count<ACTIONS.len(){
            menu=menu.separator();
            for (key,_,label,action) in ACTIONS.into_iter().skip(display_count){
                menu=menu.item(item(target,key,label,action));
            }
        }
        menu=insert::append(menu.separator(),target)
            .item(item(target,"checked-task","Checked task",Action::TaskChecked));
        for (key,label,kind) in templates{
            menu=menu.item(MenuItem::new(label).key(format!("format-menu-{}",key.trim_start_matches("format-"))).on_select_tx(move|s:&mut State,tx|{
                if let Some(target)=target{s.insert_template(target,kind,tx);}
            }));
        }
        body=body.child(menu.build(k,overlays));
    }
    #[cfg(feature = "table-structure-edit")]
    {
        if visible || s.table_menu().is_some() {
            body = body.child(table::menu(s, k, id, overlays));
        }
        table::confirm(s, k, overlays);
    }
    insert::dialog(s, k, overlays);
    let caption = if visible { "Hide" } else { "Show formatting toolbar" };
    let label = if visible { "Hide formatting toolbar" } else { caption };
    body = body.child(el().grow(1.).min_w(0.)).child(
        control(k, "format-visibility", caption, label, true, |s, tx| {
            s.dismiss_source_insert();
            #[cfg(feature = "table-structure-edit")]
            s.dismiss_table_edit();
            s.formatting.hidden = !s.formatting.hidden;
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

fn item(target: Option<crate::workspace::formatting::Target>, key: &str, label: &str, action: Action) -> MenuItem {
    MenuItem::new(label).key(format!("format-menu-{key}")).on_select_tx(move |s: &mut State, tx| {
        if let Some(target) = target { s.format_from_menu(target, action, tx); }
    })
}

fn control(k: &Kit, key: impl Into<String>, caption: &str, label: &str, enabled: bool,
    press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let t = tok::theme(k.dark);
    let ink = if enabled { k.c.text_base } else { k.c.text_muted };
    let glyph: Option<&'static Icon> = match label {
        "Bold" => Some(&icons::BOLD), "Italic" => Some(&icons::ITALIC),
        "Strikethrough" => Some(&icons::STRIKE), "Inline code" => Some(&icons::CODE),
        "Bulleted list" => Some(&icons::BULLET), "Numbered list" => Some(&icons::NUMBER),
        "Task" => Some(&icons::TASK), "Checked task"=>Some(&icons::CHECKED_TASK),"Quote" => Some(&icons::QUOTE),
        "Insert code block"=>Some(&icons::CODE_BLOCK),"Insert table"=>Some(&icons::TABLE),
        "Insert math block"=>Some(&icons::MATH),"Insert Mermaid diagram"=>Some(&icons::MERMAID),
        "Heading"=>Some(&icons::HEADING),"Insert horizontal rule"=>Some(&icons::RULE),
        "Insert link"=>Some(&icons::LINK),"Insert image"=>Some(&icons::IMAGE),
        "Hide formatting toolbar"=>Some(&icons::HIDE),"Show formatting toolbar"=>Some(&icons::SHOW),
        _ => None,
    };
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
