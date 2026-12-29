//! Available View Modes (#82): map app modes to the persisted preference,
//! keep ordinary entries from reopening hidden modes, and fall back safely.
use super::{Document, Mode, State};
use nomder_core::view_modes::{Available, ViewMode};
use rune::Tx;

thread_local! {
    // The active tab fell back to an editing mode while Settings was open; closing
    // Settings returns keyboard focus to that editing surface (#82). Thread-local so
    // the State record stays within its architecture ceiling.
    static VIEW_MODE_REFOCUS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl State {
    #[cfg(test)]
    pub(crate) fn view_mode_refocus(&self) -> bool {
        VIEW_MODE_REFOCUS.with(|flag| flag.get())
    }

    pub(crate) fn take_view_mode_refocus(&mut self) -> bool {
        VIEW_MODE_REFOCUS.with(|flag| flag.replace(false))
    }
}

pub(crate) fn to_view(mode: Mode) -> ViewMode {
    match mode {
        Mode::Editor => ViewMode::Source,
        Mode::Live => ViewMode::Live,
        Mode::Split => ViewMode::Split,
        Mode::Preview => ViewMode::Preview,
    }
}

pub(crate) fn from_view(mode: ViewMode) -> Mode {
    match mode {
        ViewMode::Source => Mode::Editor,
        ViewMode::Live => Mode::Live,
        ViewMode::Split => Mode::Split,
        ViewMode::Preview => Mode::Preview,
    }
}

impl State {
    pub(crate) fn available_modes(&self) -> Available {
        self.view_modes.current()
    }

    /// Whether the ordinary switcher entry for `mode` is shown.
    pub(crate) fn mode_available(&self, mode: Mode) -> bool {
        self.available_modes().enabled(to_view(mode))
    }

    /// Deterministic enabled replacement for an unavailable mode.
    pub(crate) fn fallback_mode(&self, mode: Mode) -> Mode {
        from_view(self.available_modes().resolve(to_view(mode)))
    }

    /// The mode a document ends up in: its own if available, the explicit
    /// Source safety escape if active, and otherwise the deterministic fallback.
    /// Large read-only files only have Preview.
    fn settled_mode(&self, d: &Document) -> Mode {
        if d.large.is_some() || self.mode_available(d.mode) {
            return d.mode;
        }
        if d.mode == Mode::Editor && (self.source_escape.contains(&d.id) || d.live_source_fallback)
        {
            return Mode::Editor;
        }
        let mut target = self.fallback_mode(d.mode);
        // A sleeping tab has not loaded its body yet, so Live support is unknown;
        // it is re-checked by `enforce_view_modes_if_needed` once hydrated.
        if target == Mode::Live && d.resident() && !d.supports_live() {
            // Live cannot host this document; prefer Source, then Split, then Preview.
            let available = self.available_modes();
            target = [Mode::Editor, Mode::Split, Mode::Preview]
                .into_iter()
                .find(|m| available.enabled(to_view(*m)))
                .unwrap_or(Mode::Preview);
        }
        target
    }

    fn mode_blocked_by_input(d: &Document) -> bool {
        d.live_guarded() || (d.resident() && d.editor().is_composing())
    }

    /// Apply availability to every open tab without touching source bytes,
    /// selection, dirty state, undo history or recovery data: only `sync_mode`
    /// changes, exactly as an ordinary view switch does.
    pub(crate) fn enforce_view_modes(&mut self) {
        let mut pending = false;
        let active = self.active_id();
        let active_before = self
            .docs
            .iter()
            .find(|d| Some(d.id) == active)
            .map(|d| d.mode);
        let mut switched = 0usize;
        let mut dormant_switched = 0usize;
        for i in 0..self.docs.len() {
            let d = &self.docs[i];
            if d.mode != Mode::Editor || self.mode_available(Mode::Editor) {
                self.source_escape.remove(&d.id);
                self.docs[i].live_source_fallback = false;
            }
            let target = self.settled_mode(&self.docs[i]);
            let d = &mut self.docs[i];
            if target == d.mode {
                continue;
            }
            if Self::mode_blocked_by_input(d) {
                pending = true;
                continue;
            }
            d.sync_mode(target);
            switched += 1;
            if !d.resident() {
                dormant_switched += 1;
            }
        }
        self.view_mode_fallback_pending = pending;
        let active_after = self
            .docs
            .iter()
            .find(|d| Some(d.id) == active)
            .map(|d| d.mode);
        // The fallback ran while Settings held keyboard focus. When Settings closes,
        // return focus to the editing surface the active tab fell back into (#82).
        if self.settings.is_open()
            && active_before != active_after
            && active_after.is_some_and(Mode::editor)
        {
            VIEW_MODE_REFOCUS.with(|flag| flag.set(true));
        }
        if switched > 0 || pending {
            crate::app_log::app_log!(crate::app_log::Level::Info, "view_modes", "availability_fallback",
                "tabs" => crate::app_log::Value::Count(self.docs.len() as u64),
                "switched" => crate::app_log::Value::Count(switched as u64),
                "dormant_switched" => crate::app_log::Value::Count(dormant_switched as u64),
                "deferred" => crate::app_log::Value::Flag(pending),
                "refocus_on_settings_close" => crate::app_log::Value::Flag(VIEW_MODE_REFOCUS.with(|flag| flag.get())));
        }
        if pending {
            self.status = "Finish the current input before switching views.".into();
        }
    }

    /// Periodic check: tabs hydrated, opened or restored after startup may still
    /// carry a hidden mode, and deferred fallbacks retry once input finishes.
    pub(crate) fn enforce_view_modes_if_needed(&mut self) -> bool {
        let needed = self.view_mode_fallback_pending
            || self.docs.iter().any(|d| self.settled_mode(d) != d.mode);
        if !needed {
            return false;
        }
        let before: Vec<Mode> = self.docs.iter().map(|d| d.mode).collect();
        self.enforce_view_modes();
        before != self.docs.iter().map(|d| d.mode).collect::<Vec<_>>()
    }

    /// Settings toggle. Returns false when the last enabled mode would be disabled.
    pub(crate) fn set_view_mode_available(&mut self, mode: ViewMode, on: bool) -> bool {
        // #191: Intent -> Validate -> ApplyEffect -> PersistOutcome through the
        // shared settings pipeline and the unchanged view-modes-v1 store.
        use nomder_core::settings_pref::{self, PersistOutcome, ViewModeApply};
        let report = match settings_pref::apply_view_mode(&mut self.view_modes, mode, on) {
            ViewModeApply::Rejected(_) => return false,
            ViewModeApply::Applied(report) => report,
        };
        let result = report.result;
        crate::app_log::app_log!(
            match result.outcome {
                PersistOutcome::Failed => crate::app_log::Level::Warn,
                _ => crate::app_log::Level::Info,
            },
            "settings_pref",
            "persist",
            "domain" => crate::app_log::Value::Code(result.domain.id()),
            "key" => crate::app_log::Value::Code(settings_pref::view_mode_key(mode).id()),
            "outcome" => crate::app_log::Value::Code(result.outcome.code()),
            "version" => crate::app_log::Value::Count(result.domain_version),
        );
        if result.outcome == PersistOutcome::Failed {
            let error = report.persist_error.as_deref().unwrap_or("write failed");
            self.status = format!("Could not save available view modes: {error}");
        }
        self.enforce_view_modes();
        true
    }

    /// Ordinary mode request (switcher, shortcuts, menus, implicit switches such
    /// as Find or new tabs). Hidden modes are replaced by the fallback.
    pub(crate) fn request_mode(&mut self, mode: Mode, tx: &mut Tx) {
        let large = self.active_doc().is_some_and(|d| d.large.is_some());
        let mode = if large || self.mode_available(mode) {
            mode
        } else {
            self.fallback_mode(mode)
        };
        if let Some(id) = self.active_doc().map(|d| d.id) {
            // Leaving the temporary Source escape (or choosing Source normally) ends it.
            if mode != Mode::Editor || self.mode_available(Mode::Editor) {
                self.source_escape.remove(&id);
            }
        }
        self.set_mode(mode, tx);
    }

    /// Explicit Live Edit "Open in Source" safety path. Works even when the
    /// ordinary Source Editor entry is hidden; it is temporary and does not
    /// change the preference.
    pub(crate) fn open_in_source(&mut self, tx: &mut Tx) {
        if let Some(id) = self.active_doc().map(|d| d.id)
            && !self.mode_available(Mode::Editor)
        {
            self.source_escape.insert(id);
        }
        self.set_mode(Mode::Editor, tx);
    }
}
