mod autosave;
mod local_history;
mod batch_open;
pub(crate) mod commands;
pub(crate) mod conflict;
pub(crate) mod continuous;
pub(crate) mod continuous_viewport;
pub(crate) mod default_folder;
mod document;
mod large_jobs;
mod links;
mod image_assets;
mod file_watch;
pub(crate) mod folder_tree; pub(crate) mod search_index;
pub(crate) mod formatting;
pub(crate) mod modal;
#[cfg(feature = "table-structure-edit")]
pub(crate) mod table_edit;
mod pinned;
mod preview_search;
pub(crate) mod reload_anchor;
mod replace;
mod residency; pub(crate) mod picker_receipt;
pub(crate) use preview_search::Hits;

impl State {
    pub(crate) fn find_options(&self) -> nomder_core::find_options::FindOptions {
        nomder_core::find_options::FindOptions {
            match_case: self.find_match_case,
            whole_word: self.find_whole_word,
        }
    }

    /// Replace is only offered where the source editor is visible and editable.
    pub(crate) fn replace_available(&self) -> bool {
        self.active_doc()
            .is_some_and(|d| d.editable() && matches!(d.mode,Mode::Editor | Mode::Split))
    }
}
pub(crate) mod live_edit;
mod selection;
mod window_menu;
pub(crate) use selection::Selection;
mod session;
mod session_restore;
mod split_scroll;
mod tab_rename;
mod untitled;
pub(crate) mod view_anchor;
mod view_modes;

#[cfg(test)]
pub(crate) use document::DISK_HYDRATIONS;
pub(crate) use document::{Document, PreviewLayout, ReadingSnapshot, WINDOWED_PREVIEW_BYTES};
use nomder_core::files::{MAX_BYTES,  markdown_path, read_disk, read_document};
use rune::{PointerPress, TextEdit};
pub(crate) use split_scroll::{BlockId, EditorReflow};
use std::{collections::HashSet, fs, path::PathBuf, time::Instant};

const MAX_LARGE_TABS: usize = 8;
const LARGE_TAB_LIMIT: &str = "Eight large files are already open. Close a large-file tab and retry.";
const INTRO: &str = include_str!("../../../../Welcome.md");

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    Live,
    Editor,
    Split,
    #[default]
    Preview,
}
impl Mode {
    pub fn editor(self) -> bool {
        self != Self::Preview
    }
    pub fn preview(self) -> bool {
        matches!(self, Self::Preview | Self::Split)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Close {
    Tab(u64),
    Window,
}

pub(crate) struct State {
    pub(crate) docs: Vec<Document>,
    pub(crate) selection: Selection,
    pub(crate) residency: residency::Residency,
    pub(crate) active_index_hint: std::cell::Cell<usize>,
    pub(crate) next_id: u64,
    pub(crate) next_untitled: u64,
    pub(crate) query: TextEdit,
    /// Match Case toggle in the Find bar.
    pub(crate) find_match_case: bool,
    /// Whole Word toggle in the Find bar.
    pub(crate) find_whole_word: bool,
    /// Replace row visible in the Find bar (Ctrl/Cmd+H or the toggle).
    pub(crate) replace_open: bool,
    pub(crate) replace_text: TextEdit,
    pub(crate) theme: nomder_core::theme::ThemeState,
    pub(crate) appearance: nomder_core::appearance::Store,
    pub(crate) font_picker: crate::ui::settings_font_picker::FontPicker,
    pub(crate) preview_style: nomder_core::preview_style::Store,
    /// Ordinary view modes kept available in Settings (#82).
    pub(crate) view_modes: nomder_core::view_modes::Store,
    /// Tabs intentionally shown in Source through the Live Edit safety escape
    /// while the ordinary Source Editor is hidden (#82).
    pub(crate) source_escape: HashSet<u64>,
    /// View-mode fallback deferred while a tab has pending Live input or IME composition.
    pub(crate) view_mode_fallback_pending: bool,
    pub(crate) settings: crate::ui::settings_route::Navigation,
    pub(crate) outline: bool,
    pub(crate) folders: folder_tree::FolderTree,
    // One Files workspace preference shared by Preview, Editor and Split (#51);
    // hiding does not discard folder/outline state.
    pub(crate) show_workspace: bool,
    pub(crate) formatting: formatting::Formatting,
    #[cfg(feature = "table-structure-edit")]
    pub(crate) table_edit: table_edit::TableEdit,
    pub(crate) outline_nav: crate::ui::outline::Navigation,
    pub(crate) menu: window_menu::WindowMenu,
    pub(crate) open_picker_pending: picker_receipt::PickerSlot,
    #[cfg(any(target_os = "windows", test))]
    pub(crate) association_panel: Option<crate::ui::file_associations::Panel>,
    pub(crate) recent: nomder_core::recent::Recent,
    pub(crate) session: nomder_core::session::Session,
    pub(crate) unavailable_tabs: Vec<session::UnavailableTab>,
    pub(crate) session_warning: Option<String>,
    pub(crate) window_geometry: nomder_core::window_geometry::Store,
    pub(crate) autosave: bool,
    pub(crate) history: local_history::Bridge,
    pub(crate) drafts: Option<nomder_core::drafts::Drafts>,
    pub(crate) tab_picker: rune_kit::ComboboxState,
    pub(crate) hovered_tab: Option<u64>,
    pub(crate) tab_drag: crate::ui::tab_drag::TabDrag,
    pub(crate) tab_context: Option<(u64, PointerPress)>,
    pub(crate) tab_rename: Option<tab_rename::Pending>,
    pub(crate) rename_name: TextEdit,
    pub(crate) find_open: bool,
    pub(crate) pending_close: Option<Close>,
    pub(crate) conflict_actions: conflict::Actions,
    pub(crate) status: String,
    pub(crate) search_index: Option<usize>,
    pub(crate) slots: crate::state_slots::StateSlots,
    pub(crate) zoom: crate::ui::typography::Zoom,
    pub(crate) image_zoom: rune_kit::ImageZoom,
    pub(crate) viewing_image: Option<crate::ui::preview_media::ImageView>,
    pub(crate) diagram_zoom: rune_kit::ZoomPan,
    pub(crate) diagram_size: [f32; 2],
    pub(crate) viewing_diagram: Option<String>,
    pub(crate) modal: modal::ModalHost,
    pub(crate) preview_search: preview_search::PreviewSearch,
    pub(crate) last_check: Instant,
    pub(crate) file_watch: Option<file_watch::FileWatch>,
    pub(crate) math: rune_kit::math::Client,
    pub(crate) images: Option<std::rc::Rc<rune::ImageCache>>,
    pub(crate) image_handles:
        std::rc::Rc<std::cell::RefCell<std::collections::HashMap<PathBuf, rune::Image>>>,
    pub(crate) images_ready: std::cell::Cell<usize>,
    pub(crate) remote_images: std::rc::Rc<std::cell::RefCell<crate::remote_images::RemoteImages>>,
    pub(crate) remote_images_enabled: bool,
    pub(crate) continuous_preview: bool,
    pub(crate) continuous_wake: Option<rune::Waker>,
    pub(crate) link_history: links::LinkHistory,
    pub(crate) pending_anchor: Option<links::PendingAnchor>,
    pub(crate) pending_top: Option<u64>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            docs: vec![Document::new(0, None, INTRO.into(), None, 0)],
            selection: Default::default(),
            residency: Default::default(),
            active_index_hint: Default::default(),
            next_id: 1,
            next_untitled: 1,
            query: TextEdit::new(""),
            find_match_case: false,
            find_whole_word: false,
            replace_open: false,
            replace_text: TextEdit::new(""),
            theme: Default::default(),
            appearance: Default::default(),
            font_picker: Default::default(),
            preview_style: Default::default(),
            view_modes: Default::default(),
            source_escape: Default::default(),
            view_mode_fallback_pending: false,
            settings: Default::default(),
            outline: false,
            folders: Default::default(),
            show_workspace: false,
            formatting: Default::default(),
            #[cfg(feature = "table-structure-edit")]
            table_edit: Default::default(),
            outline_nav: Default::default(),
            menu: Default::default(),
            open_picker_pending: Default::default(),
            #[cfg(any(target_os = "windows", test))]
            association_panel: None,
            recent: Default::default(),
            session: Default::default(),
            unavailable_tabs: Vec::new(),
            session_warning: None,
            window_geometry: Default::default(),
            autosave: false,
            history: Default::default(),
            drafts: None,
            tab_picker: Default::default(),
            hovered_tab: None,
            tab_drag: Default::default(),
            tab_context: None,
            tab_rename: None,
            rename_name: TextEdit::new(""),
            find_open: false,
            pending_close: None,
            conflict_actions: Default::default(),
            status: String::new(),
            search_index: None,
            slots: crate::ui::code_copy::initial_slots(),
            zoom: Default::default(),
            image_zoom: rune_kit::ImageZoom::new(),
            viewing_image: None,
            diagram_zoom: rune_kit::ZoomPan::new(),
            diagram_size: [0., 0.],
            viewing_diagram: None,
            modal: Default::default(),
            preview_search: Default::default(),
            last_check: Instant::now(),
            file_watch: None,
            math: rune_kit::math::Client::default(),
            images: None,
            image_handles: Default::default(),
            images_ready: Default::default(),
            remote_images: Default::default(),
            remote_images_enabled: true,
            continuous_preview: false,
            continuous_wake: None,
            link_history: Default::default(),
            pending_anchor: None,
            pending_top: None,
        }
    }
}
impl State {
    pub(crate) fn workspace_visible(&self) -> bool {
        self.show_workspace
    }

    pub(crate) fn set_workspace_visible(&mut self, visible: bool) {
        self.show_workspace = visible;
        self.persist_folder_workspace();
    }
    pub(crate) fn persist_folder_workspace(&mut self)->bool{
        // The on-disk format keeps its two legacy visibility bits; writing the
        // same value to both keeps older builds consistent across modes too.
        self.folders.persist_workspace(self.show_workspace,self.show_workspace)
    }
}

impl State {
    pub(crate) fn reveal_active_tab(&self, tx: &mut rune::Tx) {
        if let Some(id) = self.active_id() {
            self.reveal_tab(id, tx);
        }
    }

    pub(crate) fn reveal_tab(&self, id: u64, tx: &mut rune::Tx) {
        crate::ui::tab_drag::reveal(self, id, tx);
    }

    pub(crate) fn open(&mut self, paths: &[PathBuf]) {
        if self.folders.trash_running { return; }
        self.open_batch(paths, true);
    }

    // Hydrate only a tab explicitly selected/opened or needed by an explicit
    // command such as Rename. An I/O failure leaves the metadata intact.
    pub(super) fn hydrate_tab(&mut self, i: usize) -> Result<(), String> {
        let d = self.docs.get(i).ok_or("Tab was closed.")?;
        if d.resident() {
            return Ok(());
        }
        let path = d.path.as_deref().ok_or("A sleeping tab requires a file.")?;
        let resolved = if d.resolve_on_activate {
            let resolved = fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))?;
            if !markdown_path(&resolved) {
                return Err(format!("{}: Choose a Markdown or text file", path.display()));
            }
            if resolved.as_path() != path && self.docs.iter().enumerate().any(|(j, doc)| {
                j != i && doc.path.as_ref() == Some(&resolved)
            }) {
                return Err("This file is already open in another tab.".into());
            }
            Some(resolved)
        } else {
            None
        };
        let disk = read_document(resolved.as_deref().unwrap_or(path))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if disk.source.is_some()
            && self.docs.iter().filter(|d| d.large.is_some()).count() >= MAX_LARGE_TABS
        {
            return Err(LARGE_TAB_LIMIT.to_owned());
        }
        let wants_continuous = self.continuous_preview && self.active_id() == Some(d.id);
        let doc = &mut self.docs[i];
        doc.continuous_requested = wants_continuous;
        if let Some(resolved) = resolved {
            doc.path = Some(resolved);
            doc.resolve_on_activate = false;
        }
        doc.hydrate(disk);
        self.sync_file_watch();
        Ok(())
    }

    pub(crate) fn hydrate_active(&mut self) {
        if let Some(i) = self.active_index()
            && let Err(e) = self.hydrate_tab(i)
        {
            self.status = e;
        }
    }

    fn open_batch(&mut self, paths: &[PathBuf], remember: bool) {
        let opened_before = self.docs.len();
        if remember && self.should_stage_large_batch(paths) {
            self.open_many_named(paths);
            return;
        }
        self.status.clear();
        let mut errors = 0;
        let mut recent_changed = false;
        for p in paths {
            let path = match fs::canonicalize(p) {
                Ok(p) => p,
                Err(e) => {
                    errors += 1;
                    self.status = format!("{}: {e}", p.display());
                    crate::app_log::app_log!(crate::app_log::Level::Warn, "files", "open_failed",
                        "reason" => crate::app_log::Value::Code(crate::app_log::classify(&e.to_string())));
                    continue;
                }
            };
            if !markdown_path(&path) {
                errors += 1;
                self.status = format!("{}: Choose a Markdown or text file", p.display());
                continue;
            }
            if let Some(id) = self
                .docs
                .iter()
                .find(|d| d.path.as_ref() == Some(&path))
                .map(|d| d.id)
            {
                self.select_existing(Some(id));
                let i = self.active_index().expect("matched an open tab");
                if let Err(e) = self.hydrate_tab(i) {
                    errors += 1;
                    self.status = e;
                    continue;
                }
                recent_changed |= remember && self.recent.remember(&path);
                if remember {
                    self.claim_unavailable(p, false);
                }
                continue;
            }
            match read_document(&path) {
                Ok(disk) if disk.source.is_some() && self.docs.iter().filter(|d| d.large.is_some()).count() >= MAX_LARGE_TABS => {
                    errors += 1;
                    self.status = LARGE_TAB_LIMIT.into();
                }
                Ok(disk) => {
                    recent_changed |= remember && self.recent.remember(&path);
                    self.tab_drag.cancel();
                    let id = self.next_id;
                    let continuous = self.continuous_preview && paths.len() == 1;
                    self.docs.push(Document::from_disk_with_continuous(id, path, disk, continuous));
                    self.next_id += 1;
                    self.select_existing(Some(id));
                    if remember {
                        self.claim_unavailable(p, true);
                    }
                }
                Err(e) => {
                    errors += 1;
                    self.status = format!("{}: {e}", path.display());
                    crate::app_log::app_log!(crate::app_log::Level::Warn, "files", "open_failed",
                        "reason" => crate::app_log::Value::Code(crate::app_log::classify(&e.to_string())));
                }
            }
        }
        crate::app_log::app_log!(if errors > 0 { crate::app_log::Level::Warn } else { crate::app_log::Level::Info }, "files", "open_batch",
            "requested" => crate::app_log::Value::Count(paths.len() as u64),
            "opened" => crate::app_log::Value::Count(self.docs.len().saturating_sub(opened_before) as u64),
            "failed" => crate::app_log::Value::Count(errors as u64));
        if errors > 1 {
            self.status = format!(
                "{errors} files could not be opened. Last error: {}",
                self.status
            );
        }
        self.search_index = None;
        if recent_changed {
            self.persist_recent();
        }
        self.sync_file_watch();
    }
    pub(crate) fn move_tab(&mut self, id: u64, to: usize) -> bool {
        let Some(from) = self.docs.iter().position(|doc| doc.id == id) else {
            return false;
        };
        if from == to || to >= self.docs.len() || self.docs[from].pinned != self.docs[to].pinned {
            return false;
        }
        let doc = self.docs.remove(from);
        self.docs.insert(to, doc);
        true
    }

    pub(crate) fn close(&mut self, i: usize) {
        if self.docs.get(i).is_some_and(Document::live_guarded){self.status="Resolve the unapplied Live Edit before closing.".into();return}
        let prior = self.active_id();
        if self.close_inner(i) {
            if self.active_id() != prior {
                self.hydrate_active();
            }
            self.persist_session();
        }
    }

    /// Complete a confirmed system Trash transaction without auto-saving or
    /// discarding a changed editor. IDs *and* paths come from the pre-dispatch
    /// snapshot; a replacement or newly opened document cannot be closed.
    pub(crate) fn close_trashed_clean_tabs(&mut self, affected:&[(u64,PathBuf)]) -> bool {
        let prior=self.active_id();
        let mut closed=false;
        let mut kept=false;
        for i in (0..self.docs.len()).rev(){
            let d=&self.docs[i];
            if !affected.iter().any(|(id,path)| d.id==*id&&d.path.as_ref()==Some(path)){continue}
            if d.dirty() || d.live_guarded(){
                // Defensive: the modal blocks normal input, but do not close
                // or write anything if another source transaction changed it.
                self.docs[i].disk_changed=true;
                if self.autosave { let _=self.auto_commit(i); }
                kept=true;
                continue
            }
            self.remove_draft_at(i);
            closed|=self.close_inner(i);
        }
        if closed {
            if self.active_id()!=prior{self.hydrate_active();}
            self.persist_session();
        }
        kept
    }

    fn close_inner(&mut self, i: usize) -> bool {
        if self.docs.get(i).is_none_or(Document::live_guarded) {return false;}
        self.before_tab_closed(i);
        if self.hovered_tab == Some(self.docs[i].id) {
            self.hovered_tab = None;
        }
        self.tab_drag.forget(self.docs[i].id);
        self.history.flush_document(&self.docs[i]);
        let closed = self.docs.remove(i);
        self.forget_residency(closed.id);
        self.history.forget(closed.id);
        if self.tab_rename.as_ref().is_some_and(|pending| pending.id() == closed.id) {
            self.tab_rename = None;
        }
        if self.tab_context.is_some_and(|(id, _)| id == closed.id) {
            self.tab_context = None;
        }
        self.image_handles.borrow_mut().clear();
        if self.active_id() == Some(closed.id) {
            let next = self.docs.get(i).or_else(|| self.docs.last()).map(|d| d.id);
            self.select_existing(next);
        }
        self.search_index = None;
        if self.docs.is_empty() {
            self.find_open = false;
            self.query = rune::TextEdit::new("");
        }
        self.sync_file_watch();
        true
    }
    // A pin guards against bulk actions, not an explicit close or window exit.
    // Filter before attempting autosave: preserving the tab must not write it.
    fn group_close_candidate(&self, selected: usize, right_only: bool, i: usize) -> bool {
        i != selected && (!right_only || i > selected) && !self.docs[i].pinned
    }
    pub(crate) fn can_close_group(&self, selected: usize, right_only: bool) -> bool {
        (0..self.docs.len()).any(|i| self.group_close_candidate(selected, right_only, i))
    }
    pub(crate) fn close_group(&mut self, selected: usize, right_only: bool) {
        let prior = self.active_id();
        let mut skipped = 0;
        let mut backup = None;
        let mut closed = false;
        let mut error = None;
        for i in (0..self.docs.len()).rev() {
            if !self.group_close_candidate(selected, right_only, i) {
                continue;
            }
            if self.docs[i].live_guarded() || (self.docs[i].dirty() && !(self.autosave && self.auto_commit(i))) {
                skipped += 1;
                continue;
            }
            match self.prepare_untitled_close(i, true) {
                Ok(path) => {
                    backup = path.or(backup);
                    closed |= self.close_inner(i);
                }
                Err(err) => {
                    skipped += 1;
                    error = Some(err);
                }
            }
        }
        if closed {
            self.persist_session();
        }
        self.status = if let Some(error) = error {
            format!("Kept {skipped} tab(s) open because their changes could not be safely closed: {error}")
        } else if skipped > 0 {
            format!("Kept {skipped} tab(s) with unsaved changes.")
        } else if let Some(path) = backup {
            format!("Closed drafts backed up in {}", path.parent().unwrap_or(&path).display())
        } else {
            String::new()
        };
        if closed && self.active_id() != prior {
            self.hydrate_active();
        }
    }
    #[cfg(not(test))]
    pub(crate) fn start_file_watch(&mut self, wake: rune::Waker) {
        if !std::env::var("NOMDER_FILE_WATCH").is_ok_and(|v| v == "0") {
            self.file_watch = file_watch::FileWatch::start(wake);
            self.sync_file_watch();
        }
    }

    pub(crate) fn sync_file_watch(&self) {
        if let Some(watch) = &self.file_watch {
            watch.set_paths(self.docs.iter().filter(|d| d.resident()).filter_map(|d| d.path.as_deref()));
        }
    }

    pub(crate) fn refresh_watched(&mut self, paths: &HashSet<PathBuf>) -> bool {
        !paths.is_empty() && self.refresh_inner(Refresh::Notice(paths))
    }

    pub(crate) fn refresh_polling_except(&mut self, paths: &HashSet<PathBuf>) -> bool {
        if paths.is_empty() {
            self.refresh(false)
        } else {
            self.refresh_inner(Refresh::Poll(paths))
        }
    }

    pub(crate) fn refresh(&mut self, force: bool) -> bool {
        if force && self.active_index().is_some_and(|i| !self.docs[i].resident()) {
            self.status.clear();
            self.hydrate_active();
            return true;
        }
        self.refresh_inner(if force {
            Refresh::Manual
        } else {
            Refresh::Periodic
        })
    }

    fn refresh_inner(&mut self, reason: Refresh<'_>) -> bool {
        let manual = matches!(reason, Refresh::Manual);
        let verify_contents = manual || matches!(reason, Refresh::Notice(_));
        let trigger = match reason {
            Refresh::Manual => "manual",
            Refresh::Notice(_) => "watch",
            Refresh::Periodic | Refresh::Poll(_) => "poll",
        };
        let mut changed = false;
        let mut large_tabs = self.docs.iter().filter(|d| d.large.is_some()).count();
        let active = self.active_id();
        for d in self.docs.iter_mut().filter(|d| d.resident()) {
            let Some(p) = &d.path else { continue };
            match reason {
                Refresh::Notice(paths) if !paths.contains(p) => continue,
                Refresh::Poll(deferred) if deferred.contains(p) => continue,
                _ => {}
            }
            let started = Instant::now();
            let is_active = active == Some(d.id);
            let old_rev = d.preview_revision;
            let old_bytes = d.large.as_ref().map_or(d.len, |r| r.source.len());
            let dirty = d.dirty();
            let guarded = d.live_guarded();
            let preedit = !manual && d.editor().preedit().is_some();
            let editing = dirty || guarded || preedit;
            let meta = fs::metadata(p).ok();
            if !verify_contents
                && !d.disk_changed
                && meta
                    .as_ref()
                    .is_some_and(|m| m.modified().ok() == d.modified && m.len() == d.len)
            {
                continue;
            }
            if !editing && d.large.is_none() && large_tabs >= MAX_LARGE_TABS
                && meta.as_ref().is_some_and(|m| m.len() > MAX_BYTES)
            {
                if !d.disk_changed || manual { self.status = LARGE_TAB_LIMIT.into(); }
                changed |= !d.disk_changed || manual;
                d.disk_changed = true;
                let failure_key = ("large_tab_limit", is_active);
                if d.last_refresh_failure != Some(failure_key) || manual {
                    d.last_refresh_failure = Some(failure_key);
                    reload_anchor::log_disk_refresh(
                        trigger,
                        reload_anchor::preview_tier(d),
                        "large_tab_limit",
                        is_active,
                        old_rev,
                        d.preview_revision,
                        old_bytes,
                        meta.as_ref().map_or(old_bytes, |m| m.len()),
                        started.elapsed().as_millis() as u64,
                    );
                }
                continue;
            }
            let result = if editing {
                read_disk(p)
            } else {
                read_document(p)
            };
            match result {
                Ok(disk) => {
                    let new_bytes = disk.source.as_ref().map_or(disk.len, |s| s.len());
                    let differs = match (&disk.source, &d.large) {
                        (Some(source), Some(reader)) =>
                            !source.same_snapshot(&reader.source)
                                || (manual && (reader.index_error.is_some()
                                    || (self.continuous_preview && is_active))),
                        (None, None) => disk.text != d.disk_source() || disk.bom != d.bom,
                        _ => true,
                    };
                    if editing {
                        // Once local edits and a different disk version coexist,
                        // identical old bytes don't grant permission to write back.
                        let conflicted = d.has_disk_conflict() || differs;
                        changed |= conflicted != d.disk_changed;
                        if conflicted && !d.disk_changed && self.autosave && dirty {
                            d.autosave_due = Some(Instant::now());
                        }
                        if conflicted && !d.disk_changed { d.pin_live_composition_before_disk_change(); }
                        d.disk_changed = conflicted;
                        if conflicted {
                            let outcome = if preedit {
                                "preedit_deferred"
                            } else if guarded && !dirty {
                                "guarded_live"
                            } else {
                                "conflict_dirty"
                            };
                            let failure_key = (outcome, is_active);
                            if d.last_refresh_failure != Some(failure_key) || manual {
                                d.last_refresh_failure = Some(failure_key);
                                reload_anchor::log_disk_refresh(
                                    trigger,
                                    reload_anchor::preview_tier(d),
                                    outcome,
                                    is_active,
                                    old_rev,
                                    d.preview_revision,
                                    old_bytes,
                                    new_bytes,
                                    started.elapsed().as_millis() as u64,
                                );
                            }
                        } else {
                            d.last_refresh_failure = None;
                        }
                        continue;
                    }
                    changed |= d.disk_changed;
                    if differs {
                        let was_large = d.large.is_some();
                        let is_large = disk.source.is_some();
                        if is_large && !was_large && large_tabs >= MAX_LARGE_TABS {
                            self.status = LARGE_TAB_LIMIT.into();
                            changed |= !d.disk_changed || manual;
                            d.disk_changed = true;
                            let failure_key = ("large_tab_limit", is_active);
                            if d.last_refresh_failure != Some(failure_key) || manual {
                                d.last_refresh_failure = Some(failure_key);
                                reload_anchor::log_disk_refresh(
                                    trigger,
                                    reload_anchor::preview_tier(d),
                                    "large_tab_limit",
                                    is_active,
                                    old_rev,
                                    d.preview_revision,
                                    old_bytes,
                                    new_bytes,
                                    started.elapsed().as_millis() as u64,
                                );
                            }
                            continue;
                        }
                        large_tabs = large_tabs + usize::from(is_large) - usize::from(was_large);
                        d.continuous_requested = self.continuous_preview && is_active;
                        self.history.external(d, &disk);
                        if manual {
                            d.replace_disk(disk);
                        } else {
                            d.replace_disk_preserving_position_for(disk, is_active);
                        }
                        reload_anchor::log_disk_refresh(
                            trigger,
                            reload_anchor::preview_tier(d),
                            "reloaded_clean",
                            is_active,
                            old_rev,
                            d.preview_revision,
                            old_bytes,
                            new_bytes,
                            started.elapsed().as_millis() as u64,
                        );
                        changed = true;
                    } else {
                        d.modified = disk.modified;
                        d.len = disk.len;
                        d.bom = disk.bom;
                        d.disk_changed = false;
                        d.last_refresh_failure = None;
                        d.reading_position.pre_error_anchor = None;
                        reload_anchor::log_disk_refresh(
                            trigger,
                            reload_anchor::preview_tier(d),
                            "unchanged",
                            is_active,
                            old_rev,
                            d.preview_revision,
                            old_bytes,
                            new_bytes,
                            started.elapsed().as_millis() as u64,
                        );
                    }
                }
                Err(_) if editing => {
                    changed |= !d.disk_changed;
                    if !d.disk_changed && self.autosave && dirty {
                        d.autosave_due = Some(Instant::now());
                    }
                    d.disk_changed = true;
                    let failure_key = ("unreadable_kept_last", is_active);
                    if d.last_refresh_failure != Some(failure_key) || manual {
                        d.last_refresh_failure = Some(failure_key);
                        reload_anchor::log_disk_refresh(
                            trigger,
                            reload_anchor::preview_tier(d),
                            "unreadable_kept_last",
                            is_active,
                            old_rev,
                            d.preview_revision,
                            old_bytes,
                            old_bytes,
                            started.elapsed().as_millis() as u64,
                        );
                    }
                }
                Err(err) => {
                    if manual {
                        self.status = format!("Unable to reload {}: {err}", p.display());
                    }
                    // Preserve the pre-error reading anchor so a later recreation
                    // can restore where the reader was before the file vanished.
                    if d.reading_position.pre_error_anchor.is_none() {
                        let anchor = d
                            .reading_position
                            .pending_reload
                            .as_ref()
                            .map(|p| p.captured.clone())
                            .unwrap_or_else(|| reload_anchor::capture(d));
                        if anchor.kind != reload_anchor::CaptureKind::None {
                            d.reading_position.pre_error_anchor = Some(anchor);
                        }
                    }
                    // Keep the last good copy across a delete, partial write or
                    // invalid encoding. A later successful refresh clears this.
                    changed |= !d.disk_changed || manual;
                    d.disk_changed = true;
                    let failure_key = ("unreadable_kept_last", is_active);
                    if d.last_refresh_failure != Some(failure_key) || manual {
                        d.last_refresh_failure = Some(failure_key);
                        reload_anchor::log_disk_refresh(
                            trigger,
                            reload_anchor::preview_tier(d),
                            "unreadable_kept_last",
                            is_active,
                            old_rev,
                            d.preview_revision,
                            old_bytes,
                            old_bytes,
                            started.elapsed().as_millis() as u64,
                        );
                    }
                }
            }
        }
        if changed || manual {
            self.search_index = None;
            self.image_handles.borrow_mut().clear();
        }
        if manual {
            self.remote_images.borrow_mut().clear();
        }
        changed
    }

    /// Progress pending live-reload restores: load target pages for >16 MiB
    /// paged files once indexed, and drive viewport restoration for the active
    /// Preview/Split tab even when layout extent did not trigger a scroll event.
    pub(crate) fn poll_reload_restore(&mut self, tx: &mut rune::Tx) -> bool {
        let mut changed = false;
        let active_id = self.active_id();
        for d in &mut self.docs {
            let Some(pending) = d.reading_position.pending_reload.as_ref() else {
                continue;
            };
            if !pending.target_page_pending {
                continue;
            }
            let target_byte = pending.target_byte;
            let Some(reader) = d.large.as_ref() else {
                if let Some(p) = d.reading_position.pending_reload.as_mut() {
                    p.target_page_pending = false;
                }
                continue;
            };
            let target_page = reader
                .pages
                .iter()
                .position(|page| page.start <= target_byte && target_byte < page.end)
                .or_else(|| {
                    if reader.worker.is_none() {
                        Some(
                            reader
                                .pages
                                .partition_point(|page| page.start <= target_byte)
                                .saturating_sub(1),
                        )
                    } else {
                        None
                    }
                });
            if let Some(index) = target_page {
                if reader.current != index {
                    if d.load_reader_page(index).is_ok() {
                        if let Some(p) = d.reading_position.pending_reload.as_mut() {
                            p.target_revision = d.preview_revision;
                            p.target_page_pending = false;
                        }
                        changed = true;
                        tx.wake_after(std::time::Duration::from_millis(16));
                    } else if let Some(p) = d.reading_position.pending_reload.take() {
                        reload_anchor::log_preview_reload_anchor(
                            p.captured.kind,
                            p.method,
                            reload_anchor::RestoreOutcome::NotObserved,
                            reload_anchor::preview_tier(d),
                            active_id == Some(d.id),
                            p.captured.old_byte,
                            p.target_byte,
                            p.reload_started_at.elapsed().as_millis() as u64,
                        );
                    }
                } else if let Some(p) = d.reading_position.pending_reload.as_mut() {
                    p.target_page_pending = false;
                }
            }
        }

        if let Some(d) = self.active_doc().filter(|d| d.mode.preview())
            && let Some(pending) = d.reading_position.pending_reload.as_ref()
            && !pending.target_page_pending
            && !(self.continuous_preview && d.reading_position.resume_continuous)
        {
            let id = d.id;
            let revision = pending.target_revision;
            tx.read_scroll_offset(format!("scroll-{id}"), move |s: &mut State, pos, tx| {
                tx.live_only();
                let Some(d) = s.active_doc_mut().filter(|d| {
                    d.id == id
                        && d.mode.preview()
                        && d.preview_revision == revision
                        && d.reading_position
                            .pending_reload
                            .as_ref()
                            .is_some_and(|p| !p.target_page_pending && p.target_revision == revision)
                }) else {
                    return;
                };
                if let Some(pos) = pos {
                    crate::ui::reading_position::try_apply_reload_restore(d, pos, tx);
                }
            });
        }
        changed
    }
}

#[derive(Clone, Copy)]
enum Refresh<'a> {
    Manual,
    Periodic,
    Poll(&'a HashSet<PathBuf>),
    Notice(&'a HashSet<PathBuf>),
}
