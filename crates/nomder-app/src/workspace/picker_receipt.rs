//! Typed, once-consumable receipts for OS picker replies (#131 Phase B2).
//!
//! Every file, folder, import, insert-file and save picker issues one request
//! through the core `PendingReceipt` contract and captures its owner at
//! dispatch. The reply consumes that request before any effect runs. A reply
//! whose owner changed (closed tab, replaced document, dismissed or reopened
//! dialog, edited destination, cancelled import form) is refused, and a late or
//! duplicate reply can never regain authority or clear a newer request.
//! Diagnostics record only the picker kind, request ordinal and a fixed code.
use crate::app_log::{Level, Value, app_log};
use nomder_core::editor_contract::{
    DocumentId, EffectOwner, Generation, PendingReceipt, ReceiptError, RequestId, Revision,
    SourceStamp,
};

/// The OS picker flows that return an asynchronous reply.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PickerKind {
    OpenFiles,
    AddFolder,
    ImportFiles,
    InsertFile,
    Save,
    ConflictCopy,
    RenameSave,
}

impl PickerKind {
    fn code(self) -> &'static str {
        match self {
            Self::OpenFiles => "open_files",
            Self::AddFolder => "add_folder",
            Self::ImportFiles => "import_files",
            Self::InsertFile => "insert_file",
            Self::Save => "save",
            Self::ConflictCopy => "conflict_copy",
            Self::RenameSave => "rename_save",
        }
    }

    /// Open-style pickers share the single `open_picker_pending` slot and the
    /// existing "a picker is open" gate. Save-style pickers may coexist (for
    /// example Save As on two untitled tabs) and keep their own receipts.
    fn open_style(self) -> bool {
        matches!(self, Self::OpenFiles | Self::AddFolder | Self::ImportFiles | Self::InsertFile)
    }
}

/// Instance identity of the surface that issued a picker. Equality must mean
/// the same instance and the same private draft, not merely the same kind.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum PickerRoute {
    /// Window-level pickers (Open, Add folder) are owned by the window itself.
    Window,
    Import { epoch: u64, root: String },
    Insert { serial: u64, generation: u64, destination: String },
    Document { id: u64 },
}

/// Outcome of consuming one picker reply.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PickerReceipt {
    /// The reply matches the outstanding request and its owner: apply it.
    Accepted,
    /// The request matched but its owner changed: refuse every effect.
    OwnerChanged,
    /// A late, duplicate or unrelated reply: ignore it and keep current state.
    Ignored,
}

struct Issued {
    kind: PickerKind,
    request: RequestId,
    /// Insert picker generation captured by the existing callback signature.
    insert_generation: Option<u64>,
    receipt: PendingReceipt<PickerRoute>,
}

/// Slot stored in `State`; named so the field keeps its single-slot shape.
pub(crate) type PickerSlot = PickerReceipts;

/// Per-window picker receipts. Replaces the former `open_picker_pending` bool.
#[derive(Default)]
pub(crate) struct PickerReceipts {
    next: u64,
    open: Option<Issued>,
    saves: Vec<Issued>,
    /// Insert generations whose reply was already consumed or cancelled. A
    /// direct replay of such a generation is a duplicate, not a new choice.
    insert_done: Vec<u64>,
}

fn owner(route: PickerRoute) -> EffectOwner<PickerRoute> {
    EffectOwner {
        source: SourceStamp { document: DocumentId(0), generation: Generation(0), revision: Revision(0) },
        route,
        field: None,
    }
}

fn log(kind: PickerKind, request: u64, event: &'static str, outcome: &'static str) {
    app_log!(Level::Info, "picker_contract", event,
        "picker" => Value::Code(kind.code()),
        "request" => Value::Count(request),
        "outcome" => Value::Code(outcome));
}

fn receipt_code(result: Result<(), ReceiptError>) -> &'static str {
    match result {
        Ok(()) => "accepted",
        Err(ReceiptError::WrongRequest) => "wrong_request",
        Err(ReceiptError::AlreadyConsumed) => "consumed",
        Err(ReceiptError::OwnerChanged) => "owner_changed",
    }
}

impl Issued {
    fn consume(&mut self, current: Option<&PickerRoute>) -> Result<(), ReceiptError> {
        let active = current.map(|route| owner(route.clone()));
        self.receipt.consume(self.request, active.as_ref())
    }
}

impl PickerReceipts {
    pub(crate) fn open_pending(&self) -> bool {
        self.open.is_some()
    }

    fn issue(&mut self, kind: PickerKind, route: PickerRoute, insert_generation: Option<u64>) -> u64 {
        self.next = self.next.wrapping_add(1);
        let request = RequestId(self.next);
        let issued = Issued {
            kind,
            request,
            insert_generation,
            receipt: PendingReceipt::new(request, owner(route)),
        };
        if kind.open_style() {
            if let Some(old) = self.open.replace(issued) {
                log(old.kind, old.request.0, "invalidated", "replaced");
            }
        } else {
            self.saves.push(issued);
        }
        log(kind, request.0, "request_issued", "issued");
        request.0
    }

    /// Issue an open-style picker (Open files, Add folder, Import files).
    pub(crate) fn issue_open(&mut self, kind: PickerKind, route: PickerRoute) -> u64 {
        debug_assert!(kind.open_style() && kind != PickerKind::InsertFile);
        self.issue(kind, route, None)
    }

    pub(crate) fn issue_insert(&mut self, serial: u64, generation: u64, destination: String) -> u64 {
        self.insert_done.retain(|done| *done != generation);
        self.issue(
            PickerKind::InsertFile,
            PickerRoute::Insert { serial, generation, destination },
            Some(generation),
        )
    }

    pub(crate) fn issue_save(&mut self, kind: PickerKind, id: u64) -> u64 {
        debug_assert!(!kind.open_style());
        self.issue(kind, PickerRoute::Document { id }, None)
    }

    /// Consume an open-style reply identified by the request captured at dispatch.
    pub(crate) fn consume_open(&mut self, request: u64, current: Option<PickerRoute>) -> PickerReceipt {
        let Some(issued) = self.open.as_mut().filter(|issued| issued.request == RequestId(request)) else {
            log(PickerKind::OpenFiles, request, "receipt", "ignored");
            return PickerReceipt::Ignored;
        };
        let kind = issued.kind;
        let outcome = issued.consume(current.as_ref());
        self.open = None;
        log(kind, request, "receipt", receipt_code(outcome));
        match outcome {
            Ok(()) => PickerReceipt::Accepted,
            Err(_) => PickerReceipt::OwnerChanged,
        }
    }

    /// Consume the insert-file reply. The existing callback carries the picker
    /// generation; tests may also deliver a generation without opening the OS
    /// picker, which keeps the previous generation guard and becomes one-shot.
    pub(crate) fn consume_insert(
        &mut self,
        generation: u64,
        current_generation: u64,
        current: Option<PickerRoute>,
    ) -> PickerReceipt {
        if let Some(issued) = self.open.as_mut().filter(|issued| issued.kind == PickerKind::InsertFile) {
            if issued.insert_generation != Some(generation) {
                log(PickerKind::InsertFile, generation, "receipt", "wrong_request");
                return PickerReceipt::Ignored;
            }
            let request = issued.request.0;
            let outcome = issued.consume(current.as_ref());
            self.open = None;
            self.remember_insert(generation);
            log(PickerKind::InsertFile, request, "receipt", receipt_code(outcome));
            return match outcome {
                Ok(()) => PickerReceipt::Accepted,
                Err(_) => PickerReceipt::OwnerChanged,
            };
        }
        if self.open.is_some() || generation != current_generation {
            log(PickerKind::InsertFile, generation, "receipt", "wrong_request");
            return PickerReceipt::Ignored;
        }
        if self.insert_done.contains(&generation) {
            log(PickerKind::InsertFile, generation, "receipt", "consumed");
            return PickerReceipt::Ignored;
        }
        self.remember_insert(generation);
        let accepted = matches!(current, Some(PickerRoute::Insert { generation: g, .. }) if g == generation);
        log(PickerKind::InsertFile, generation, "receipt", if accepted { "accepted" } else { "owner_changed" });
        if accepted { PickerReceipt::Accepted } else { PickerReceipt::OwnerChanged }
    }

    fn remember_insert(&mut self, generation: u64) {
        if !self.insert_done.contains(&generation) {
            self.insert_done.push(generation);
        }
        if self.insert_done.len() > 16 {
            self.insert_done.remove(0);
        }
    }

    /// The insert dialog closed or was replaced: its outstanding picker reply
    /// loses authority, and the picker gate is released for the next request.
    pub(crate) fn cancel_insert(&mut self) {
        if let Some(issued) = self.open.as_ref().filter(|issued| issued.kind == PickerKind::InsertFile) {
            let (request, generation) = (issued.request.0, issued.insert_generation);
            self.open = None;
            if let Some(generation) = generation {
                self.remember_insert(generation);
            }
            log(PickerKind::InsertFile, request, "invalidated", "dialog_closed");
        }
    }

    /// Consume a save-style reply for `id`. Replies are matched to the oldest
    /// outstanding request of that kind and document.
    pub(crate) fn consume_save(
        &mut self,
        kind: PickerKind,
        request: u64,
        current: Option<PickerRoute>,
    ) -> PickerReceipt {
        let Some(index) = self.saves.iter().position(|issued| issued.request == RequestId(request) && issued.kind == kind) else {
            log(kind, request, "receipt", "ignored");
            return PickerReceipt::Ignored;
        };
        let mut issued = self.saves.remove(index);
        let outcome = issued.consume(current.as_ref());
        log(kind, request, "receipt", receipt_code(outcome));
        match outcome {
            Ok(()) => PickerReceipt::Accepted,
            Err(_) => PickerReceipt::OwnerChanged,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matching_open_reply_is_accepted_once_and_duplicate_is_ignored() {
        let mut p = PickerReceipts::default();
        let r = p.issue_open(PickerKind::OpenFiles, PickerRoute::Window);
        assert!(p.open_pending());
        assert_eq!(p.consume_open(r, Some(PickerRoute::Window)), PickerReceipt::Accepted);
        assert!(!p.open_pending());
        assert_eq!(p.consume_open(r, Some(PickerRoute::Window)), PickerReceipt::Ignored);
    }

    #[test]
    fn replaced_open_request_keeps_the_newer_request_pending() {
        let mut p = PickerReceipts::default();
        let old = p.issue_open(PickerKind::AddFolder, PickerRoute::Window);
        let new = p.issue_open(PickerKind::OpenFiles, PickerRoute::Window);
        assert_eq!(p.consume_open(old, Some(PickerRoute::Window)), PickerReceipt::Ignored);
        assert!(p.open_pending());
        assert_eq!(p.consume_open(new, Some(PickerRoute::Window)), PickerReceipt::Accepted);
    }

    #[test]
    fn import_reply_after_form_cancel_or_replacement_loses_authority() {
        let mut p = PickerReceipts::default();
        let route = PickerRoute::Import { epoch: 3, root: "r".into() };
        let r = p.issue_open(PickerKind::ImportFiles, route.clone());
        assert_eq!(p.consume_open(r, None), PickerReceipt::OwnerChanged);
        let r = p.issue_open(PickerKind::ImportFiles, route);
        let other = PickerRoute::Import { epoch: 4, root: "r".into() };
        assert_eq!(p.consume_open(r, Some(other)), PickerReceipt::OwnerChanged);
        assert!(!p.open_pending());
    }

    #[test]
    fn insert_reply_is_bound_to_generation_serial_and_destination() {
        let mut p = PickerReceipts::default();
        let route = |serial, generation, destination: &str| PickerRoute::Insert { serial, generation, destination: destination.into() };
        p.issue_insert(1, 5, "a.png".into());
        assert_eq!(p.consume_insert(4, 5, Some(route(1, 5, "a.png"))), PickerReceipt::Ignored);
        assert!(p.open_pending(), "an older generation must not clear the current request");
        assert_eq!(p.consume_insert(5, 5, Some(route(1, 5, "typed.md"))), PickerReceipt::OwnerChanged);
        assert_eq!(p.consume_insert(5, 5, Some(route(1, 5, "a.png"))), PickerReceipt::Ignored);

        p.issue_insert(2, 6, String::new());
        p.cancel_insert();
        assert!(!p.open_pending());
        assert_eq!(p.consume_insert(6, 6, Some(route(2, 6, ""))), PickerReceipt::Ignored);

        p.issue_insert(3, 7, String::new());
        assert_eq!(p.consume_insert(7, 7, None), PickerReceipt::OwnerChanged);
    }

    #[test]
    fn injected_insert_generation_without_os_picker_is_one_shot() {
        let mut p = PickerReceipts::default();
        let route = PickerRoute::Insert { serial: 1, generation: 9, destination: String::new() };
        assert_eq!(p.consume_insert(8, 9, Some(route.clone())), PickerReceipt::Ignored);
        assert_eq!(p.consume_insert(9, 9, Some(route.clone())), PickerReceipt::Accepted);
        assert_eq!(p.consume_insert(9, 9, Some(route)), PickerReceipt::Ignored);
    }

    #[test]
    fn save_replies_are_tracked_per_request_and_document() {
        let mut p = PickerReceipts::default();
        let a = p.issue_save(PickerKind::Save, 1);
        let b = p.issue_save(PickerKind::Save, 2);
        assert!(!p.open_pending(), "save pickers do not use the open-picker gate");
        assert_eq!(p.consume_save(PickerKind::Save, b, Some(PickerRoute::Document { id: 2 })), PickerReceipt::Accepted);
        assert_eq!(p.consume_save(PickerKind::Save, b, Some(PickerRoute::Document { id: 2 })), PickerReceipt::Ignored);
        assert_eq!(p.consume_save(PickerKind::Save, a, None), PickerReceipt::OwnerChanged);
        let c = p.issue_save(PickerKind::RenameSave, 3);
        assert_eq!(p.consume_save(PickerKind::Save, c, Some(PickerRoute::Document { id: 3 })), PickerReceipt::Ignored);
        assert_eq!(p.consume_save(PickerKind::RenameSave, c, Some(PickerRoute::Document { id: 3 })), PickerReceipt::Accepted);
    }
}

impl super::State {
    /// Current owner of an open-style picker reply, or `None` when that owner
    /// no longer exists.
    pub(crate) fn open_picker_owner(&self, kind: PickerKind) -> Option<PickerRoute> {
        match kind {
            PickerKind::ImportFiles => self.folders.import_owner()
                .map(|(epoch, root)| PickerRoute::Import { epoch, root }),
            _ => Some(PickerRoute::Window),
        }
    }

    pub(crate) fn issue_open_picker(&mut self, kind: PickerKind) -> u64 {
        let route = self.open_picker_owner(kind).unwrap_or(PickerRoute::Window);
        self.open_picker_pending.issue_open(kind, route)
    }

    pub(crate) fn consume_open_picker(&mut self, kind: PickerKind, request: u64) -> PickerReceipt {
        let current = self.open_picker_owner(kind);
        self.open_picker_pending.consume_open(request, current)
    }

    /// A save reply owns its document while that document is still open.
    pub(crate) fn consume_save_picker(&mut self, kind: PickerKind, request: u64, id: u64) -> PickerReceipt {
        let current = self.docs.iter().any(|d| d.id == id).then_some(PickerRoute::Document { id });
        self.open_picker_pending.consume_save(kind, request, current)
    }
}
