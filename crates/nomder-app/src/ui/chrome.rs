use super::{
    panels::reveal_find,
    path_label::display_path,
    recent, tab_drag,
    theme::{Palette, rgb},
};
use crate::workspace::{Mode, State, commands::open_dialog};
use rune::{Color, Cursor, El, Icon, TextStyle, Tx, col, el, icon, row, text, tok};
use rune_kit::{Kit, Menu, MenuEntry, MenuItem, Placement};

static EDIT_ICON: Icon = Icon {
    name: "nomder-edit",
    view: 24.,
    body: r#"<path d="M4 4h16M4 8h16M4 12h16M4 16h16M4 20h16" fill="none" stroke="currentColor" stroke-width="1.6"/>"#,
};
static SPLIT_ICON: Icon = Icon {
    name: "nomder-split",
    view: 24.,
    body: r#"<path d="M2 4h8M2 8h8M2 12h8M2 16h8M2 20h8" stroke="currentColor" stroke-width="1.6"/><rect x="13.5" y="3.2" width="9" height="17.6" rx="2" fill="none" stroke="currentColor" stroke-width="1.6"/>"#,
};
static PREVIEW_ICON: Icon = Icon {
    name: "nomder-preview",
    view: 24.,
    body: r#"<rect x="3.2" y="3.2" width="17.6" height="17.6" rx="2.6" fill="none" stroke="currentColor" stroke-width="1.6"/><path d="m4 15 4-4 10 9" fill="none" stroke="currentColor" stroke-width="1.6"/><circle cx="15.5" cy="8.5" r="2" fill="none" stroke="currentColor" stroke-width="1.4"/>"#,
};
static MORE_ICON: Icon = Icon {
    name: "nomder-more",
    view: 24.,
    body: r#"<path d="M12 3.5h.01M12 12h.01M12 20.5h.01" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round"/>"#,
};
static CLOSE_ICON: Icon = Icon {
    name: "nomder-close",
    view: 24.,
    body: r#"<path d="m6 6 12 12M18 6 6 18" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/>"#,
};
static DIRTY_ICON: Icon = Icon {
    name: "nomder-tab-unsaved",
    view: 24.,
    body: r#"<circle cx="12" cy="12" r="5"/>"#,
};
// An outline pushpin tilts until fixed; the solid pushpin then points down.
static PIN_ICON: Icon = Icon {
    name: "nomder-tab-pin",
    view: 24.,
    body: r#"<path d="M8 4h8v2l-2 1.5v4l3 2.5v2H7v-2l3-2.5v-4L8 6zM12 16v4" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round" transform="rotate(32 12 12)"/>"#,
};
static PINNED_ICON: Icon = Icon {
    name: "nomder-tab-pinned",
    view: 24.,
    body: r#"<path d="M8 3.5h8a1 1 0 0 1 1 1v1.3c0 .35-.17.68-.46.89l-1.7 1.2v3.3l2.63 2.18c.34.28.53.7.53 1.14v.99a1 1 0 0 1-1 1H7a1 1 0 0 1-1-1v-.99c0-.44.2-.86.53-1.14l2.63-2.18v-3.3l-1.7-1.2A1.1 1.1 0 0 1 7 5.8V4.5a1 1 0 0 1 1-1Z"/><path d="M12 16v4" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/>"#,
};
static MARKDOWN_ICON: Icon = Icon {
    name: "nomder-md-file",
    view: 24.,
    body: r#"<path d="M2 17V7h2.6l3.1 4 3.1-4h2.6v10h-2.6v-6.1l-3.1 3.8-3.1-3.8V17H2zM18.4 7h1.8v7.2l2.1-2.1 1.2 1.3-4.2 4.1-4.2-4.1 1.2-1.3 2.1 2.1z"/>"#,
};

fn icon_button(
    key: &str,
    label: &str,
    symbol: &'static Icon,
    color: Color,
    active: bool,
    dark: bool,
    f: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let t = tok::theme(dark);
    let tab_control = key.starts_with("close-") || key.starts_with("pin-");
    row()
        .key(key)
        .role("button")
        .label(label)
        .help(label)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .w(if tab_control { 20. } else { 23. })
        .h(23.)
        .items_center()
        .justify_center()
        .radius(5.)
        .fill(if active {
            if dark {
                rgb(67, 69, 75)
            } else {
                rgb(224, 224, 224)
            }
        } else {
            Color::TRANSPARENT
        })
        .hover(t.hover)
        .press(t.press)
        .child(icon(symbol, if tab_control { 13. } else { 15. }).color(color))
        .on_press(f)
}

fn more_menu(s: &State, k: &Kit, chrome: Color, overlays: &mut Vec<El>) -> El {
    use nomder_core::preview_style::Style;

    fn choose(s: &mut State, style: Style) {
        if let Err(error) = s.preview_style.choose(style) {
            s.status = format!("Could not save preview style: {error}");
        }
    }

    fn action(id: &str, title: &str, f: impl Fn(&mut State, &mut Tx) + 'static) -> MenuItem {
        MenuItem::new(title)
            .key(id)
            .on_select_tx(move |s: &mut State, tx| {
                s.menu = false;
                f(s, tx);
            })
    }
    let d = s.active_doc();
    let modifier = if cfg!(target_os = "macos") {
        "⌘"
    } else {
        "Ctrl+"
    };
    let trigger = icon_button(
        "more",
        "More actions",
        &MORE_ICON,
        chrome,
        s.menu,
        s.dark,
        |s, _| {
            s.tab_context = None;
            s.remote_images.borrow_mut().menu = false;
            s.preview_style_menu = false;
            s.copy_menu = false;
            s.menu = !s.menu;
        },
    );
    let menu = Menu::new("document-actions")
        .trigger(trigger)
        .label("Document actions")
        .placement(Placement::BottomEnd)
        .gutter(5.)
        .min_width(225.)
        .item(action("open", "Open…", open_dialog).shortcut(format!("{modifier}O")))
        .item(
            action("show-recent", "Recent Files", State::show_recent)
                .shortcut(format!("{modifier}E")),
        )
        .item(action("new", "New Tab", State::new_tab).shortcut(format!("{modifier}N")))
        .item(
            action("save", "Save", |s, tx| s.save(tx, false))
                .disabled(d.is_none_or(|d| !d.dirty()))
                .shortcut(format!("{modifier}S")),
        )
        .item(
            action("save-as", "Save As…", |s, tx| s.save(tx, true))
                .disabled(d.is_none_or(|d| d.large.is_some()))
                .shortcut(format!("{modifier}Shift+S")),
        )
        .item(
            action("export-pdf", "Export PDF…", |s, tx| s.export_pdf(tx))
                .disabled(d.is_none() || d.is_some_and(|d| d.large.is_some())),
        )
        .item(
            action("print-pdf", "Print…", |s, tx| s.print_pdf(tx))
                .disabled(d.is_none() || d.is_some_and(|d| d.large.is_some())),
        )
        .separator()
        .item(
            action("show-find", "Find…", reveal_find)
                .disabled(d.is_none())
                .shortcut(format!("{modifier}F")),
        )
        .item(
            MenuItem::new("Copy")
                .key("copy-menu")
                .disabled(d.is_none())
                .submenu(
                    vec![
                        MenuEntry::item(action("copy-markdown", "Markdown Source", |s, tx| {
                            if let Some(d) = s.active_doc() {
                                tx.copy(d.preview_source().to_owned());
                            }
                        })),
                        MenuEntry::item(action("copy-rich", "Rich Text", |s, tx| {
                            if let Some(d) = s.active_doc() {
                                let source = d.preview_source().to_owned();
                                let html = nomder_core::html::from_markdown(&source);
                                tx.copy_rich(rune::ClipboardContent::new(source).with_html(html));
                            }
                        })),
                    ],
                    s.copy_menu,
                )
                .on_submenu(|s: &mut State, open| s.copy_menu = open),
        )
        .item(
            action("outline", "Show Outline", |s, tx| {
                s.outline = !s.outline;
                if s.outline && s.active_doc().is_some_and(|d| !d.mode.preview()) {
                    s.set_mode(Mode::Split, tx);
                }
            })
            .disabled(d.is_none_or(|d| d.literal_page()))
            .checked(s.outline),
        )
        .item(
            action("reload", "Reload from Disk", |s, _| {
                s.refresh(true);
            })
            .shortcut(format!("{modifier}R"))
            .disabled(d.is_none_or(|d| d.path.is_none() || d.dirty())),
        )
        .item(action(
            "theme",
            if s.dark {
                "Switch to Light Theme"
            } else {
                "Switch to Dark Theme"
            },
            |s, _| s.dark = !s.dark,
        ));
    #[cfg(any(target_os = "windows", test))]
    let menu = menu.separator().item(action(
        "file-associations",
        "File Associations…",
        super::file_associations::open,
    ));
    let image_settings = MenuItem::new("Remote Images")
        .key("image-settings")
        .submenu(
            vec![
                MenuEntry::item(
                    action("image-cache", "Cache on Disk", |s, _| {
                        s.remote_images.borrow_mut().setting(0)
                    })
                    .checked(s.remote_images.borrow().enabled(false)),
                ),
                MenuEntry::item(
                    action("image-offline", "Offline (Cache Only)", |s, _| {
                        s.remote_images.borrow_mut().setting(1)
                    })
                    .checked(s.remote_images.borrow().enabled(true)),
                ),
                MenuEntry::item(action("image-purge", "Clear Cached Images", |s, _| {
                    s.remote_images.borrow_mut().setting(2)
                })),
            ],
            s.remote_images.borrow().menu,
        )
        .on_submenu(|s: &mut State, open| s.remote_images.borrow_mut().menu = open);
    let preview_style = MenuItem::new("Preview Style")
        .key("preview-style")
        .submenu(
            vec![
                MenuEntry::item(
                    action("preview-style-nomder", "Nomder", |s, _| {
                        choose(s, Style::Nomder);
                    })
                    .checked(s.preview_style.selected() == Style::Nomder),
                ),
                MenuEntry::item(
                    action("preview-style-github", "GitHub", |s, _| {
                        choose(s, Style::GitHub);
                    })
                    .checked(s.preview_style.selected() == Style::GitHub),
                ),
            ],
            s.preview_style_menu,
        )
        .on_submenu(|s: &mut State, open| s.preview_style_menu = open);
    menu.item(image_settings)
        .item(preview_style)
        .item(action(
            "open-diagnostics",
            "Open Diagnostics Folder…",
            |s, tx| {
                if crate::diagnostics::folder().is_none_or(|dir| tx.open_path(dir).is_err()) {
                    s.status = "Diagnostics folder unavailable.".into();
                }
            },
        ))
        .item(action("exit", "Exit Nomder", State::request_exit))
        .open(s.menu)
        .on_close(|s: &mut State| s.menu = false)
        .build(k, overlays)
}

fn toggle_pin(s: &mut State, id: u64, tx: &mut Tx) {
    let Some(pinned) = s.docs.iter().find(|d| d.id == id).map(|d| d.pinned) else {
        return;
    };
    if s.set_tab_pinned(id, !pinned) {
        tab_drag::TabDrag::clear_boundary_status(s);
        s.tab_drag.cancel();
        s.persist_session();
        tx.scroll_into_view(format!("tab-{id}"));
    }
}

fn tab_context_menu(s: &State, k: &Kit, overlays: &mut Vec<El>) -> El {
    let Some((id, point)) = s.tab_context else {
        return el().size(0., 0.);
    };
    let Some(i) = s.docs.iter().position(|d| d.id == id) else {
        return el().size(0., 0.);
    };
    let action = |key: &str, title: &str, kind: u8| {
        MenuItem::new(title)
            .key(key)
            .on_select_tx(move |s: &mut State, tx| {
                s.tab_context = None;
                let Some(i) = s.docs.iter().position(|d| d.id == id) else {
                    return;
                };
                match kind {
                    0 => s.request_close(i),
                    1 => s.close_group(i, false),
                    2 => s.close_group(i, true),
                    5 => toggle_pin(s, id, tx),
                    3 => {
                        if let Some(path) = &s.docs[i].path {
                            tx.copy(path.to_string_lossy().into_owned());
                        }
                    }
                    4 => {
                        if let Some(path) = &s.docs[i].path {
                            if let Err(e) = tx.reveal_path(path) {
                                s.status = e.to_string();
                            }
                        }
                    }
                    _ => {}
                }
            })
    };
    rune_kit::context_menu("tab-actions", el().size(0., 0.), Some(point))
        .label("Tab actions")
        .min_width(210.)
        .item(action(
            "tab-pin",
            if s.docs[i].pinned {
                "Unpin Tab"
            } else {
                "Pin Tab"
            },
            5,
        ))
        .separator()
        .item(action("tab-close", "Close Tab", 0))
        .item(
            action("tab-close-others", "Close Other Tabs", 1)
                .disabled(!s.can_close_group(i, false)),
        )
        .item(
            action("tab-close-right", "Close Tabs to the Right", 2)
                .disabled(!s.can_close_group(i, true)),
        )
        .separator()
        .item(action("tab-copy-path", "Copy File Path", 3).disabled(s.docs[i].path.is_none()))
        .item(action("tab-reveal", "Show in File Manager", 4).disabled(s.docs[i].path.is_none()))
        .on_close(|s: &mut State| s.tab_context = None)
        .build(k, overlays)
}

pub(super) fn top_bar(s: &State, k: &Kit, p: &Palette, overlays: &mut Vec<El>) -> El {
    let t = tok::theme(s.dark);
    let d = s.active_doc();
    let chrome = p.chrome;
    let divider = p.divider;
    let top = p.top;
    let tabs = tab_drag::viewport(
        el().key(tab_drag::SCROLL_KEY)
            .grow(1.)
            .min_w(0.)
            .h(44.)
            .scroll_x()
            .scroll_x_wheel(true)
            .child(
                row()
                    .key("document-tab-row")
                    .w_full()
                    .h(44.)
                    .items_center()
                    .children(s.docs.iter().enumerate().map(|(i, d)| {
                        let selected = s.active == i;
                        let file_accent = if selected {
                            rgb(53, 112, 238)
                        } else {
                            rgb(96, 144, 246)
                        };
                        let title = d.title();
                        let label = if title.chars().count() > 29 {
                            format!("{}…", title.chars().take(28).collect::<String>())
                        } else {
                            title.clone()
                        };
                        let id = d.id;
                        let hovered = s.hovered_tab == Some(id);
                        let dirty = d.dirty();
                        let path = d.path.as_deref().map(display_path).unwrap_or_default();
                        let lifted = s.tab_drag.lifted(id);
                        let base = col()
                            .key(format!("tab-{id}"))
                            .motion(tab_drag::MOTION)
                            .offset(s.tab_drag.offset(i), 0.);
                        let base = if lifted {
                            base.raise().fill(top).offset_motion(rune::Anim::INSTANT)
                        } else {
                            base.help(path)
                        };
                        tab_drag::measure(
                            base.help_delay(0.55)
                                .on_hover_change(move |s: &mut State, inside, tx| {
                                    if inside && s.hovered_tab != Some(id) {
                                        s.hovered_tab = Some(id);
                                    } else if !inside && s.hovered_tab == Some(id) {
                                        s.hovered_tab = None;
                                    } else {
                                        tx.live_only();
                                    }
                                })
                                .on_secondary_press(move |s: &mut State, p, _| {
                                    s.menu = false;
                                    s.tab_context = Some((id, p));
                                })
                                .on_middle_press(move |s: &mut State| {
                                    if let Some(i) = s.docs.iter().position(|d| d.id == id) {
                                        s.request_close(i);
                                    }
                                })
                                .h(44.)
                                .child(
                                    row()
                                        .key(format!("tab-face-{id}"))
                                        .w_full()
                                        .h(40.)
                                        .pt(5.)
                                        .items_center()
                                        .px(11.)
                                        .gap(4.)
                                        .radius(6.)
                                        .hover(t.hover)
                                        .child(
                                            row()
                                                .key(format!("select-{}", d.id))
                                                .role("tab")
                                                .label(title)
                                                .description_static(if d.pinned {
                                                    "Pinned tab"
                                                } else {
                                                    ""
                                                })
                                                .focusable(true)
                                                .h(28.)
                                                .items_center()
                                                .gap(5.)
                                                .cursor(Cursor::Pointer)
                                                .child(icon(&MARKDOWN_ICON, 17.).color(file_accent))
                                                .child(
                                                    text(label)
                                                        .font(TextStyle::new(13.0, 400.))
                                                        .color(if selected && !s.dark {
                                                            rgb(10, 10, 10)
                                                        } else {
                                                            t.text
                                                        }),
                                                )
                                                .click_slop(5.)
                                                .on_drag(move |s: &mut State, drag, tx| {
                                                    tab_drag::gesture(s, id, drag, tx)
                                                })
                                                .on_press(move |s: &mut State| {
                                                    if let Some(i) =
                                                        s.docs.iter().position(|d| d.id == id)
                                                    {
                                                        s.active = i;
                                                        s.search_index = None;
                                                        s.status.clear();
                                                    }
                                                }),
                                        )
                                        .child(if d.pinned || selected || hovered {
                                            icon_button(
                                                &format!("pin-{id}"),
                                                if d.pinned { "Unpin tab" } else { "Pin tab" },
                                                if d.pinned { &PINNED_ICON } else { &PIN_ICON },
                                                if d.pinned { file_accent } else { chrome },
                                                false,
                                                s.dark,
                                                move |s, tx| toggle_pin(s, id, tx),
                                            )
                                            .help("")
                                        } else {
                                            el().size(20., 23.)
                                        })
                                        .child(if dirty || selected || hovered {
                                            icon_button(
                                                &format!("close-{id}"),
                                                if dirty {
                                                    "Close tab (unsaved changes)"
                                                } else {
                                                    "Close tab"
                                                },
                                                if dirty && !hovered {
                                                    &DIRTY_ICON
                                                } else {
                                                    &CLOSE_ICON
                                                },
                                                chrome,
                                                false,
                                                s.dark,
                                                move |s, _| {
                                                    if let Some(i) =
                                                        s.docs.iter().position(|d| d.id == id)
                                                    {
                                                        s.request_close(i);
                                                    }
                                                },
                                            )
                                            // The whole tab supplies the file-path tooltip, including here.
                                            .help("")
                                        } else {
                                            el().size(20., 23.)
                                        }),
                                )
                                .child(el().w_full().h(4.).radius(3.).fill(if selected {
                                    if s.dark {
                                        rgb(94, 110, 143)
                                    } else {
                                        rgb(164, 170, 186)
                                    }
                                } else {
                                    Color::TRANSPARENT
                                })),
                            id,
                        )
                    }))
                    // The blank tail is its own hit target, not an ancestor of the tabs.
                    .child(
                        el().key("empty-tab-strip")
                            .grow(1.)
                            .min_w(0.)
                            .h(44.)
                            .on_double_press(State::new_tab),
                    ),
            ),
    );
    let context_anchor = tab_context_menu(s, k, overlays);
    let toolbar = row()
        .h(44.)
        .items_center()
        .gap(4.)
        .px(8.)
        .child(
            icon_button(
                "mode-editor",
                "Editor only",
                &EDIT_ICON,
                chrome,
                d.is_some_and(|d| d.mode == Mode::Editor),
                s.dark,
                |s, tx| s.set_mode(Mode::Editor, tx),
            )
            .disabled(d.is_none_or(|d| d.large.is_some())),
        )
        .child(
            icon_button(
                "mode-split",
                "Editor and Preview",
                &SPLIT_ICON,
                chrome,
                d.is_some_and(|d| d.mode == Mode::Split),
                s.dark,
                |s, tx| s.set_mode(Mode::Split, tx),
            )
            .disabled(d.is_none_or(|d| d.large.is_some())),
        )
        .child(
            icon_button(
                "mode-preview",
                "Preview only",
                &PREVIEW_ICON,
                chrome,
                d.is_some_and(|d| d.mode == Mode::Preview),
                s.dark,
                |s, tx| s.set_mode(Mode::Preview, tx),
            )
            .disabled(d.is_none()),
        )
        .child(el().w(1.).h(21.).fill(divider))
        .child(more_menu(s, k, chrome, overlays))
        .child(recent::popup(s, k, overlays));
    let bar = row()
        .w_full()
        .h(44.)
        .items_center()
        .fill(top)
        .child(tabs)
        .child(context_anchor)
        .child(toolbar);

    bar
}
