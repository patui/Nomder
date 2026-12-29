//! Bounded tab residency (Active / Hot / Parked) and foreground-priority resource scheduling (#179).
//!
//! Budget covers background preview buffers and non-canonical derived caches,
//! not a whole-process RAM cap. Canonical Markdown bytes, tab order, pinned/dirty
//! state, reading anchors, selection, and undo/recovery are always preserved.
use super::{
    Document, LARGE_TAB_LIMIT, MAX_LARGE_TABS, Mode, State,
    session::saved_reading,
};
use crate::{
    app_log::{Level, Value, app_log},
    state_slots::{Slot, StateSlots},
};
use nomder_core::files::{markdown_path, read_document};
use std::{
    collections::HashMap,
    fs,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime},
};

/// Maximum number of non-protected hot background tabs kept resident alongside the active tab.
pub(crate) const HOT_DOCUMENTS: usize = 4;
/// Soft byte budget for resident background tab bodies (64 MiB).
pub(crate) const HOT_BYTES: usize = 64 * 1024 * 1024;
/// Soft byte budget for non-canonical regenerable derived caches across background tabs (16 MiB).
pub(crate) const DERIVED_CACHE_BYTES: usize = 16 * 1024 * 1024;
/// Synchronous wake safety bound for full park (512 KiB).
pub(crate) const MAX_SAFE_PREVIEW: usize = 512 * 1024;
/// Cap on background large-file index polls per UI tick so foreground always runs first.
const MAX_BG_INDEX_POLLS_PER_TICK: usize = 2;

/// Explicit residency tier for a tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResidencyTier {
    Active,
    Hot,
    Parked,
}

/// Why a resident tab is protected from full parking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProtectionReason {
    Active,
    Dirty,
    Pinned,
    Untitled,
    UndoHistory,
    ActiveDialog,
    Renaming,
    PreviewMounted,
    EditorSession,
    DiskChanged,
    DraftOrAutosave,
    TooLarge,
    MediaOrAsync,
    UnsettledAnchor,
}

/// Kind of cancellable background work owned by a tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum WorkKind {
    Index,
    Find,
    Viewport,
}

impl WorkKind {
    fn code(self) -> &'static str {
        match self {
            Self::Index => "index",
            Self::Find => "find",
            Self::Viewport => "viewport",
        }
    }
}

/// Ownership token binding background work to a specific `(tab_id, revision, generation)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WorkTicket {
    pub(crate) tab_id: u64,
    pub(crate) kind: WorkKind,
    pub(crate) revision: u64,
    pub(crate) generation: u64,
}

/// Reason a completed background callback was rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StaleReason {
    TabClosed,
    TabNotResident,
    TabInactive,
    RevisionMismatch,
    Superseded,
    Cancelled,
}

impl StaleReason {
    fn code(self) -> &'static str {
        match self {
            Self::TabClosed => "tab_closed",
            Self::TabNotResident => "tab_not_resident",
            Self::TabInactive => "tab_inactive",
            Self::RevisionMismatch => "revision_mismatch",
            Self::Superseded => "superseded",
            Self::Cancelled => "cancelled",
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct ParkedSnapshot {
    anchor: usize,
    focus: usize,
    modified: Option<SystemTime>,
    len: u64,
}

struct ActiveWork {
    ticket: WorkTicket,
    stop: Arc<AtomicBool>,
    foreground_only: bool,
}

/// Bounded scheduler telemetry and per-tab parked/work metadata stored in `StateSlots`.
#[derive(Default)]
pub(crate) struct ResidencyScheduler {
    parked: HashMap<u64, ParkedSnapshot>,
    work: HashMap<(u64, WorkKind), ActiveWork>,
    next_generation: u64,
    bg_index_cursor: usize,
    pub(crate) parked_count_total: u64,
    pub(crate) hydrated_count_total: u64,
    pub(crate) external_updates_total: u64,
    pub(crate) derived_trims_total: u64,
    pub(crate) cancelled_jobs_total: u64,
    pub(crate) rejected_callbacks_total: u64,
}

static SCHEDULER: Slot<ResidencyScheduler> = Slot::new_untracked_mut();

pub(crate) fn register_slots(slots: &mut StateSlots) {
    slots.register(&SCHEDULER, ResidencyScheduler::default());
}

#[derive(Default)]
pub(crate) struct Residency {
    pending: bool,
    saves: HashMap<u64, usize>,
}

#[derive(Default)]
pub(super) struct DocumentResidency {
    pub(super) seq: u64,
    pub(super) preview_mounted: bool,
    pub(super) was_editor: bool,
}

/// Compute a canonical revision token for a document combining preview & editor revisions.
pub(crate) fn canonical_revision(d: &Document) -> u64 {
    let edit_rev = if d.resident() {
        d.editor().content_revision()
    } else {
        0
    };
    d.preview_revision.wrapping_add(edit_rev.wrapping_mul(0x9e37_79b9))
}

fn clamp_char_boundary(text: &str, pos: usize) -> usize {
    let mut p = pos.min(text.len());
    while p > 0 && !text.is_char_boundary(p) {
        p -= 1;
    }
    p
}

impl State {
    pub(crate) fn residency_scheduler(&self) -> &ResidencyScheduler {
        self.slots.peek(&SCHEDULER)
    }

    fn scheduler_mut(&mut self) -> &mut ResidencyScheduler {
        self.slots.poll_mut(&SCHEDULER)
    }

    pub(crate) fn tab_residency_tier(&self, id: u64) -> Option<ResidencyTier> {
        let d = self.docs.iter().find(|d| d.id == id)?;
        if !d.resident() {
            Some(ResidencyTier::Parked)
        } else if self.active_id() == Some(id) {
            Some(ResidencyTier::Active)
        } else {
            Some(ResidencyTier::Hot)
        }
    }

    pub(crate) fn tab_protection_reason(&self, id: u64) -> Option<ProtectionReason> {
        let d = self.docs.iter().find(|d| d.id == id)?;
        if !d.resident() {
            return None;
        }
        let active = self.active_id();
        let renaming = self.tab_rename.as_ref().map(|p| p.id());
        protection_reason(d, active, renaming, self.residency.saves.contains_key(&d.id))
    }

    pub(super) fn touch_resident(&mut self, id: u64, generation: u64) {
        if let Some(d) = self.docs.iter_mut().find(|d| d.id == id) {
            d.residency.seq = generation;
            self.residency.pending = true;
        }
    }

    pub(crate) fn note_preview_mount(&mut self, id: u64, mounted: bool) {
        if let Some(d) = self.docs.iter_mut().find(|d| d.id == id) {
            d.residency.preview_mounted = mounted;
            if !mounted {
                self.residency.pending = true;
            }
        }
    }

    pub(crate) fn file_picker_is_open(&self) -> bool {
        self.open_picker_pending.open_pending() || !self.residency.saves.is_empty()
    }

    pub(super) fn hold_save_dialog(&mut self, id: u64) {
        *self.residency.saves.entry(id).or_default() += 1;
    }

    pub(super) fn release_save_dialog(&mut self, id: u64) {
        if let Some(n) = self.residency.saves.get_mut(&id) {
            *n -= 1;
            if *n == 0 {
                self.residency.saves.remove(&id);
            }
            self.residency.pending = true;
        }
    }

    pub(super) fn forget_residency(&mut self, id: u64) {
        self.residency.saves.remove(&id);
        self.cancel_tab_work(id, "tab_closed");
        self.scheduler_mut().parked.remove(&id);
    }

    /// Issue a cancellable ownership ticket bound to `(tab_id, canonical_revision)`.
    /// Any superseded work of the same kind on this tab is cancelled immediately.
    pub(crate) fn schedule_work(
        &mut self,
        tab_id: u64,
        kind: WorkKind,
        foreground_only: bool,
    ) -> Option<(WorkTicket, Arc<AtomicBool>)> {
        let rev = self.docs.iter().find(|d| d.id == tab_id && d.resident()).map(canonical_revision)?;
        let sched = self.scheduler_mut();
        if let Some(prev) = sched.work.remove(&(tab_id, kind)) {
            prev.stop.store(true, Ordering::Relaxed);
            sched.cancelled_jobs_total += 1;
            app_log!(Level::Info, "residency", "work_cancelled",
                "kind" => Value::Code(kind.code()),
                "tab_id" => Value::Count(tab_id),
                "revision" => Value::Count(prev.ticket.revision),
                "generation" => Value::Count(prev.ticket.generation),
                "reason" => Value::Code("superseded"));
        }
        sched.next_generation = sched.next_generation.wrapping_add(1);
        let ticket = WorkTicket { tab_id, kind, revision: rev, generation: sched.next_generation };
        let stop = Arc::new(AtomicBool::new(false));
        sched.work.insert((tab_id, kind), ActiveWork {
            ticket,
            stop: Arc::clone(&stop),
            foreground_only,
        });
        Some((ticket, stop))
    }

    /// Validate `(tab_id, revision, generation)` ownership before applying a completed callback.
    pub(crate) fn accept_work(
        &mut self,
        ticket: WorkTicket,
        foreground_only: bool,
        complete: bool,
    ) -> Result<(), StaleReason> {
        let doc = self.docs.iter().find(|d| d.id == ticket.tab_id);
        let reason = match doc {
            None => Some(StaleReason::TabClosed),
            Some(d) if !d.resident() => Some(StaleReason::TabNotResident),
            Some(_) if foreground_only && self.active_id() != Some(ticket.tab_id) => {
                Some(StaleReason::TabInactive)
            }
            Some(d) => {
                let current_rev = canonical_revision(d);
                let sched = self.scheduler_mut();
                match sched.work.get(&(ticket.tab_id, ticket.kind)) {
                    None => Some(StaleReason::Cancelled),
                    Some(active) if active.ticket.generation != ticket.generation => {
                        Some(StaleReason::Superseded)
                    }
                    Some(active) if active.stop.load(Ordering::Relaxed) => {
                        Some(StaleReason::Cancelled)
                    }
                    Some(_) if current_rev != ticket.revision => {
                        Some(StaleReason::RevisionMismatch)
                    }
                    Some(_) => {
                        if complete {
                            sched.work.remove(&(ticket.tab_id, ticket.kind));
                        }
                        None
                    }
                }
            }
        };
        if let Some(reason) = reason {
            let sched = self.scheduler_mut();
            sched.rejected_callbacks_total += 1;
            app_log!(Level::Info, "residency", "work_rejected",
                "kind" => Value::Code(ticket.kind.code()),
                "tab_id" => Value::Count(ticket.tab_id),
                "revision" => Value::Count(ticket.revision),
                "generation" => Value::Count(ticket.generation),
                "reason" => Value::Code(reason.code()));
            return Err(reason);
        }
        Ok(())
    }

    pub(super) fn cancel_foreground_work(&mut self, tab_id: u64, reason: &'static str) {
        let sched = self.scheduler_mut();
        let keys: Vec<_> = sched
            .work
            .iter()
            .filter(|((id, _), w)| *id == tab_id && w.foreground_only)
            .map(|(k, _)| *k)
            .collect();
        for key in keys {
            if let Some(active) = sched.work.remove(&key) {
                active.stop.store(true, Ordering::Relaxed);
                sched.cancelled_jobs_total += 1;
                app_log!(Level::Info, "residency", "work_cancelled",
                    "kind" => Value::Code(active.ticket.kind.code()),
                    "tab_id" => Value::Count(tab_id),
                    "revision" => Value::Count(active.ticket.revision),
                    "generation" => Value::Count(active.ticket.generation),
                    "reason" => Value::Code(reason));
            }
        }
    }

    pub(super) fn cancel_tab_work(&mut self, tab_id: u64, reason: &'static str) {
        let sched = self.scheduler_mut();
        let keys: Vec<_> = sched
            .work
            .keys()
            .filter(|(id, _)| *id == tab_id)
            .copied()
            .collect();
        for key in keys {
            if let Some(active) = sched.work.remove(&key) {
                active.stop.store(true, Ordering::Relaxed);
                sched.cancelled_jobs_total += 1;
                app_log!(Level::Info, "residency", "work_cancelled",
                    "kind" => Value::Code(active.ticket.kind.code()),
                    "tab_id" => Value::Count(tab_id),
                    "revision" => Value::Count(active.ticket.revision),
                    "generation" => Value::Count(active.ticket.generation),
                    "reason" => Value::Code(reason));
            }
        }
    }

    /// Foreground-first polling for large-file index workers: always services the
    /// active tab before up to `MAX_BG_INDEX_POLLS_PER_TICK` background tabs.
    pub(crate) fn poll_large_indexes(&mut self, tx: &mut rune::Tx) -> bool {
        let mut changed = false;
        let mut any_running = false;
        let active_idx = self.active_index();
        if let Some(i) = active_idx
            && let Some(r) = self.docs.get_mut(i).and_then(|d| d.large.as_mut())
        {
            match r.poll_index() {
                Ok(update) => changed |= update,
                Err(error) => {
                    self.status = error;
                    changed = true;
                }
            }
            any_running |= r.worker.is_some();
        }
        let len = self.docs.len();
        if len > 0 {
            let start = self.residency_scheduler().bg_index_cursor % len;
            let mut polled = 0usize;
            let mut visited = 0usize;
            while visited < len && polled < MAX_BG_INDEX_POLLS_PER_TICK {
                let idx = (start + visited) % len;
                visited += 1;
                if Some(idx) == active_idx {
                    continue;
                }
                if let Some(r) = self.docs[idx].large.as_mut()
                    && r.worker.is_some()
                {
                    match r.poll_index() {
                        Ok(update) => changed |= update,
                        Err(_) => {
                            // Background tab index error is stored on r.index_error;
                            // never clobber the active foreground tab's status line.
                        }
                    }
                    any_running |= r.worker.is_some();
                    polled += 1;
                }
            }
            self.scheduler_mut().bg_index_cursor = (start + visited) % len;
            if !any_running {
                any_running = self
                    .docs
                    .iter()
                    .any(|d| d.large.as_ref().is_some_and(|r| r.worker.is_some()));
            }
        }
        if any_running {
            tx.wake_after(Duration::from_millis(30));
        }
        changed
    }

    pub(crate) fn poll_residency(&mut self) -> bool {
        // Tabs hydrated or opened after startup may still carry a hidden mode (#82).
        let modes_changed = self.enforce_view_modes_if_needed();
        if self.pending_close.is_some() || !std::mem::take(&mut self.residency.pending) {
            return modes_changed;
        }
        let parked = self.trim_background(HOT_DOCUMENTS, HOT_BYTES);
        let trimmed = self.trim_derived_caches(DERIVED_CACHE_BYTES);
        parked | trimmed | modes_changed
    }

    /// Hydrate only a tab explicitly selected/opened or needed by an explicit
    /// command such as Rename. An I/O failure leaves metadata intact and never
    /// marks the parked tab as available.
    pub(super) fn hydrate_tab(&mut self, i: usize) -> Result<(), String> {
        let d = self.docs.get(i).ok_or("Tab was closed.")?;
        if d.resident() {
            return Ok(());
        }
        let doc_id = d.id;
        let path = d.path.as_deref().ok_or("A sleeping tab requires a file.")?;
        let resolved = if d.resolve_on_activate {
            let resolved = fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))?;
            if !markdown_path(&resolved) {
                return Err(format!("{}: Choose a Markdown or text file", path.display()));
            }
            if resolved.as_path() != path
                && self
                    .docs
                    .iter()
                    .enumerate()
                    .any(|(j, doc)| j != i && doc.path.as_ref() == Some(&resolved))
            {
                return Err("This file is already open in another tab.".into());
            }
            Some(resolved)
        } else {
            None
        };
        let disk = match read_document(resolved.as_deref().unwrap_or(path)) {
            Ok(disk) => disk,
            Err(e) => {
                app_log!(Level::Warn, "residency", "residency_transition",
                    "to" => Value::Code("parked"),
                    "reason" => Value::Code("hydrate_failed"),
                    "tab_id" => Value::Count(doc_id),
                    "revision" => Value::Count(self.docs[i].preview_revision));
                return Err(format!("{}: {e}", path.display()));
            }
        };
        if disk.source.is_some()
            && self.docs.iter().filter(|d| d.large.is_some()).count() >= MAX_LARGE_TABS
        {
            return Err(LARGE_TAB_LIMIT.to_owned());
        }
        let is_active = self.active_id() == Some(doc_id);
        let wants_continuous = self.continuous_preview && is_active;
        let parked_snap = self.scheduler_mut().parked.remove(&doc_id);
        let external_change = parked_snap
            .is_some_and(|s| s.modified != disk.modified || s.len != disk.len);
        let bytes = disk.len;
        let doc = &mut self.docs[i];
        doc.continuous_requested = wants_continuous;
        if let Some(resolved) = resolved {
            doc.path = Some(resolved);
            doc.resolve_on_activate = false;
        }
        doc.hydrate(disk);
        if doc.editable()
            && let Some(snap) = parked_snap
        {
            let text_len = doc.editor().text.len();
            if !external_change {
                let a = clamp_char_boundary(&doc.editor().text, snap.anchor);
                let f = clamp_char_boundary(&doc.editor().text, snap.focus);
                doc.editor_mut().set_selection(a, f);
            } else {
                let f = clamp_char_boundary(&doc.editor().text, snap.focus.min(text_len));
                doc.editor_mut().set_caret(f);
            }
        }
        let rev = canonical_revision(&self.docs[i]);
        let (hot_tabs, parked_tabs) = self.residency_counts();
        {
            let sched = self.scheduler_mut();
            sched.hydrated_count_total += 1;
            if external_change {
                sched.external_updates_total += 1;
            }
        }
        if external_change && is_active {
            self.status = "Reloaded external disk changes.".into();
        }
        app_log!(Level::Info, "residency", "residency_transition",
            "to" => Value::Code("hydrated"),
            "reason" => Value::Code(if external_change { "external_change" } else { "activate" }),
            "tab_id" => Value::Count(doc_id),
            "revision" => Value::Count(rev),
            "bytes" => Value::Count(bytes),
            "hot_tabs" => Value::Count(hot_tabs as u64),
            "parked_tabs" => Value::Count(parked_tabs as u64));
        self.sync_file_watch();
        Ok(())
    }

    pub(super) fn trim_background(&mut self, count_limit: usize, byte_limit: usize) -> bool {
        let active = self.active_id();
        let renaming = self.tab_rename.as_ref().map(|pending| pending.id());
        let mut optional = self
            .docs
            .iter()
            .enumerate()
            .filter_map(|(i, d)| {
                (d.resident()
                    && protection_reason(
                        d,
                        active,
                        renaming,
                        self.residency.saves.contains_key(&d.id),
                    )
                    .is_none())
                .then(|| (i, d.residency.seq, d.estimated_body_bytes()))
            })
            .collect::<Vec<_>>();
        optional.sort_unstable_by_key(|&(i, seq, _)| (seq, self.docs[i].id));
        let mut count = optional.len();
        let mut bytes = optional.iter().map(|&(_, _, bytes)| bytes).sum::<usize>();
        let mut changed = false;
        for (i, _, estimate) in optional {
            if count <= count_limit && bytes <= byte_limit {
                break;
            }
            let reason = if count > count_limit { "budget_count" } else { "budget_bytes" };
            let d = &mut self.docs[i];
            // A pending reflow may still lack a usable semantic anchor.
            let reading = saved_reading(d);
            if d.preview_key().is_some()
                && d.reading_position
                    .snapshot
                    .as_ref()
                    .is_some_and(|p| p.position.offset[1] > 0.5)
                && reading.is_none_or(|p| p.anchor.is_none())
            {
                continue;
            }
            let Some(path) = d.path.as_deref() else { continue };
            // Never throw away the last known-good body on a lost mount or an
            // external change that the watcher has not reported yet.
            if !fs::symlink_metadata(path).is_ok_and(|m| {
                m.is_file()
                    && m.len() == d.len
                    && m.modified().ok().is_some_and(|t| Some(t) == d.modified)
            }) {
                continue;
            }
            if !self.history.flush_document(d) {
                continue;
            }
            let doc_id = d.id;
            let rev = canonical_revision(d);
            let snap = ParkedSnapshot {
                anchor: d.editor().anchor,
                focus: d.editor().focus,
                modified: d.modified,
                len: d.len,
            };
            let offloaded = d.sleep_preview(reading);
            self.cancel_tab_work(doc_id, "tab_parked");
            {
                let sched = self.scheduler_mut();
                sched.parked.insert(doc_id, snap);
                sched.parked_count_total += 1;
            }
            count -= 1;
            bytes = bytes.saturating_sub(estimate);
            changed = true;
            let (hot_tabs, parked_tabs) = self.residency_counts();
            app_log!(Level::Info, "residency", "residency_transition",
                "to" => Value::Code("parked"),
                "reason" => Value::Code(reason),
                "tab_id" => Value::Count(doc_id),
                "revision" => Value::Count(rev),
                "bytes" => Value::Count(estimate as u64),
                "offload" => Value::Flag(offloaded),
                "hot_tabs" => Value::Count(hot_tabs as u64),
                "parked_tabs" => Value::Count(parked_tabs as u64));
        }
        if changed {
            self.sync_file_watch();
        }
        changed
    }

    /// Release regenerable derived preview snapshots on inactive background tabs
    /// when total derived bytes exceed `byte_limit`, without touching canonical
    /// source bytes, undo history, dirty state, or selection.
    pub(super) fn trim_derived_caches(&mut self, byte_limit: usize) -> bool {
        let active = self.active_id();
        let mut candidates: Vec<_> = self
            .docs
            .iter()
            .enumerate()
            .filter_map(|(i, d)| {
                if !d.resident() || Some(d.id) == active || d.residency.preview_mounted {
                    return None;
                }
                let derived = d.preview_text.as_ref().map_or(0, String::capacity);
                (derived > 0).then_some((i, d.residency.seq, derived))
            })
            .collect();
        candidates.sort_unstable_by_key(|&(i, seq, _)| (seq, self.docs[i].id));
        let mut total: usize = candidates.iter().map(|&(_, _, b)| b).sum();
        let mut changed = false;
        for (i, _, derived) in candidates {
            if total <= byte_limit {
                break;
            }
            let d = &mut self.docs[i];
            let doc_id = d.id;
            let rev = canonical_revision(d);
            if let Some(retired) = d.preview_text.take() {
                d.preview_pending = None;
                d.code_blocks.clear();
                d.index_dirty = true;
                let offloaded = super::large_jobs::enqueue_dispose(move || drop(retired));
                total = total.saturating_sub(derived);
                self.scheduler_mut().derived_trims_total += 1;
                changed = true;
                app_log!(Level::Info, "residency", "derived_cache_trimmed",
                    "tab_id" => Value::Count(doc_id),
                    "revision" => Value::Count(rev),
                    "freed_bytes" => Value::Count(derived as u64),
                    "derived_bytes" => Value::Count(total as u64),
                    "offload" => Value::Flag(offloaded));
            }
        }
        changed
    }

    fn residency_counts(&self) -> (usize, usize) {
        let active = self.active_id();
        let mut hot = 0usize;
        let mut parked = 0usize;
        for d in &self.docs {
            if !d.resident() {
                parked += 1;
            } else if Some(d.id) != active {
                hot += 1;
            }
        }
        (hot, parked)
    }
}

fn protection_reason(
    d: &Document,
    active: Option<u64>,
    renaming: Option<u64>,
    save_dialog: bool,
) -> Option<ProtectionReason> {
    if Some(d.id) == active {
        return Some(ProtectionReason::Active);
    }
    if d.pinned {
        return Some(ProtectionReason::Pinned);
    }
    if d.path.is_none() {
        return Some(ProtectionReason::Untitled);
    }
    if save_dialog {
        return Some(ProtectionReason::ActiveDialog);
    }
    if Some(d.id) == renaming {
        return Some(ProtectionReason::Renaming);
    }
    if d.residency.preview_mounted {
        return Some(ProtectionReason::PreviewMounted);
    }
    if d.mode != Mode::Preview || d.residency.was_editor {
        return Some(ProtectionReason::EditorSession);
    }
    if d.draft_key.is_some() || d.autosave_due.is_some() {
        return Some(ProtectionReason::DraftOrAutosave);
    }
    if d.disk_changed {
        return Some(ProtectionReason::DiskChanged);
    }
    if !d.editable() || d.editor().text.len() > MAX_SAFE_PREVIEW {
        return Some(ProtectionReason::TooLarge);
    }
    if d.dirty() {
        return Some(ProtectionReason::Dirty);
    }
    if d.editor().has_history() || d.editor().preedit().is_some() || d.live_guarded() {
        return Some(ProtectionReason::UndoHistory);
    }
    if d.preview_key().is_some()
        && d.reading_position.snapshot.as_ref().is_some_and(|p| {
            p.position.offset[1] > 0.5 && (p.anchor.is_none() || p.revision != d.preview_revision)
        })
    {
        return Some(ProtectionReason::UnsettledAnchor);
    }
    let text = &d.editor().text;
    // Keep decoded media, async formula/diagram work and URL fetch eligibility untouched.
    if text.contains("![")
        || text.contains('<')
        || text.contains('$')
        || text
            .as_bytes()
            .windows(7)
            .any(|b| b.eq_ignore_ascii_case(b"mermaid"))
    {
        return Some(ProtectionReason::MediaOrAsync);
    }
    None
}

#[cfg(test)]
#[path = "residency_tests.rs"]
mod tests;
