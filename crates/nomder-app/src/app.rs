use crate::{
    ui::{
        panels::{SEARCHING_DISK, find_step, reveal_find},
        view,
    },
    workspace::{State, commands::open_dialog},
};
use nomder_core::{
    files::markdown_path,
    window_geometry::{Bounds, DEFAULT_SIZE, MIN_SIZE, Store},
};
use rune::{App, AppSpec, CloseResponse, QuitResponse, TextEdit, Titlebar, Tx};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

fn setup(s: &mut State, wake: rune::Waker) {
    crate::keymap::validate();
    crate::cjk_font::preload();
    s.remote_images.borrow_mut().init_user(wake.clone());
    s.math.set_waker(wake.clone());
    s.preview_search.set_waker(wake.clone());
    s.folders.set_waker(wake.clone());
    if s.continuous_preview {
        s.continuous_wake = Some(wake.clone());
    }
    s.startup_on_setup(wake.clone());
    crate::ui::theme::material::setup(s, wake.clone());
    s.images = Some(std::rc::Rc::new(rune::ImageCache::new(wake)));
}
fn poll(s: &mut State, _: f64, tx: &mut Tx) -> bool {
    let now = Instant::now();
    // #203: gate non-urgent maintenance on QuietStamp / coarse second clock.
    // Never delays autosave, recovery, file watching, #176 deferred startup, or input.
    let plan = s.begin_poll_cadence(now);
    let mut changed = s.poll_startup(tx);
    changed |= crate::ui::theme::material::poll(s, tx);
    crate::startup::gpu_policy::sync_native_color_scheme(s, tx);
    changed |= crate::ui::narrow::flush_noted_width(s);
    changed |= crate::cjk_font::register(tx);
    let math_changed = s.math.changed();
    changed |= math_changed;
    if let Some(d) = s.active_doc_mut() {
        changed |= d.sync_live();
        // Existing local Rune math completion changes a line widget's geometry.
        // Publish the new native rows atomically before using hit tickets.
        if math_changed && let Some(l) = d.live.as_mut() && !l.view.math_objects.is_empty() {
            l.rows.invalidate();
            tx.instant();
        }
    }
    // Large-index and find workers stay on the urgent path (#179 residency).
    changed |= s.poll_large_indexes(tx);
    if s.continuous_preview {
        changed |= crate::workspace::continuous_viewport::poll(s, tx);
    }
    // Recovery / live-reload must not wait for the quiet interval.
    changed |= s.poll_reload_restore(tx);
    // Reading restoration and interactive navigation retain their original cadence.
    changed |= s.restore_session_reading(tx);
    if s.continuous_preview {
        s.restore_continuous_position(tx);
    }
    let mut match_ready = None;
    let mut cancelled_find = false;
    let active = s.active_id();
    let scan_docs = plan.run_maintenance || plan.stamp.find_open || plan.stamp.find_worker || plan.stamp.large_worker;
    if scan_docs {
        for d in &mut s.docs {
            let Some(r) = &mut d.large else { continue };
            if r.find.as_ref().is_some_and(|f| Some(d.id) != active || !s.find_open || f.query != s.query.text) {
                r.find = None;
                cancelled_find = true;
            }
            changed |= r.clear_inactive_continuous_find_cursor(s.find_open.then_some(s.query.text.as_str()));
            if r.hit.as_ref().is_some_and(|(q, _)| !s.find_open || q != &s.query.text) {
                r.hit = None;
                changed = true;
            }
            if Some(d.id) == active && std::mem::take(&mut r.reveal_hit) && r.hit.is_some() {
                tx.scroll_center_in_instant(format!("scroll-{}", d.id), format!("disk-hit-{}", d.id));
            }
            if Some(d.id) == active && r.find.is_some() {
                if let Some(result) = r.poll_find() {
                    let find = r.find.take().expect("completed Find has a request");
                    match_ready = Some((d.id, find.query.clone(), result));
                    changed = true;
                } else {
                    tx.wake_after(Duration::from_millis(30));
                }
            }
        }
        if cancelled_find && match_ready.is_none() && s.status == SEARCHING_DISK
            && s.active_doc().and_then(|d| d.large.as_ref()).is_none_or(|r| r.find.is_none())
        {
            s.status.clear();
            changed = true;
        }
        if let Some((doc_id, query, result)) = match_ready
            && s.find_open && s.query.text == query
            && s.active_doc().is_some_and(|d| d.id == doc_id)
        {
            match result {
                Ok(Some((page, pos))) => {
                    if !s.queue_continuous_find(page, pos, &query, tx) {
                        s.show_disk_find_page(page, pos, query, tx);
                    }
                }
                Ok(None) => s.status = "No match in file.".into(),
                Err(error) => s.status = error,
            }
        }
    }
    // Keep the background projection on unrelated image/layout/maintenance
    // updates. Math fallback becoming a rendered object does change searchable
    // semantics; drop that exact projection and re-resolve current Find.
    if math_changed {
        s.preview_search.clear();
        s.search_index = None;
    } else if changed {
        s.preview_search.clear_small_cache();
    }
    if plan.run_maintenance || plan.stamp.overlay_timer {
        changed |= s.poll_code_copy(tx.clock());
        changed |= s.poll_toasts(tx.clock());
        changed |= crate::ui::typography::poll(s, tx);
    }
    // Incremental Markdown already skips clean indexes and schedules its own wakes.
    changed |= crate::workspace::incremental_md::poll_idle(s, tx);
    if s.viewing_image.is_some() {
        changed |= s.image_zoom.poll(tx.clock(), tx);
        changed |= crate::ui::preview_media::poll(s, tx);
    }
    if s.active_doc_mut().is_some_and(|d| d.poll_preview(Instant::now(), tx)) {
        s.search_index = None;
        changed = true;
    }
    // Image/remote readiness stays on every tick so Preview clicks are not delayed
    // by the quiet cadence; only the idle trim is maintenance-gated.
    let ready = s
        .image_handles
        .borrow()
        .values()
        .filter(|i| i.is_ready())
        .count();
    changed |= s.poll_localization(tx);
    let mut remote_result = false;
    if let Some(cache) = s.images.as_ref() {
        remote_result = s.remote_images.borrow_mut().refresh_results(cache);
        changed |= remote_result;
    }
    if plan.run_maintenance {
        s.remote_images.borrow_mut().trim_windowed();
    }
    let ready = ready + s.remote_images.borrow().ready_count();
    let image_ready_changed = ready != s.images_ready.get();
    if image_ready_changed {
        s.images_ready.set(ready);
        changed = true;
    }
    if math_changed || image_ready_changed || remote_result {
        s.preview_search.invalidate_surface();
    }
    // Live picture dimensions are nested in the native input. Invalidate old
    // row hit tickets and publish one coherent geometry when the actual
    // presentational handles resolve, including equal aggregate ready counts.
    if let Some(l) = s.active_doc_mut().and_then(|d| d.live.as_mut())
        && (!l.view.images.is_empty() || !l.view.inline_images.is_empty())
        && (image_ready_changed || remote_result || l.image_layout.needs_refresh())
    {
        l.rows.invalidate();
        tx.instant();
        changed = true;
    }
    // File watching and the 1 Hz fallback tick are never cadence-gated.
    let poll_interval = Duration::from_secs(1);
    let polling_due = now.saturating_duration_since(s.last_check) >= poll_interval;
    let batch = s
        .file_watch
        .as_ref()
        .map(|watch| watch.drain(now, polling_due));
    if let Some(batch) = &batch {
        changed |= s.refresh_watched(&batch.ready);
        s.folders.refresh_notified(&batch.ready_dirs, tx);
        if let Some(after) = batch.wake_after {
            tx.wake_after(after);
        }
    }
    if polling_due {
        s.last_check = now;
        s.folders.refresh_polling(tx);
        changed |= s.persist_folder_workspace();
        if !s.capture_continuous_position(true, tx) {
            changed |= s.persist_session();
        }
        flush_window_geometry(s, tx);
        changed |= if let Some(batch) = &batch {
            // Let debounced writes settle even if the fallback tick lands in a
            // burst. Already processed paths need no duplicate read either.
            s.refresh_polling_except(&batch.skip_poll)
        } else {
            s.refresh(false)
        };
    }
    tx.wake_after((s.last_check + poll_interval).saturating_duration_since(Instant::now()));
    // Interactive reveal/scroll paths retain their original cadence and wakes.
    s.reveal_session_caret(tx);
    crate::ui::outline::poll_split_source_reveals(s, tx);
    crate::ui::preview::poll_heading_top_align(tx);
    crate::ui::scroll_sync::poll_view_anchor_restores(s, tx);
    // Autosave deadlines and history worker completions are never delayed.
    changed |= s.poll_autosave(tx);
    changed |= s.poll_local_history(tx);
    changed |= s.poll_diagnostics_export(tx);
    let folder_changed = s.folders.poll(tx);
    changed |= folder_changed;
    // Root addition becomes durable in the same poll that publishes its UI,
    // not on the next one-second periodic maintenance tick.
    if folder_changed {
        changed |= s.persist_folder_workspace();
    }
    // #176 deferred folder restore must keep progressing once startup allows it.
    if s.startup_allows_deferred_work()
        && s.workspace_visible()
        && !s.settings.is_open()
        && !s.history.workbench.open()
    {
        changed |= s.folders.resume_restore(tx);
    }
    let (created, path) = s.folders.poll_create(tx);
    changed |= created;
    if let Some(path) = path {
        crate::ui::settings::open_files(s, &[path], tx);
        s.request_mode(crate::workspace::Mode::Editor, tx);
        s.set_workspace_visible(true);
    }
    if let Some(watch) = &s.file_watch {
        if let Some(dirs) = s.folders.take_watched_dirs_if_changed() {
            watch.set_dirs(dirs);
        }
    }
    // #179 residency trim stays on every tick (cheap when nothing is pending).
    changed |= s.poll_residency();
    #[cfg(feature = "table-structure-edit")]
    {
        changed |= s.poll_live_table_actions();
    }
    changed |= crate::ui::panels::poll_background_find(s, tx);
    changed
}
fn init() -> State {
    let mut s = State {
        recent: nomder_core::recent::Recent::load_user(),
        session: nomder_core::session::Session::load_user(),
        window_geometry: Store::load_user(),
        preview_style: nomder_core::preview_style::Store::load_user(),
        view_modes: nomder_core::view_modes::Store::load_user(),
        theme: nomder_core::theme::ThemeState::load_user(),
        appearance: nomder_core::appearance::Store::load_user(),
        autosave: !std::env::var("NOMDER_AUTO_SAVE").is_ok_and(|v| v == "0"),
        continuous_preview: std::env::var("NOMDER_CONTINUOUS_PREVIEW").is_ok_and(|v| v == "1")
            || crate::continuous_harness::enabled(),
        remote_images_enabled: !std::env::var("NOMDER_REMOTE_IMAGES").is_ok_and(|v| v == "0"),
        ..State::default()
    };
    s.startup_begin_launch(crate::startup::gpu_policy::GpuPolicy::current());
    crate::ui::theme::material::init(&mut s);
    if let Some(path)=nomder_core::recent::state_dir() { s.history.configure(path); }
    s.show_workspace=s.folders.restore_workspace(nomder_core::folder_workspace::Store::load_user());
    s.folders.initialize_default_folder(crate::workspace::default_folder::documents_dir(), s.show_workspace);
    crate::app_log::app_log!(crate::app_log::Level::Info, "settings", "settings_loaded",
        "autosave" => crate::app_log::Value::Flag(s.autosave),
        "remote_images" => crate::app_log::Value::Flag(s.remote_images_enabled));
    s.load_drafts();
    s.restore_session();
    s.enforce_view_modes();
    crate::app_log::app_log!(crate::app_log::Level::Info, "session", "session_restored",
        "tabs" => crate::app_log::Value::Count(s.docs.len() as u64),
        "unavailable_tabs" => crate::app_log::Value::Count(s.unavailable_tabs.len() as u64),
        "warning" => crate::app_log::Value::Flag(s.session_warning.is_some()));
    let paths: Vec<_> = std::env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .filter(|p| p.is_file() && markdown_path(p))
        .collect();
    if !paths.is_empty() {
        s.open(&paths);
    }
    s.startup_mark_active_doc_ready();
    s
}
/// Whether a key event is a command chord, for content-free shortcut diagnostics.
fn shortcut_like(ev: &rune::KeyEvent) -> bool {
    ev.is_command_chord() || matches!(ev.key, rune::Key::Command(_))
}

fn keyboard(s: &mut State, ev: &rune::KeyEvent, tx: &mut Tx) -> bool {
    s.startup_note_first_input("keyboard");
    // An in-flight filesystem move must finish before the editor or another
    // application shortcut can act on the same path.
    if s.folders.trash_running { return true; }
    // Unified modal layer owns the keyboard, not the document or application shortcuts.
    if let Some(handled) = s.handle_modal_key(ev, tx) {
        if ev.is_command_chord() || matches!(ev.key, rune::Key::Command(_)) {
            crate::keymap::log_isolated(crate::keymap::Phase::Modal, "modal_owns_keyboard");
        }
        return handled;
    }
    if ev.key == rune::Key::Escape && s.menu.close("escape") {
        tx.focus("more", true);
        return true;
    }
    if ev.key==rune::Key::Escape && (s.folders.menu_open || s.folders.context.is_some()) { s.folders.menu_open=false; s.folders.context=None; return true; }
    if ev.key == rune::Key::Escape && crate::ui::narrow::escape(s, tx) {
        return true;
    }
    if let Some(used) = s.history_key(ev, tx) {
        if shortcut_like(ev) {
            crate::keymap::log_isolated(crate::keymap::Phase::Surface, if used { "history_owns_shortcut" } else { "history_passes_widget_key" });
        }
        return used;
    }
    if ev.key == rune::Key::Escape && s.cancel_conflict_reload(tx) {
        return true;
    }
    if let Some(handled) = crate::ui::settings::keyboard(s, ev, tx) {
        if shortcut_like(ev) {
            crate::keymap::log_isolated(crate::keymap::Phase::Surface, if handled { "settings_owns_shortcut" } else { "settings_passes_widget_key" });
        }
        return handled;
    }
    if crate::ui::typography::keyboard(s, ev, tx) {
        crate::keymap::log_dispatch_phase(crate::keymap::Phase::BeforeApplication, "view.zoom", "success");
        return true;
    }
    use crate::keymap::{self, Bind};
    let done = |bind: Bind, outcome: &'static str, handled: bool| {
        keymap::log_dispatch(bind, keymap::Phase::Application, outcome);
        handled
    };
    if keymap::matches(Bind::LinkBack, ev, Some(&*tx)) && !s.can_go_back_link() {
        // No link history: the key is not consumed and keeps falling through.
        keymap::log_dispatch(Bind::LinkBack, keymap::Phase::Application, "refused_no_link_history");
    }
    if keymap::matches(Bind::LinkBack, ev, Some(&*tx)) && s.can_go_back_link() {
        s.back_link(tx);
        done(Bind::LinkBack, "success", true)
    } else if keymap::matches(Bind::TabCycle, ev, Some(&*tx)) {
        s.cycle_tab(ev.mods.shift, tx);
        done(Bind::TabCycle, "success", true)
    } else if ev.key == rune::Key::Escape && crate::ui::outline::escape(s, tx) {
        true
    } else if ev.key == rune::Key::Escape
        && (s.tab_context.is_some() || s.find_open || s.pending_close.is_some())
    {
        if s.pending_close.is_some() {
            s.cancel_pending_close(tx);
        } else {
            s.tab_context = None;
            s.find_open = false;
            s.query = TextEdit::new("");
            s.preview_search.clear();
            s.search_index = None;
        }
        true
    } else if keymap::matches(Bind::Exit, ev, Some(&*tx)) {
        s.request_exit(tx);
        done(Bind::Exit, "success", true)
    } else if keymap::matches(Bind::OutlineFocus, ev, Some(&*tx)) {
        let outcome = crate::ui::outline::focus(s, tx);
        done(Bind::OutlineFocus, outcome, true)
    } else if keymap::matches(Bind::Open, ev, Some(&*tx)) {
        open_dialog(s, tx);
        done(Bind::Open, "success", true)
    } else if keymap::matches(Bind::Recent, ev, Some(&*tx)) {
        if s.menu.is_recent() {
            s.menu.close("toggle");
            tx.focus("more", true);
        } else {
            s.show_recent(tx);
        }
        done(Bind::Recent, "success", true)
    } else if keymap::matches(Bind::QuickOpen, ev, Some(&*tx)) {
        s.open_quick_open(tx);
        done(Bind::QuickOpen, "success", true)
    } else if keymap::matches(Bind::Find, ev, Some(&*tx)) {
        reveal_find(s, tx);
        done(Bind::Find, "success", true)
    } else if keymap::matches(Bind::Replace, ev, Some(&*tx)) {
        s.reveal_replace(tx);
        done(Bind::Replace, "success", true)
    } else if keymap::matches(Bind::CloseTab, ev, Some(&*tx)) {
        if let Some(i) = s.active_index() {
            s.request_close(i);
        }
        done(Bind::CloseTab, "success", true)
    } else if keymap::matches(Bind::Save, ev, Some(&*tx)) {
        s.save(tx, ev.mods.shift);
        done(if ev.mods.shift { Bind::SaveAs } else { Bind::Save }, "success", true)
    } else if keymap::matches(Bind::NewTab, ev, Some(&*tx)) {
        s.new_tab(tx);
        done(Bind::NewTab, "success", true)
    } else if keymap::matches(Bind::Reload, ev, Some(&*tx)) {
        s.refresh(true);
        done(Bind::Reload, "success", true)
    } else if keymap::matches(Bind::Undo, ev, Some(&*tx))
        && s.active_doc().is_some_and(|d| d.mode == crate::workspace::Mode::Preview)
    {
        // Preview is strictly read-only (#252): undo/redo must not mutate source.
        crate::app_log::app_log!(crate::app_log::Level::Info, "preview", "mutation_blocked",
            "action" => crate::app_log::Value::Code(if ev.mods.shift { "redo" } else { "undo" }),
            "trigger" => crate::app_log::Value::Code("shortcut"));
        done(if ev.mods.shift { Bind::Redo } else { Bind::Undo }, "refused_preview_readonly", true)
    } else if keymap::matches(Bind::FindNext, ev, Some(&*tx)) {
        find_step(s, tx, !ev.mods.shift);
        done(if ev.mods.shift { Bind::FindPrevious } else { Bind::FindNext }, "success", true)
    } else {
        if keymap::matches(Bind::Undo, ev, Some(&*tx)) {
            // Undo/Redo outside Preview stays with the focused editor.
            done(if ev.mods.shift { Bind::Redo } else { Bind::Undo }, "refused_not_preview", false);
        }
        false
    }
}
fn host_kind() -> &'static str {
    match std::env::var("NOMDER_HOST_KIND").ok().as_deref() {
        Some("thin") => "thin",
        _ => "one_file",
    }
}

pub(crate) fn run() {
    // #86: start the GPU device and pipelines first thing, so the CPU first frame hands
    // over sooner. Rune would otherwise start this only once its event loop runs.
    #[cfg(target_os = "windows")]
    if crate::startup::gpu_policy::GpuPolicy::current().effective_cpu_first != rune::CpuFirst::Only {
        rune::prewarm_gpu();
    }
    crate::app_log::init();
    crate::app_log::app_log!(crate::app_log::Level::Info, "app", "startup",
        "autosave_env_disabled" => crate::app_log::Value::Flag(std::env::var("NOMDER_AUTO_SAVE").is_ok_and(|v| v == "0")),
        "build_version" => crate::app_log::Value::Code(crate::app_log::BUILD_VERSION),
        "host_kind" => crate::app_log::Value::Code(host_kind()));
    if let Err(e) = rune::set_app_icon(include_bytes!("../../../assets/nomder.png").as_slice()) {
        crate::diag_eprintln!("{e}");
        crate::app_log::app_log!(crate::app_log::Level::Warn, "app", "app_icon_failed");
    }
    build().run();
}

pub(crate) fn build() -> App<State> {
    let spec = AppSpec {
        min_size: Some(MIN_SIZE),
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(keyboard),
        scenes: &[("dark", |s| s.set_dark(true))],
        ..AppSpec::new("Nomder", DEFAULT_SIZE, init, view)
    };
    let app = App::new(spec);
    // Rune validates the saved title bar against current displays before showing the window.
    let app = if let Some(saved) = Store::load_user().placement() {
        app.window_placement(rune::WindowPlacement {
            position: saved.normal.position,
            content_size: saved.normal.size,
            scale: saved.normal.scale,
            maximized: saved.maximized,
            ..Default::default()
        })
    } else {
        app
    };
    desktop_presentation(app)
        .titlebar(
            Titlebar::new(crate::ui::TITLEBAR_HEIGHT)
                .controls(false)
                .own_frame(true),
        )
        .on_placement(|s, placement, _| {
            let bounds = |position, size| Bounds {
                position,
                size,
                scale: placement.scale,
            };
            crate::ui::narrow::sync_width(s, placement.content_size.0 as f32);
            s.window_geometry.observe(
                bounds(placement.position, placement.content_size),
                placement.restore.map(|(pos, size)| bounds(pos, size)),
                placement.maximized,
                placement.minimized || placement.full_screen,
            );
            false
        })
        .on_close(finish_window)
        .on_quit(finish_window)
        .on_open_files(|s, files, tx| {
            crate::ui::settings::open_files(s, files, tx);
        })
        .on_close_request(|s, _| {
            if s.defer_exit_if_dirty() {
                CloseResponse::Defer
            } else {
                CloseResponse::Close
            }
        })
        .on_quit_request(|s, _| {
            if s.defer_exit_if_dirty() {
                QuitResponse::Defer
            } else {
                QuitResponse::Quit
            }
        })
}

/// Every Windows target (x64 and ARM64) opens on a CPU first frame (`CpuFirst::Auto`) and
/// hands over to the GPU in the background; Linux and macOS keep Rune's GPU first frame.
///
/// #86: on Adreno X2-85 the CPU-to-GPU / DirectComposition hand-over used to flash the whole
/// window blank for one frame after content was on screen, so PR #88 opened every Windows
/// window directly on the GPU, at the cost of a much slower start. The vendored Rune patch
/// `rune-handover-staged-reveal.patch` now stages the first reveal of the GPU visual.
/// Kill-switch: `RUNE_CPU_FIRST=0` restores the PR #88 pure GPU first frame.
///
/// `resize_sync(On)` applies to every Windows target, including ARM64. Rune keeps the
/// normal GPU swap chain outside a drag, and gates its synchronous drag path on the
/// actual adapter, window and swap-chain capabilities.
fn desktop_presentation(app: App<State>) -> App<State> {
    let policy = crate::startup::gpu_policy::GpuPolicy::current();
    crate::startup::gpu_policy::desktop_presentation(app, &policy)
}

/// Windows first-frame strategy on every architecture: CPU first frame, staged GPU hand-over.
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
const WINDOWS_CPU_FIRST: rune::CpuFirst = crate::startup::gpu_policy::WINDOWS_CPU_FIRST;

#[cfg(test)]
mod desktop_presentation_tests {
    use super::WINDOWS_CPU_FIRST;

    #[test]
    fn windows_uses_cpu_first_frame_on_every_architecture() {
        assert_eq!(WINDOWS_CPU_FIRST, rune::CpuFirst::Auto);
    }
}

fn finish_window(s: &mut State, tx: &mut Tx) {
    s.startup_on_shutdown();
    if !s.capture_continuous_position(true, tx) {
        s.persist_session();
    }
    s.persist_folder_workspace();
    s.history.flush_documents(&s.docs);
    s.history.shutdown();
    s.remote_images.borrow().finish_settings();
    flush_window_geometry(s, tx);
    crate::app_log::shutdown();
}
fn flush_window_geometry(s: &mut State, _: &mut Tx) {
    if let Err(err) = s.window_geometry.flush() {
        crate::diag_eprintln!("Could not save Nomder window geometry: {err}");
        crate::app_log::app_log!(crate::app_log::Level::Warn, "settings", "window_geometry_save_failed",
            "reason" => crate::app_log::Value::Code(crate::app_log::classify(&err)));
    }
}
