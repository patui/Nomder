mod chrome;
pub(crate) mod code_copy;
pub(crate) mod code_fold;
mod controls;
mod conflict;
mod continuous;
mod editor;
mod live_edit;
pub(crate) mod live_images;
pub(crate) mod live_math;
pub(crate) mod live_mermaid;
mod live_body_draft;
mod live_tables;
#[cfg(feature = "table-structure-edit")]
mod table_actions;
pub(crate) mod live_rows;
mod files;
mod formatting_toolbar;
#[cfg(test)]
mod files_tests;
pub(crate) mod history_view;
pub(crate) mod motion;
pub(crate) mod outline;
pub(crate) mod quick_open;
pub(crate) mod overlay;
pub(crate) mod narrow;
#[cfg(any(target_os = "windows", test))]
pub(crate) mod file_associations;
pub(crate) mod panels;
mod path_label;
pub(crate) mod preview;
pub(crate) mod preview_media;
mod preview_style;
pub(crate) mod reading_position;
mod recent;
pub(crate) mod scroll_sync;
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
pub(crate) mod theme;
pub(crate) mod typography;
#[cfg(test)]
mod typography_tests;
mod window;

pub(crate) use window::HEIGHT as TITLEBAR_HEIGHT;

use crate::workspace::{Close, Mode, State};
use controls::button;
use rune::{
    Cx, El, col, el, row, text,
    tok::type_,
};
use rune_kit::SplitPane;
use theme::Palette;

pub(crate) fn view(s: &State, cx: &mut Cx<State>) -> El {
    // Follow the OS reduced-motion preference; decoded images reload under the new policy.
    if crate::animated_images::set_reduced_motion(cx.system_reduced_motion()) {
        s.image_handles.borrow_mut().clear();
        s.preview_search.invalidate_surface();
        s.remote_images.borrow_mut().forget_decoded();
        // The reloaded first frames finish decoding in the background. Readiness is
        // tracked as a count, so the replacements can settle on the same count as the
        // handles dropped here and never trigger a repaint; forget the old count so the
        // next poll publishes the reloaded images instead of leaving the alt-text
        // placeholder until unrelated input (#60).
        s.images_ready.set(usize::MAX);
    }
    let reduced_motion = cx.system_reduced_motion();
    let motion = motion::MotionPolicy::for_reduced(reduced_motion);
    let wt = theme::WindowTheme::for_window(s, cx);
    let dark = wt.resolved.dark;
    overlay::configure_help_look(cx, &wt, reduced_motion);
    let k = wt.kit;
    overlay::configure_focus(cx, &k);
    let t = wt.tok;
    let base_palette = wt.palette;
    let frame = theme::material::evaluate(s, cx, wt.resolved);
    let p = base_palette;
    if s.settings.is_open() && s.pending_close.is_none() {
        return motion.apply_root(settings::page(s, cx, &k, &p));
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
        return motion.apply_root(overlay::mount_root(root, overlays));
    }
    let p = frame.palette(base_palette);
    let material_paints = frame.paints();
    let reading_bg = p.reading;
    let divider = p.divider;
    let d = s.active_doc();
    let show_find = panels::find_visible(s);
    let hits = if show_find && d.is_some_and(|d| d.large.is_none()) {
        d.map(|d| s.preview_search.lookup(d, &s.query.text, s.find_options()))
    } else {
        s.preview_search.clear();
        None
    };
    let visible_hits = hits.as_ref().and_then(crate::workspace::FindResult::hits);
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
    // #206: note width for poll/placement flush; classify this frame with hysteresis.
    narrow::note_width(width);
    let workspace_visible = s.workspace_visible();
    let narrow = narrow::is_narrow_at(s, width);
    let show_files = !narrow && workspace_visible && s.folders.shown;
    let show_outline = !narrow && outline::shown(s);
    let outline_expanded = show_outline || narrow::outline_drawer_open(s);
    let sidebar_width = if show_files { files::width(width) + 1. } else { 0. };
    let doc_width = (width - sidebar_width).max(1.);
    let mut body = row().key("workspace-panes").w_full().grow(1.).min_h(0.);
    if let Some(d) = d {
        let editor = || typography::editor_pane(editor::pane(s, &k, p.reading));
        let reading = || continuous::pane(s, &k, p.reading)
            .unwrap_or_else(|| preview::pane(s, &k, p.reading, visible_hits));
        let reading = || typography::preview_pane(reading());
        let id = d.id;
        let document = match d.mode {
            Mode::Live => typography::live_pane(live_edit::pane(s,&k,p.reading,&mut overlays)),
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
                .child(theme::material::surface(s,
                    outline::pane(s, &p, doc_width)
                        .transition(if material_paints { rune::Transition::none() } else { motion.sidebar_transition() })
                        .token_motion(motion.disclosure),
                ))
                .child(el().w(1.).h_full().fill(divider))
                .child(document)
        } else {
            let wrapper=col().key("document-with-outline").grow(1.).h_full().min_w(0.).min_h(0.)
                .child(document);
            // Source has a line-number gutter at this edge. Put its Outline
            // control in the document toolbar rather than cover gutter text.
            if d.editable()&&d.mode.editor(){wrapper}
            else if d.mode == Mode::Preview {
                // #185: only the standalone Preview collapsed toggle moves to
                // the top-right, inset past the 8pt document scrollbar, so it
                // no longer covers the H1 title or the first task checkbox.
                let host = row().absolute(0., 3.).w_full().justify_end().pr(16.);
                wrapper.child(host.child(outline::toggle_button(s, &p, outline_expanded)))
            } else {
                wrapper.child(outline::toggle_button(s, &p, outline_expanded).absolute(2., 3.))
            }
        };
        body = body.child(if d.editable() && d.mode.editor() {
            let band = formatting_toolbar::toolbar(s, &k, &p, doc_width, &mut overlays);
            slash::show(s, cx, &k, &mut overlays);
            col().key("format-document").grow(1.).h_full().min_h(0.).min_w(0.)
                .child(theme::material::surface(s, band)).child(document)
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
                .child(button("retry-sleeping-tab", "Retry", dark, |s, _| {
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
                            dark,
                            crate::workspace::commands::open_dialog,
                        ))
                        .child(button("empty-new", "New Tab", dark, State::new_tab)),
                ),
        );
    }
    formatting_toolbar::detached_live_image_dialog(s,&k,&mut overlays);
    live_body_draft::draft_dialog(s,&k,&mut overlays);
    s.remote_images.borrow_mut().end();
    // Treat the tabs and document as one surface, rather than drawing a
    // freestanding vertical divider at the edge of the Files sidebar.
    // Clip only the shallow tab bar: the scrolling document keeps its normal
    // native viewport and does not require a whole-window rounded clip.
    let workspace_radius = 12.;
    let bar = if show_files {
        let corners = [workspace_radius - 1., 0., 0., 0.];
        bar.fill(if material_paints { p.top } else { reading_bg }).corners(corners).clip_corners(corners)
    } else { bar };
    let bar = theme::material::surface(s, bar);
    let mut content = col().key("workspace-content")
        .grow(1.).h_full().min_w(0.).min_h(0.)
        .fill(if material_paints { rune::Color::TRANSPARENT } else { reading_bg })
        .child(bar)
        .child(el().w_full().h(1.).fill(divider));
    content = theme::material::surface(s, content);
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
        content = content.child(
            panels::find_panel(s, hits.as_ref())
                .key("find-panel")
                .transition(motion.panel_transition())
                .token_motion(motion.overlay),
        );
    }
    if s.history.naming.is_some() {
        content = content.child(
            snapshot_name::panel(s)
                .transition(motion.panel_transition())
                .token_motion(motion.overlay),
        );
    }
    if s.tab_rename.is_some() {
        content = content.child(
            tab_rename::panel(s)
                .transition(motion.panel_transition())
                .token_motion(motion.overlay),
        );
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
                .child(button("keep-editing", "Keep editing", dark, |s, tx| {
                    s.cancel_pending_close(tx);
                }))
                .child(button(
                    "discard",
                    "Discard and close",
                    dark,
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
    if material_paints && d.is_none() { body = body.fill(reading_bg); }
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
    } else if d.is_some_and(|d| d.disk_changed && !d.dirty() && !d.live_guarded()) {
        Some("Could not reload this file. The last loaded copy is still shown.")
    } else {
        None
    };
    let link_back = s.can_go_back_link();
    if let Some(message) = warning {
        let status = row()
            .key("workspace-status")
            .w_full()
            .h(30.)
            .px(12.)
            .items_center()
            .fill(t.bg)
            .child(text(message).font(type_::LABEL).color(t.text))
            .child(el().grow(1.));
        let status = if link_back {
            status.child(button("link-back", "← Back", dark, |s, tx| {
                s.back_link(tx);
            }))
        } else {
            status
        };
        content = content.child(if s.session_warning.as_deref() == Some(message) {
            status
        } else {
            status.child(button("clear-status", "×", dark, |s, _| {
                s.status.clear()
            }))
        });
    } else if link_back {
        content = content.child(
            row()
                .key("workspace-status")
                .w_full()
                .h(30.)
                .px(12.)
                .gap(8.)
                .items_center()
                .fill(t.bg)
                .child(button("link-back", "← Back", dark, |s, tx| {
                    s.back_link(tx);
                }))
                .child(
                    text("Back to the position before the link jump (Alt+Left)")
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                ),
        );
    }
    // The Files pane starts directly below the title bar. Tabs, document actions and
    // the document share one keyed right-hand column, so they expand together when
    // the Files workspace is toggled. No document/tab state is moved into the sidebar.
    let mut shell = row().key("workspace-shell").w_full().grow(1.).min_h(0.);
    if show_files {
        shell = shell.child(
            col().key("workspace-sidebar")
                .w(files::width(width))
                .h_full()
                .min_h(0.)
                .transition(if material_paints { rune::Transition::none() } else { motion.sidebar_transition() })
                .token_motion(motion.disclosure)
                .child(theme::material::surface(s, files::pane(s, &k, &p, &mut overlays))),
        );
    }
    let root = col().w_full().h_full().fill(if show_files { base_palette.top } else { base_palette.reading })
        .child(theme::material::surface(s, window::titlebar(s, cx, &p)))
        .child(shell.child(content));
    let root = theme::material::surface(s, frame.root(root, base_palette.reading));
    let root = typography::root(root).on_drop_files(|s: &mut State, files, tx| {
        if s.settings.is_open() {
            settings::open_files(s, files, tx);
        } else {
            s.drop_files(files, tx);
        }
    });
    let (width, height) = cx.window_size();
    preview_media::overlays(s, &k, [width, height], &mut overlays);
    typography::indicator(s, &k, [width, height], &mut overlays);
    files::create_dialog(s,&k,&mut overlays);
    files::trash_dialog(s,&k,&mut overlays);
    quick_open::render(s, &k, &mut overlays);
    overlay::render_toasts(s, &k, [width, height], &mut overlays);
    // Drawers are overlays over the document; keep them opaque rather than stacking tint.
    narrow::render_drawers(s, &k, &base_palette, [width, height], &mut overlays);
    s.startup_note_first_frame();
    motion.apply_root(overlay::mount_root(root, overlays))
}
