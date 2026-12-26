//! Small editor authority contracts. No UI, scheduler, global registry, I/O or
//! ownership of editor bytes. The shell binds real native IDs at the boundary.
//! All values are process-local; never serialize or log editor payloads.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DocumentId(pub u64);
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Generation(pub u64);
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Revision(pub u64);

/// Generation is the native buffer identity, not a tab index or a file path.
/// Revision must change for each committed source transition, including Undo.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SourceStamp {
    pub document: DocumentId,
    pub generation: Generation,
    pub revision: Revision,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccessError {
    NotResident,
    DifferentDocument,
    DifferentGeneration,
    StaleRevision,
    NotWritable,
}

impl SourceStamp {
    /// A missing resident model is not a revision of a document.
    pub fn verify(self, current: Option<Self>) -> Result<(), AccessError> {
        let current = current.ok_or(AccessError::NotResident)?;
        if self.document != current.document {
            return Err(AccessError::DifferentDocument);
        }
        if self.generation != current.generation {
            return Err(AccessError::DifferentGeneration);
        }
        if self.revision != current.revision {
            return Err(AccessError::StaleRevision);
        }
        Ok(())
    }
}

/// A short-lived, exclusive mutable borrow of the exact resident native model.
/// The adapter supplies authoritative IDs and writable policy from that
/// document. This is not a transaction owner, an undo stack, or a permission
/// to bypass a disk/IME conflict check. Do not hold it across asynchronous work.
pub struct ResidentWrite<'a, T> {
    buffer: &'a mut T,
}
impl<'a, T> ResidentWrite<'a, T> {
    pub fn acquire(
        expected: SourceStamp,
        document: DocumentId,
        buffer: Option<&'a mut T>,
        writable: bool,
        native_identity: impl FnOnce(&T) -> (Generation, Revision),
    ) -> Result<Self, AccessError> {
        let buffer = buffer.ok_or(AccessError::NotResident)?;
        let (generation, revision) = native_identity(buffer);
        expected.verify(Some(SourceStamp { document, generation, revision }))?;
        if !writable {
            return Err(AccessError::NotWritable);
        }
        Ok(Self { buffer })
    }

    pub fn into_buffer(self) -> &'a mut T {
        self.buffer
    }
}

/// A private field is independent of the canonical document's native model.
/// Its revision invalidates an outstanding choice when the user edits it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FieldStamp {
    pub generation: Generation,
    pub revision: Revision,
}

/// The route/serial type is owned by the existing surface. Its equality must
/// express instance identity (including reopen), not just surface kind. For
/// example, History uses its existing route-instance stamp and confirmation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EffectOwner<O> {
    pub source: SourceStamp,
    pub route: O,
    pub field: Option<FieldStamp>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RequestId(pub u64);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReceiptError {
    WrongRequest,
    AlreadyConsumed,
    OwnerChanged,
}

/// One request slot, neither Copy nor Clone. Allocate IDs in the issuing
/// service's non-repeating request domain. The caller validates that domain
/// before reaching the slot. Unrelated replies cannot clear it.
pub struct PendingReceipt<O> {
    pending: Option<(RequestId, EffectOwner<O>)>,
}
impl<O: Eq> PendingReceipt<O> {
    pub fn new(id: RequestId, owner: EffectOwner<O>) -> Self {
        Self { pending: Some((id, owner)) }
    }

    /// For a matching request, consume *before* the caller runs any effects,
    /// even if the owner changed. A later duplicate cannot regain authority.
    /// Wrong-request replies leave the current request intact. A missing
    /// owner (closed or nonresident) rejects a matching reply.
    pub fn consume(
        &mut self,
        id: RequestId,
        active: Option<&EffectOwner<O>>,
    ) -> Result<(), ReceiptError> {
        let Some((expected, _)) = &self.pending else {
            return Err(ReceiptError::AlreadyConsumed);
        };
        if *expected != id {
            return Err(ReceiptError::WrongRequest);
        }
        let (_, owner) = self.pending.take().expect("matched request is present");
        if active != Some(&owner) {
            return Err(ReceiptError::OwnerChanged);
        }
        Ok(())
    }

    pub fn cancel(&mut self) {
        self.pending = None;
    }
}

#[cfg(test)]
mod tests;
