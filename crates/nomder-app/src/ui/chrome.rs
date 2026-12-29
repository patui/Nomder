use super::{
    panels::reveal_find,
    path_label::display_path,
    recent, tab_drag, tab_picker, tab_window,
    theme::{Palette, build_tok_theme, color, is_neutral_standard, rgb},
};
use crate::workspace::{Mode, State, commands::open_dialog};
use nomder_core::theme::ResolvedTheme;
use rune::{Color, Cursor, El, Icon, TextStyle, Tx, col, el, icon, row, text};
use rune_kit::{Kit, Menu, MenuItem, Placement};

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
static LIVE_ICON: Icon = Icon {name:"nomder-live-edit",view:24.,body:r#"<path d="M4 7h8m-8 5h5m-5 5h3m5-2 6-7 2 2-6 7-3 1z" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round" stroke-linecap="round"/>"#};
static MARKDOWN_ICON: Icon = Icon {
    name: "nomder-md-file",
    view: 24.,
    body: r#"<path d="M2 17V7h2.6l3.1 4 3.1-4h2.6v10h-2.6v-6.1l-3.1 3.8-3.1-3.8V17H2zM18.4 7h1.8v7.2l2.1-2.1 1.2 1.3-4.2 4.1-4.2-4.1 1.2-1.3 2.1 2.1z"/>"#,
};

fn icon_button(
    key: &str,
    label: &str,
    symbol: &'static Icon,
    icon_color: Color,
    active: bool,
    resolved: ResolvedTheme,
    f: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let t = build_tok_theme(resolved.tokens, resolved.dark);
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
            if is_neutral_standard(resolved) {
                if resolved.dark {
                    rgb(67, 69, 75)
                } else {
                    rgb(224, 224, 224)
                }
            } else {
                color(resolved.tokens.surface_pressed)
            }
        } else {
            Color::TRANSPARENT
        })
        .hover(t.hover)
        .press(t.press)
        .child(icon(symbol, if tab_control { 13. } else { 15. }).color(icon_color))
        .on_press(f)
        .press_motion(super::motion::MotionPolicy::current().press.0, super::motion::MotionPolicy::current().press.1)
}

fn more_menu(s: &State, k: &Kit, chrome: Color, overlays: &mut Vec<El>) -> El {
    let owner = s.menu;
    let action = move |id: &str, title: &str, run: fn(&mut State, &mut Tx)| {
        MenuItem::new(title)
            .key(id)
            .on_select_tx(move |s: &mut State, tx| {
                if owner.is_more() && s.menu.select(owner) {
                    run(s, tx);
                }
            })
    };
    let d = s.active_doc();
    let trigger = icon_button(
        "more",
        "More actions",
        &MORE_ICON,
        chrome,
        owner.is_more(),
        s.theme.resolved(),
        move |s, tx| {
            if s.menu.toggle_more(owner) {
                s.tab_context = None;
                super::motion::record_overlay_transition(
                    s,
                    super::motion::TransitionKind::OverlayPopover,
                    tx.clock(),
                );
            }
        },
    );
    let menu = Menu::new("document-actions")
        .trigger(trigger)
        .label("Document actions")
        .placement(Placement::BottomEnd)
        .gutter(5.)
        .min_width(225.)
        .item(action("open", "Open…", open_dialog).shortcut(crate::keymap::menu_label(crate::keymap::Bind::Open)))
        .item(action("settings", "Settings…", super::settings::open).shortcut(crate::keymap::menu_label(crate::keymap::Bind::Settings)))
        .item(action("files-workspace", if s.workspace_visible() && !s.history.workbench.open() {"Hide Files"} else {"Show Files"},
             super::window::toggle_workspace))
        .item(
            action("show-recent", "Recent Files", State::show_recent)
                .shortcut(crate::keymap::menu_label(crate::keymap::Bind::Recent)),
        )
        .item(
            action("quick-open", "Go to File…", |s, tx| s.open_quick_open(tx))
                .shortcut(crate::keymap::menu_label(crate::keymap::Bind::QuickOpen)),
        )
        .item(action("localize-images", "Localize Images", State::localize_images)
            .disabled(d.is_none_or(|doc| !doc.editable() || doc.path.is_none())
                || s.remote_images.borrow().localizing.is_some()))
        .item(action("new", "New Tab", State::new_tab).shortcut(crate::keymap::menu_label(crate::keymap::Bind::NewTab)))
        .item(
            action("save", "Save", |s, tx| s.save(tx, false))
                .disabled(d.is_none_or(|d| !d.dirty()))
                .shortcut(crate::keymap::menu_label(crate::keymap::Bind::Save)),
        )
        .item(
            action("save-as", "Save As…", |s, tx| s.save(tx, true))
                .disabled(d.is_none_or(|d| d.large.is_some()))
                .shortcut(crate::keymap::menu_label(crate::keymap::Bind::SaveAs)),
        );
    let menu = if s.has_unavailable_tabs() {
        menu.item(action(
            "retry-unavailable-tabs",
            "Retry Unavailable Tabs",
            State::retry_unavailable_tabs,
        ))
        .item(action(
            "forget-unavailable-tabs",
            "Forget Unavailable Tabs",
            |s, _| s.forget_unavailable_tabs(),
        ))
    } else {
        menu
    };
    menu.separator()
        .item(
            action("show-find", "Find…", reveal_find)
                .disabled(d.is_none())
                .shortcut(crate::keymap::menu_label(crate::keymap::Bind::Find)),
        )
        .item(
            action("reload", "Reload from Disk", |s, _| {
                s.refresh(true);
            })
            .shortcut(crate::keymap::menu_label(crate::keymap::Bind::Reload))
            .disabled(d.is_none_or(|d| d.path.is_none() || d.dirty())),
        )
        .item(action("exit", "Exit", State::request_exit))
        .open(owner.is_more())
        .modal(false)
        .modal_secondary_repost(cfg!(target_os = "windows"))
        .focus_return("more")
        .on_close(move |s: &mut State| s.menu.dismiss(owner))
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
        s.reveal_tab(id, tx);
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
                    6 => s.begin_tab_rename(id, tx),
                    7 => s.begin_named_snapshot(id, tx),
                    8 => s.open_local_history(id, tx),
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
        .item(action("tab-rename", if s.docs[i].large.is_some() {
            "Rename… (large file is read-only)"
        } else { "Rename…" }, 6).disabled(s.docs[i].large.is_some()))
        .separator()
        .item(action("tab-local-history","Local history…",8)
            .disabled(!s.history.enabled()||s.docs[i].path.is_none()))
        .item(action("tab-create-snapshot","Create snapshot…",7)
            .disabled(!s.history.enabled()||s.docs[i].path.is_none()||s.docs[i].large.is_some()||s.docs[i].has_disk_conflict()))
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

fn short_tab_label(title: &str) -> String {
    // Keep space for the glyph, pin and close buttons in every mounted cell.
    // The tooltip and accessible label retain the full file name/path.
    const MAX_UNITS: usize = 18;
    let mut end = 0;
    let mut units = 0;
    for (offset, ch) in title.char_indices() {
        units += if ch.is_ascii() { 1 } else { 2 };
        if units > MAX_UNITS {
            return format!("{}…", &title[..end]);
        }
        end = offset + ch.len_utf8();
    }
    title.to_owned()
}

fn tab_gap(cells: usize) -> El {
    let width = cells as f32 * tab_window::WIDTH;
    el().size(width, 44.).min_w(width)
}

fn tab_cell(s: &State, p: &Palette, i: usize, virtualized: bool) -> El {
    let d = s.tab_header_at(i);
    let t = super::theme::tok_for(s);
    let chrome = p.chrome;
    let top = p.top;
    let selected = d.selected;
    let neutral_std = is_neutral_standard(p.resolved);
    let file_accent = if neutral_std {
        if selected {
            rgb(53, 112, 238)
        } else {
            rgb(96, 144, 246)
        }
    } else if selected {
        color(p.tokens().accent)
    } else {
        color(p.tokens().accent).alpha(0.78)
    };
    let title = d.title;
    let label = if virtualized {
        short_tab_label(&title)
    } else if title.chars().count() > 29 {
        format!("{}…", title.chars().take(28).collect::<String>())
    } else {
        title.clone()
    };
    let id = d.id;
    let hovered = s.hovered_tab == Some(id);
    let dirty = d.dirty;
    let path = d.path.map(display_path).unwrap_or_default();
    let lifted = s.tab_drag.lifted(id);
    let base = col()
        .key(format!("tab-{id}"))
        .motion(tab_drag::MOTION)
        .offset(s.tab_drag.offset(i), 0.);
    let base = if virtualized {
        base.w(tab_window::WIDTH).min_w(tab_window::WIDTH)
    } else {
        base
    };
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
                s.menu.close("tab_context");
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
                    .press(t.press)
                    .press_motion(super::motion::MotionPolicy::current().press.0, super::motion::MotionPolicy::current().press.1)
                    .child(
                        row()
                            .key(format!("select-{}", d.id))
                            .role("tab")
                            .a11y_selected(selected)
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
                                    .color(if selected && !s.is_dark() && neutral_std {
                                        rgb(10, 10, 10)
                                    } else {
                                        t.text
                                    }),
                            )
                            .click_slop(5.)
                            .on_drag(move |s: &mut State, drag, tx| {
                                tab_drag::gesture(s, id, drag, tx)
                            })
                            .on_press(move |s: &mut State, tx: &mut Tx| {
                                if s.activate_tab(id) {
                                    super::motion::begin_tab_transition(s, tx);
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
                            p.resolved,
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
                            p.resolved,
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
            .child(el().key(format!("tab-indicator-{id}")).w_full().h(4.).radius(3.).token_motion(super::motion::MotionPolicy::current().control).fill(if selected {
                if neutral_std {
                    if s.is_dark() {
                        rgb(94, 110, 143)
                    } else {
                        rgb(164, 170, 186)
                    }
                } else {
                    color(p.tokens().accent)
                }
            } else {
                Color::TRANSPARENT
            })),
        id,
    )
}

pub(super) fn top_bar(s: &State, k: &Kit, p: &Palette, overlays: &mut Vec<El>) -> El {
    let d = s.active_doc();
    let chrome = p.chrome;
    let divider = p.divider;
    let top = p.top;
    let count = s.docs.len();
    let virtualized = tab_window::enabled(count);
    let mut tab_row = row().key("document-tab-row").w_full().h(44.).items_center();
    if virtualized {
        let mut prev = 0;
        for i in tab_drag::mounted(s) {
            if i > prev {
                tab_row = tab_row.child(tab_gap(i - prev));
            }
            tab_row = tab_row.child(tab_cell(s, p, i, true));
            prev = i + 1;
        }
        if prev < count {
            tab_row = tab_row.child(tab_gap(count - prev));
        }
    } else {
        tab_row = tab_row.children((0..count).map(|i| tab_cell(s, p, i, false)));
    }
    // The blank tail is its own hit target, not an ancestor of the tabs.
    tab_row = tab_row.child(
        el().key("empty-tab-strip")
            .grow(1.)
            .min_w(0.)
            .h(44.)
            .on_double_press(State::new_tab),
    );
    let tabs = tab_drag::viewport(
        el().key(tab_drag::SCROLL_KEY)
            .grow(1.)
            .min_w(0.)
            .h(44.)
            .scroll_x()
            .scroll_x_wheel(true)
            .child(tab_row),
    );
    let context_anchor = tab_context_menu(s, k, overlays);
    let mut toolbar = row()
        .h(44.)
        .items_center()
        .gap(4.)
        .px(8.);
    // Hidden ordinary modes leave the switcher; a temporary Live Edit
    // Source escape keeps its own active entry visible (#82).
    if s.mode_available(Mode::Editor) || d.is_some_and(|d| d.mode == Mode::Editor) {
        toolbar = toolbar.child(
                icon_button(
                    "mode-editor",
                    "Editor only",
                    &EDIT_ICON,
                    chrome,
                    d.is_some_and(|d| d.mode == Mode::Editor),
                    p.resolved,
                    |s, tx| s.request_mode(Mode::Editor, tx),
                )
                .disabled(d.is_none_or(|d| d.large.is_some()))
        );
    }
    if s.mode_available(Mode::Live) || d.is_some_and(|d| d.mode == Mode::Live) {
        toolbar = toolbar.child(
                icon_button("mode-live", if d.is_some_and(|v| !v.supports_live()) { "Live Edit (documents up to 256 KiB)" } else { "Live Edit" }, &LIVE_ICON, chrome, d.is_some_and(|v|v.mode==Mode::Live), p.resolved, |s,tx| s.request_mode(Mode::Live,tx))
                    .disabled(d.is_none_or(|v|!v.supports_live()))
        );
    }
    if s.mode_available(Mode::Split) || d.is_some_and(|d| d.mode == Mode::Split) {
        toolbar = toolbar.child(
                icon_button(
                    "mode-split",
                    "Editor and Preview",
                    &SPLIT_ICON,
                    chrome,
                    d.is_some_and(|d| d.mode == Mode::Split),
                    p.resolved,
                    |s, tx| s.request_mode(Mode::Split, tx),
                )
                .disabled(d.is_none_or(|d| d.large.is_some()))
        );
    }
    if s.mode_available(Mode::Preview) || d.is_some_and(|d| d.mode == Mode::Preview) {
        toolbar = toolbar.child(
                icon_button(
                    "mode-preview",
                    "Preview only",
                    &PREVIEW_ICON,
                    chrome,
                    d.is_some_and(|d| d.mode == Mode::Preview),
                    p.resolved,
                    |s, tx| s.request_mode(Mode::Preview, tx),
                )
                .disabled(d.is_none())
        );
    }
    let toolbar = toolbar.child(el().w(1.).h(21.).fill(divider));
    let toolbar = if tab_picker::visible(s) {
        toolbar.child(tab_picker::button(s, k, p, overlays))
    } else {
        toolbar
    };
    let toolbar = toolbar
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
