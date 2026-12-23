mod chrome;
pub(crate) mod code_copy;
pub(crate) mod code_fold;
mod controls;
mod conflict;
mod continuous;
mod editor;
mod files;
mod formatting_toolbar;
#[cfg(test)]
mod files_tests;
pub(crate) mod history_view;
pub(crate) mod outline;
#[cfg(any(target_os = "windows", test))]
pub(crate) mod file_associations;
pub(crate) mod panels;
mod path_label;
pub(crate) mod preview;
pub(crate) mod preview_media;
mod preview_style;
pub(crate) mod reading_position;
mod recent;
mod scroll_sync;
pub(crate) mod settings;
mod slash;
pub(crate) mod settings_font_picker;
mod settings_font_sample;
mod settings_layout;
pub(crate) mod settings_route;
#[cfg(test)]
mod settings_tests;
pub(crate) mod tab_drag;
mod tab_picker;
mod tab_window;
mod tab_rename;
mod snapshot_name;
mod theme;
pub(crate) mod typography;
#[cfg(test)]
mod typography_tests;
mod window;

pub(crate) use window::HEIGHT as TITLEBAR_HEIGHT;

use crate::workspace::{Close, Mode, State};
use controls::button;
use rune::{
    Cx, El, HelpLook, col, el, row, text,
    tok::{self, type_},
};
use rune_kit::{Kit, SplitPane};
use theme::Palette;

pub(crate) fn view(s: &State, cx: &mut Cx<State>) -> El {
    cx.help_look(
        HelpLook::system(s.dark)
            .max_width(Some(720.))
            .padding(10., 6.),
    );
    let k = Kit::neutral(s.dark);
    let t = tok::theme(s.dark);
    let p = Palette::new(s.dark);
    if s.settings.is_open() && s.pending_close.is_none() {
        return settings::page(s, cx, &k, &p);
    }
    if s.history.workbench.open() && s.pending_close.is_none() {
        let width=cx.window_size().0;
        let mut overlays=Vec::new();
        let root=col().w_full().h_full().fill(p.reading)
            .child(window::titlebar(s,cx,&p))
            .child(chrome::top_bar(s,&k,&p,&mut overlays))
            .child(row().w_full().h(19.).px(12.).items_center().fill(k.c.layer_01)
                .child(text("Workspace  /  Local history").font(k.ty.small).color(k.c.text_muted)))
            .child(history_view::render(s,&k,width.max(1.)));
        return rune_kit::root(root,overlays);
    }
    let reading_bg = p.reading;
    let divider = p.divider;
    let d = s.active_doc();
    let show_find = s.find_open && d.is_some_and(|d| d.mode.preview() || s.replace_available());
    let hits = if show_find && d.is_some_and(|d| d.large.is_none()) {
        d.map(|d| s.preview_search.hits(d, &s.query.text, s.find_options()))
    } else {
        s.preview_search.clear();
        None
    };
    let count = hits.as_ref().map_or(0, |hits| hits.len());
    let mut overlays = Vec::new();
    let bar = chrome::top_bar(s, &k, &p, &mut overlays).key("workspace-top-bar");
    s.remote_images.borrow_mut().live_document(
        d.map(|d| {
            (
                d.id,
                d.preview_revision,
                d.large.as_ref().map(|r| r.current),
            )
        }),
        |id| s.docs.iter().any(|d| d.id == id),
    );
    s.remote_images.borrow_mut().begin_preview(
        d.filter(|d| d.mode.preview() && preview::windowed(d))
            .map(|d| d.id),
    );
    let width = cx.window_size().0;
    let workspace_visible = s.workspace_visible();
    let show_files = workspace_visible && s.folders.shown;
    let show_outline = outline::shown(s);
    let sidebar_width = if show_files { files::width(width) + 1. } else { 0. };
    let doc_width = (width - sidebar_width).max(1.);
    let mut body = row().key("workspace-panes").w_full().grow(1.).min_h(0.);
    if let Some(d) = d {
        let editor = || editor::pane(s, &k, p.reading);
        let reading = || continuous::pane(s, &k, p.reading)
            .unwrap_or_else(|| preview::pane(s, &k, p.reading, hits.as_deref()));
        let id = d.id;
        let document = match d.mode {
            Mode::Editor => editor(),
            Mode::Preview => reading(),
            Mode::Split => SplitPane::horizontal(d.split, editor(), reading())
                .key(format!("split-{id}"))
                .min_sizes(160., 160.)
                .divider_color(divider)
                .on_change(move |s: &mut State, ratio| {
                    if let Some(d) = s.docs.iter_mut().find(|d| d.id == id) {
                        d.split = ratio;
                    }
                })
                .build(&k)
                .grow(1.)
                .h_full()
                .min_w(0.),
        };
        // The document owns its own Outline. It must not occupy the Files
        // workspace or the title/tab bar; the collapsed control is an overlay
        // in the document margin, rather than a permanently reserved rail.
        let document = if show_outline {
            row().key("document-with-outline").grow(1.).h_full().min_w(0.).min_h(0.)
                .child(outline::pane(s, &p, doc_width))
                .child(el().w(1.).h_full().fill(divider))
                .child(document)
        } else {
            let wrapper=col().key("document-with-outline").grow(1.).h_full().min_w(0.).min_h(0.)
                .child(document);
            // Source has a line-number gutter at this edge. Put its Outline
            // control in the document toolbar rather than cover gutter text.
            if d.editable()&&d.mode.editor(){wrapper}
            else{wrapper.child(outline::toggle_button(s, &p, false).absolute(2., 3.))}
        };
        body = body.child(if d.editable() && d.mode.editor() {
            let band = formatting_toolbar::toolbar(s, &k, &p, doc_width, &mut overlays);
            slash::show(s, cx, &k, &mut overlays);
            col().key("format-document").grow(1.).h_full().min_h(0.).min_w(0.)
                .child(band).child(document)
        } else {
            document
        });
    } else if s.active_id().is_some() {
        body = body.child(
            col()
                .key("unavailable-workspace")
                .grow(1.)
                .h_full()
                .items_center()
                .justify_center()
                .gap(12.)
                .child(text("Unable to open this file").font(type_::LABEL))
                .child(button("retry-sleeping-tab", "Retry", s.dark, |s, _| {
                    s.status.clear();
                    s.hydrate_active();
                })),
        );
    } else {
        body = body.child(
            col()
                .key("empty-workspace")
                .grow(1.)
                .h_full()
                .items_center()
                .justify_center()
                .gap(12.)
                .child(
                    text("No open files")
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                )
                .child(
                    row()
                        .gap(8.)
                        .child(button(
                            "empty-open",
                            "Open…",
                            s.dark,
                            crate::workspace::commands::open_dialog,
                        ))
                        .child(button("empty-new", "New Tab", s.dark, State::new_tab)),
                ),
        );
    }
    s.remote_images.borrow_mut().end();
    // Treat the tabs and document as one surface, rather than drawing a
    // freestanding vertical divider at the edge of the Files sidebar.
    // Clip only the shallow tab bar: the scrolling document keeps its normal
    // native viewport and does not require a whole-window rounded clip.
    let workspace_radius = 12.;
    let bar = if show_files {
        let corners = [workspace_radius - 1., 0., 0., 0.];
        bar.fill(reading_bg).corners(corners).clip_corners(corners)
    } else { bar };
    let mut content = col().key("workspace-content")
        .grow(1.).h_full().min_w(0.).min_h(0.)
        .fill(reading_bg)
        .child(bar)
        .child(el().w_full().h(1.).fill(divider));
    if show_files {
        content = content.corners([workspace_radius, 0., 0., 0.])
            .border_sides([1., 0., 0., 1.], divider).border_layout();
    }
    if d.is_some_and(|d| d.large.is_some()) {
        if !continuous::active(s) {
            content = content.child(panels::large_reader(s));
        }
        if let Some(status) = continuous::status(s) {
            content = content.child(status);
        }
    }
    if show_find {
        content = content.child(panels::find_panel(s, count).key("find-panel"));
    }
    if s.history.naming.is_some() { content=content.child(snapshot_name::panel(s)); }
    if s.tab_rename.is_some() {
        content = content.child(tab_rename::panel(s));
    }
    if let Some(action) = s.pending_close {
        let prompt = match action {
            Close::Tab(_) => "This tab has unsaved changes.",
            Close::Window => "There are tabs with unsaved changes.",
        };
        content = content.child(
            row()
                .key("pending-close")
                .w_full()
                .items_center()
                .px(12.)
                .gap(8.)
                .fill(t.bg)
                .child(text(prompt).font(type_::LABEL).color(t.text))
                .child(button("keep-editing", "Keep editing", s.dark, |s, tx| {
                    s.pending_close = None;
                    tx.cancel_quit();
                }))
                .child(button(
                    "discard",
                    "Discard and close",
                    s.dark,
                    move |s, tx| {
                        s.pending_close = None;
                        match action {
                            Close::Tab(id) => {
                                if let Some(i) = s.docs.iter().position(|d| d.id == id) {
                                    s.discard_tab(i);
                                }
                            }
                            Close::Window => {
                                for i in 0..s.docs.len() {
                                    s.remove_draft_at(i);
                                }
                                tx.quit();
                            }
                        }
                    },
                )),
        );
    }
    content = content.child(body);
    if let Some(conflict) = conflict::banner(s, (width - sidebar_width).max(1.)) {
        content = content.child(conflict);
    }
    let warning = if let Some(hint) = s.tab_drag.boundary_hint() {
        Some(hint)
    } else if let Some(warning) = &s.session_warning {
        Some(warning.as_str())
    } else if !s.status.is_empty() {
        Some(s.status.as_str())
    } else if let Some(note) = d.and_then(|d| d.autosave_note.as_deref()) {
        Some(note)
    } else if d.is_some_and(|d| d.disk_changed && !d.dirty()) {
        Some("Could not reload this file. The last loaded copy is still shown.")
    } else {
        None
    };
    let link_back = s.can_go_back_link();
    let mut status_bar: Option<El> = None;
    // Reading statistics sit at the right end of the status bar. The bar is
    // shown whenever there is a message, a link Back button, or statistics.
    let stats = s.reading_stats_label();
    let stats_item = |label: String| {
        text(label)
            .key("reading-stats")
            .truncate()
            .font(type_::LABEL)
            .color(t.text_secondary)
    };
    if let Some(message) = warning {
        let mut status = row()
            .key("workspace-status")
            .w_full()
            .h(30.)
            .px(12.)
            .gap(8.)
            .items_center()
            .fill(t.bg)
            .child(text(message).truncate().font(type_::LABEL).color(t.text))
            .child(el().grow(1.));
        if let Some(label) = stats {
            status = status.child(stats_item(label));
        }
        let status = if link_back {
            status.child(button("link-back", "← Back", s.dark, |s, tx| {
                s.back_link(tx);
            }))
        } else {
            status
        };
        status_bar = Some(if s.session_warning.as_deref() == Some(message) {
            status
        } else {
            status.child(button("clear-status", "×", s.dark, |s, _| {
                s.status.clear()
            }))
        });
    } else if link_back || stats.is_some() {
        let mut status = row()
            .key("workspace-status")
            .w_full()
            .h(30.)
            .px(12.)
            .gap(8.)
            .items_center()
            .fill(t.bg);
        if link_back {
            status = status
                .child(button("link-back", "← Back", s.dark, |s, tx| {
                    s.back_link(tx);
                }))
                .child(
                    text("Back to the position before the link jump (Alt+Left)")
                        .truncate()
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                );
        }
        status = status.child(el().grow(1.));
        if let Some(label) = stats {
            status = status.child(stats_item(label));
        }
        status_bar = Some(status);
    }
    // The Files pane starts directly below the title bar. Tabs, document actions and
    // the document share one keyed right-hand column, so they expand together when
    // the Files workspace is toggled. No document/tab state is moved into the sidebar.
    let mut shell = row().key("workspace-shell").w_full().grow(1.).min_h(0.);
    if show_files {
        shell = shell.child(col().key("workspace-sidebar").w(files::width(width)).h_full().min_h(0.)
            .child(files::pane(s, &k, &p, &mut overlays)));
    }
    let mut root = col().w_full().h_full().fill(if show_files { p.top } else { reading_bg })
        .child(window::titlebar(s, cx, &p))
        .child(shell.child(content));
    // The status bar floats over the bottom edge of the document column instead
    // of taking layout height, so showing it never resizes the reading viewport
    // (which would move the reading anchor). Documents keep bottom padding.
    if let Some(status) = status_bar {
        let (window_w, window_h) = cx.window_size();
        let left = if show_files { files::width(window_w) } else { 0. };
        root = root.child(
            status
                .absolute(left, (window_h - 30.).max(0.))
                .w((window_w - left).max(1.)),
        );
    }
    let root = root.on_drop_files(|s: &mut State, files, tx| {
        if s.settings.is_open() {
            settings::open_files(s, files, tx);
        } else {
            s.drop_files(files, tx);
        }
    });
    #[cfg(any(target_os = "windows", test))]
    file_associations::dialog(s, &k, &mut overlays);
    let (width, height) = cx.window_size();
    preview_media::overlays(s, &k, [width, height], &mut overlays);
    files::create_dialog(s,&k,&mut overlays);
    files::trash_dialog(s,&k,&mut overlays);
    rune_kit::root(root, overlays)
}
