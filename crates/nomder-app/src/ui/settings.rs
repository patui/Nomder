//! Application settings are a temporary view of the native window, never an editor tab.
use super::{
    controls::button,
    settings_layout as form,
    settings_route::{Focus, KeyAction, ReturnTarget, Section, key_action},
    theme::Palette,
    window,
};
use crate::workspace::State;
use nomder_core::{
    preview_style::Style,
    settings_pref::{self, PersistOutcome},
    view_modes::{ALL as VIEW_MODES, ViewMode},
};
use rune::{Cx, El, Key, KeyEvent, ScrollSpec, Tx, col, el, row, text};
use rune_kit::Kit;

pub(crate) fn open(s: &mut State, tx: &mut Tx) {
    if s.pending_close.is_some()
        || s.settings.is_open()
        || has_child(s)
        || s.viewing_image.is_some()
        || s.viewing_diagram.is_some()
    {
        return;
    }
    let d = s.active_doc();
    let origin = ReturnTarget {
        doc: d.map(|d| d.id),
        focus: if s.find_open && s.query.focused {
            Focus::Find
        } else if d.is_some_and(|d| d.editor().focused || d.mode == crate::workspace::Mode::Editor) {
            Focus::Source
        } else {
            Focus::Workspace
        },
        editor_offset: d
            .filter(|d| d.mode.editor())
            .map(|d| d.scroll_sync.positions[0].offset),
    };
    s.remember_continuous_route(tx);
    if !s.settings.open(origin) {
        return;
    }
    s.font_picker.dismiss();
    s.dismiss_source_insert();
    s.dismiss_slash();
    s.dismiss_table_grid(crate::workspace::formatting::table_grid::DismissReason::ModeChange);
    #[cfg(feature = "table-structure-edit")]
    s.dismiss_table_edit();
    s.menu.close("settings");
    s.tab_context = None;
    tx.focus("settings-back", false);
}

fn back(s: &mut State, tx: &mut Tx) {
    super::theme::material::cancel_draft(s);
    if s.theme.is_previewing() {
        s.cancel_theme_preview();
        super::motion::begin_theme_transition(s, tx);
    }
    s.font_picker.dismiss();
    let current = s.active_doc().map(|d| d.id);
    let refocus = s.take_view_mode_refocus();
    let returned = s.settings.leave(current);
    // A view-mode fallback moved the active tab into an editing mode while Settings
    // was open, so keyboard input and Undo must work right after closing it (#82).
    if refocus
        && returned.is_some()
        && let Some(d) = s.active_doc()
        && d.mode.editor()
    {
        let key = d
            .live
            .as_ref()
            .map(|l| l.focus_key())
            .unwrap_or_else(|| "input".into());
        tx.focus(key, false);
        return;
    }
    match returned {
        Some(Focus::Find) if s.find_open => tx.focus("find", false),
        // CodeEditor assigns the focusable field the key "input"; "source-{id}"
        // is its outer, non-focusable view. Navigation has matched the document.
        Some(Focus::Source) => tx.focus("input", false),
        _ => tx.focus("more", false),
    };
}

fn has_child(s: &State) -> bool {
    s.settings.confirm_clear
}

pub(crate) fn open_files(s: &mut State, files: &[std::path::PathBuf], tx: &mut Tx) {
    if s.settings.is_open() {
        super::theme::material::cancel_draft(s);
        s.cancel_theme_preview();
        s.font_picker.dismiss();
        s.settings.leave(None);
        #[cfg(any(target_os = "windows", test))]
        {
            s.association_panel = None;
        }
    }
    s.open(files);
    s.reveal_active_tab(tx);
}

// None routes to workspace commands. Some(false) lets Rune handle a settings widget
// (Tab/Space/Enter, etc.) without falling through to document commands.
pub(crate) fn keyboard(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> Option<bool> {
    if s.settings.is_open() && super::settings_font_picker::dismiss_on_escape(s, ev, tx) {
        return Some(true);
    }
    let blocked =
        s.pending_close.is_some() || s.viewing_image.is_some() || s.viewing_diagram.is_some();
    match key_action(
        s.settings.is_open(),
        has_child(s),
        blocked,
        crate::keymap::matches(crate::keymap::Bind::Settings, ev, None),
        ev.key == Key::Escape || crate::keymap::matches(crate::keymap::Bind::CloseTab, ev, None),
    ) {
        KeyAction::Document => None,
        KeyAction::Open => {
            open(s, tx);
            Some(true)
        }
        KeyAction::Back => {
            back(s, tx);
            Some(true)
        }
        KeyAction::DismissChild => {
            s.settings.confirm_clear = false;
            tx.focus("settings-clear", false);
            Some(true)
        }
        KeyAction::Settings if crate::keymap::matches(crate::keymap::Bind::Exit, ev, None) => {
            s.request_exit(tx);
            Some(true)
        }
        KeyAction::Settings => Some(
            ev.is_command(',')
                || ev.is_command('n')
                || ev.is_command('o')
                || ev.is_command('f')
                || ev.is_command('r')
                || ev.is_command('s')
                || ev.is_command('z')
                || ev.is_command('e')
                || (ev.key == Key::Tab && ev.mods.ctrl),
        ),
    }
}

pub(super) fn choose_style(s: &mut State, style: Style) {
    let report = settings_pref::apply_preview_style(&mut s.preview_style, style);
    log_pref_result(&report.result);
    if report.result.outcome == PersistOutcome::Failed {
        s.status = format!(
            "Could not save preview style: {}",
            report.persist_error.as_deref().unwrap_or("write failed")
        );
    }
}

fn log_pref_result(result: &settings_pref::CommandResult) {
    crate::app_log::app_log!(
        match result.outcome {
            PersistOutcome::Failed => crate::app_log::Level::Warn,
            _ => crate::app_log::Level::Info,
        },
        "settings_pref",
        "persist",
        "domain" => crate::app_log::Value::Code(result.domain.id()),
        "outcome" => crate::app_log::Value::Code(result.outcome.code()),
        "version" => crate::app_log::Value::Count(result.domain_version),
    );
}
/// Remote image preference toggle (#191): the service applies and queues the
/// background write exactly as before; the outcome is reported through the
/// shared settings vocabulary.
fn toggle_remote_image(s: &mut State, which: u8) {
    let images = s.remote_images.clone();
    images.borrow_mut().setting(which);
    let images = images.borrow();
    if let Ok(result) = settings_pref::remote_image_toggle_result(
        which,
        images.has_service(),
        images.settings_generation(),
    ) {
        log_pref_result(&result);
    }
}

pub(super) fn diagnostics(s: &mut State, tx: &mut Tx) {
    if crate::app_log::dir().is_none_or(|dir| !dir.is_dir() || tx.open_path(dir).is_err()) {
        s.status = "Diagnostics folder unavailable.".into();
    }
}

fn report_input(s: &State) -> crate::app_log::ReportInput {
    crate::app_log::ReportInput {
        autosave: s.autosave,
        remote_images: s.remote_images_enabled,
        tabs: s.docs.len(),
        unavailable_tabs: s.unavailable_tabs.len(),
        dirty_tabs: s.docs.iter().filter(|d| d.dirty()).count(),
        state_slots: s.slots.len(),
        state_slot_bytes: s.slots.estimated_heap_bytes(),
    }
}

pub(super) fn open_app_log(s: &mut State, tx: &mut Tx) {
    let file = crate::app_log::dir().map(|dir| dir.join(crate::app_log::FILE));
    match file {
        Some(file) if file.is_file() && tx.open_path(file.clone()).is_ok() => {
            s.status = "Opened the application log.".into();
        }
        Some(_) if crate::app_log::dir().is_some_and(|dir| dir.is_dir() && tx.open_path(dir).is_ok()) => {
            s.status = "No application log yet. Opened the diagnostics folder.".into();
        }
        _ => s.status = "Application log unavailable.".into(),
    }
}

pub(super) fn export_diagnostics(s: &mut State, tx: &mut Tx) {
    crate::app_log::app_log!(crate::app_log::Level::Info, "diagnostics", "export_requested");
    let input = report_input(s);
    s.start_diagnostics_export(input, tx);
}

pub(super) fn clear_logs(s: &mut State, _tx: &mut Tx) {
    s.status = match crate::app_log::clear() {
        Ok(removed) => {
            crate::app_log::app_log!(crate::app_log::Level::Info, "diagnostics", "logs_cleared",
                "removed" => crate::app_log::Value::Count(removed as u64));
            "Application logs cleared.".into()
        }
        Err(_) => "Could not clear the application logs.".into(),
    };
}

fn choice(
    key: &'static str,
    label: &'static str,
    selected: bool,
    s: &State,
    k: &Kit,
    f: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let b = button(key, label, s.is_dark(), f)
        .label(label)
        .px(12.)
        .py(4.)
        .radius(4.);
    if selected {
        b.fill(k.c.bg_base)
            .border(1., k.c.border_strong)
            .description_static("Selected")
    } else {
        b
    }
}
pub(super) fn hint(k: &Kit, message: &str) -> El {
    text(message.to_owned())
        .font(k.ty.text_xsmall)
        .color(k.c.text_muted)
        .wrap()
        .w_full()
}

pub(super) fn page(s: &State, cx: &mut Cx<State>, k: &Kit, p: &Palette) -> El {
    let width = cx.window_size().0;
    let compact = width < 640.;
    let stacked = width < 520.;
    let section = s.settings.section;
    let nav = form::navigation(s, k, p, compact, back);
    let mut overlays = Vec::new();
    let mut content = col().w_full().max_w(638.).min_w(0.).gap(7.);
    content = match section {
        Section::Appearance => appearance(content, s, k, stacked, &mut overlays),
        Section::Editing => editing(content, s, k),
        Section::Images => images(content, s, k),
        Section::FileAssociations => file_associations(content, s, k),
        Section::System => system(content, s, k),
        Section::About => about(content, k),
    };
    if !s.status.is_empty() {
        content = content.child(hint(k, &s.status));
    }
    let body = col()
        .key("settings-content")
        .grow(1.)
        .min_w(0.)
        .min_h(0.)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .px(if compact { 16. } else { 23. })
        .pt(4.)
        .pb(20.)
        .child(content);
    let panel = col()
        .min_w(0.)
        .min_h(0.)
        .grow(1.)
        .child(form::page_title(section, k, p))
        .child(body.w_full());
    let panes = if compact {
        col()
            .child(nav)
            .child(el().h(1.).w_full().fill(p.divider))
            .child(panel.w_full())
    } else {
        row()
            .child(nav)
            .child(el().w(1.).h_full().fill(p.divider))
            .child(panel.h_full())
    };
    let root = col()
        .key("settings-view")
        .w_full()
        .h_full()
        .fill(p.sidebar)
        .child(window::titlebar(s, cx, p))
        .child(el().w_full().h(1.).fill(p.divider))
        .child(panes.w_full().grow(1.).min_h(0.));
    let root = root.on_drop_files(|s: &mut State, files, tx| open_files(s, files, tx));
    super::overlay::render_toasts(s, k, cx.window_size().into(), &mut overlays);
    super::overlay::mount_root(root, overlays)
}

fn appearance(body: El, s: &State, k: &Kit, stacked: bool, overlays: &mut Vec<El>) -> El {
    let style = s.preview_style.selected();
    let previews = form::segments(k)
        .child(choice(
            "settings-nomder",
            "Nomder",
            style == Style::Nomder,
            s,
            k,
            |s, _| choose_style(s, Style::Nomder),
        ))
        .child(choice(
            "settings-github",
            "GitHub",
            style == Style::GitHub,
            s,
            k,
            |s, _| choose_style(s, Style::GitHub),
        ));
    let body = super::theme::settings::display_controls(body, s, k, stacked);
    let body = super::theme::material::display_controls(body, s, k, stacked)
        .child(form::field(k, "Preview style", previews, stacked));
    let body = super::typography::options(body, s, k, stacked, overlays);
    view_modes(body, s, k, stacked)
}

pub(crate) const LAST_VIEW_MODE: &str =
    "At least one view mode must stay available. Enable another mode before hiding this one.";

fn view_mode_keys(mode: ViewMode) -> (&'static str, &'static str) {
    match mode {
        ViewMode::Preview => ("settings-view-mode-preview-show", "settings-view-mode-preview-hide"),
        ViewMode::Live => ("settings-view-mode-live-show", "settings-view-mode-live-hide"),
        ViewMode::Source => ("settings-view-mode-source-show", "settings-view-mode-source-hide"),
        ViewMode::Split => ("settings-view-mode-split-show", "settings-view-mode-split-hide"),
    }
}

fn view_modes(body: El, s: &State, k: &Kit, stacked: bool) -> El {
    let available = s.available_modes();
    let mut body = body.child(form::group(k, "Available View Modes")).child(hint(
        k,
        "Choose which document view modes appear in the top-right switcher. Hidden modes keep your documents unchanged.",
    ));
    for mode in VIEW_MODES {
        let on = available.enabled(mode);
        let last = available.is_last(mode);
        let (show_key, hide_key) = view_mode_keys(mode);
        let show = choice(show_key, "Shown", on, s, k, move |s, _| {
            s.set_view_mode_available(mode, true);
        });
        let hide = choice(hide_key, "Hidden", !on, s, k, move |s, _| {
            if !s.set_view_mode_available(mode, false) {
                s.status = LAST_VIEW_MODE.into();
            } else if s.status == LAST_VIEW_MODE {
                s.status.clear();
            }
        })
        .disabled(last);
        let control = form::segments(k).child(show).child(hide);
        body = body.child(form::field(k, mode.label(), control, stacked));
    }
    if available.count() == 1 {
        body = body.child(hint(k, LAST_VIEW_MODE));
    }
    body
}
fn editing(body: El, s: &State, k: &Kit) -> El {
    let saving = if s.autosave {
        "Enabled for this session. Named files save automatically when there is no conflict."
    } else {
        "Disabled for this session."
    };
    let recovery = if s.drafts.is_some() {
        "A local recovery store is available for this session."
    } else {
        "No local recovery store is active."
    };
    body.child(form::group(k, "Automatic saving"))
        .child(hint(k, saving))
        .child(form::group(k, "Draft recovery"))
        .child(hint(k, recovery))
}
fn images(body: El, s: &State, k: &Kit) -> El {
    let cache = s.remote_images.borrow().enabled(false);
    let offline = s.remote_images.borrow().enabled(true);
    let body = body
        .child(form::group(k, "Remote images"))
        .child(
            rune_kit::Checkbox::new(cache)
                .label("Cache images on disk")
                .on_toggle(|s: &mut State| toggle_remote_image(s, 0))
                .build(k)
                .key("settings-cache"),
        )
        .child(
            rune_kit::Checkbox::new(offline)
                .label("Offline mode")
                .on_toggle(|s: &mut State| toggle_remote_image(s, 1))
                .build(k)
                .key("settings-offline"),
        )
        .child(form::group(k, "Storage"));
    if !s.settings.confirm_clear {
        return body.child(form::action(
            k,
            button(
                "settings-clear",
                "Clear cached images…",
                s.is_dark(),
                |s, tx| {
                    s.settings.confirm_clear = true;
                    tx.focus("settings-keep", false);
                },
            ),
        ));
    }
    let buttons = row()
        .gap(5.)
        .child(button("settings-keep", "Cancel", s.is_dark(), |s, tx| {
            s.settings.confirm_clear = false;
            tx.focus("settings-clear", false);
        }))
        .child(button(
            "settings-confirm-clear",
            "Clear cache",
            s.is_dark(),
            |s, tx| {
                s.remote_images.borrow_mut().setting(2);
                s.settings.confirm_clear = false;
                tx.focus("settings-clear", false);
            },
        ));
    body.child(hint(k, "Clear saved image cache entries?"))
        .child(buttons)
}
// File association controls are shown inline in their own section. The
// registration module is compiled on Windows and in tests only; other
// platforms show a short note instead.
fn file_associations(body: El, s: &State, k: &Kit) -> El {
    #[cfg(any(target_os = "windows", test))]
    {
        body.child(form::group(k, "Windows integration"))
            .child(super::file_associations::section(s, k))
    }
    #[cfg(not(any(target_os = "windows", test)))]
    {
        let _ = s;
        body.child(form::group(k, "Windows integration"))
            .child(hint(k, "File associations are available on Windows."))
    }
}

fn about(body: El, k: &Kit) -> El {
    body.child(
        col()
            .key("settings-about-info")
            .w_full()
            .pt(11.)
            .gap(4.)
            .child(
                text("Nomder")
                    .key("settings-about-name")
                    .font(k.ty.body_medium)
                    .color(k.c.text_base),
            )
            .child(
                text(format!("Version {}", env!("CARGO_PKG_VERSION")))
                    .key("settings-about-version")
                    .font(k.ty.ui)
                    .color(k.c.text_muted),
            ),
    )
}

fn system(body: El, s: &State, k: &Kit) -> El {
    body.child(form::group(k, "Diagnostics"))
        .child(form::action(
            k,
            button(
                "settings-diagnostics",
                "Open diagnostics folder…",
                s.is_dark(),
                diagnostics,
            ),
        ))
        .child(form::action(
            k,
            button("settings-open-log", "Open application log…", s.is_dark(), open_app_log),
        ))
        .child(form::action(
            k,
            button(
                "settings-export-diagnostics",
                "Export diagnostics report",
                s.is_dark(),
                export_diagnostics,
            ),
        ))
        .child(form::action(
            k,
            button("settings-clear-logs", "Clear application logs", s.is_dark(), clear_logs),
        ))
        .child(hint(
            k,
            "Logs record app events and operations (commands, caret offsets, outcomes) without document text.",
        ))
}
