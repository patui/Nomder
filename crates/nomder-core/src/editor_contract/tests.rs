use super::*;

fn stamp(tab: u64, model: u64, revision: u64) -> SourceStamp {
    SourceStamp {
        document: DocumentId(tab),
        generation: Generation(model),
        revision: Revision(revision),
    }
}
fn owner(source: SourceStamp, route: u64, field: Option<FieldStamp>) -> EffectOwner<u64> {
    EffectOwner { source, route, field }
}

#[test]
fn source_stamps_require_every_identity_dimension() {
    let original = stamp(3, 9, 0);
    assert_eq!(original.verify(Some(original)), Ok(()));
    assert_eq!(original.verify(None), Err(AccessError::NotResident));
    assert_eq!(original.verify(Some(stamp(4, 9, 0))), Err(AccessError::DifferentDocument));
    assert_eq!(original.verify(Some(stamp(3, 10, 0))), Err(AccessError::DifferentGeneration));
    assert_eq!(original.verify(Some(stamp(3, 9, 1))), Err(AccessError::StaleRevision));
}

struct Native {
    id: u64,
    revision: u64,
    bytes: String,
}
fn native_identity(n: &Native) -> (Generation, Revision) {
    (Generation(n.id), Revision(n.revision))
}

#[test]
fn resident_write_refuses_absent_read_only_or_replaced_model() {
    let expected = stamp(3, 9, 0);
    let mut native = Native { id: 9, revision: 0, bytes: "Before\r\n".into() };
    assert!(matches!(
        ResidentWrite::<Native>::acquire(expected, DocumentId(3), None, true, native_identity),
        Err(AccessError::NotResident)
    ));
    assert!(matches!(
        ResidentWrite::acquire(expected, DocumentId(3), Some(&mut native), false, native_identity),
        Err(AccessError::NotWritable)
    ));
    assert!(matches!(
        ResidentWrite::acquire(expected, DocumentId(4), Some(&mut native), true, native_identity),
        Err(AccessError::DifferentDocument)
    ));
    native.id = 10;
    assert!(matches!(
        ResidentWrite::acquire(expected, DocumentId(3), Some(&mut native), true, native_identity),
        Err(AccessError::DifferentGeneration)
    ));
    assert_eq!(native.bytes, "Before\r\n");
}
#[test]
fn exclusive_write_reuses_real_model_revision_and_does_not_reset_history_identity() {
    let mut native = Native { id: 9, revision: 0, bytes: "Before".into() };
    let expected = stamp(3, 9, 0);
    let model = ResidentWrite::acquire(expected, DocumentId(3), Some(&mut native), true, native_identity)
        .unwrap().into_buffer();
    model.bytes.push('!');
    model.revision += 1;
    // Even equal bytes after undo cannot restore the authority of the old stamp.
    native.bytes.pop();
    native.revision += 1;
    assert!(matches!(
        ResidentWrite::acquire(expected, DocumentId(3), Some(&mut native), true, native_identity),
        Err(AccessError::StaleRevision)
    ));
    assert_eq!(native.bytes, "Before");
}

#[test]
fn matching_receipt_is_one_shot_and_wrong_id_does_not_consume() {
    let active = owner(stamp(3,9,0), 10, None);
    let mut pending = PendingReceipt::new(RequestId(7), active.clone());
    assert_eq!(pending.consume(RequestId(6), Some(&active)), Err(ReceiptError::WrongRequest));
    assert_eq!(pending.consume(RequestId(7), Some(&active)), Ok(()));
    assert_eq!(pending.consume(RequestId(7), Some(&active)), Err(ReceiptError::AlreadyConsumed));
}

#[test]
fn stale_matching_receipt_consumes_without_regaining_authority() {
    let original = owner(stamp(3,9,0), 10, None);
    let variants = [
        None,
        Some(owner(stamp(3,10,0), 10, None)),
        Some(owner(stamp(3,9,1), 10, None)),
        Some(owner(stamp(3,9,0), 11, None)),
        Some(owner(stamp(4,9,0), 10, None)),
    ];
    for active in variants {
        let mut pending = PendingReceipt::new(RequestId(7), original.clone());
        assert_eq!(pending.consume(RequestId(7), active.as_ref()), Err(ReceiptError::OwnerChanged));
        assert_eq!(pending.consume(RequestId(7), Some(&original)), Err(ReceiptError::AlreadyConsumed));
    }
}

#[test]
fn field_edit_or_field_replacement_rejects_old_reply() {
    let field = FieldStamp { generation: Generation(11), revision: Revision(2) };
    let original = owner(stamp(3,9,0), 10, Some(field));
    let active_fields = [
        None,
        Some(FieldStamp { revision: Revision(3), ..field }),
        Some(FieldStamp { generation: Generation(12), ..field }),
    ];
    for active_field in active_fields {
        let mut pending = PendingReceipt::new(RequestId(7), original.clone());
        let active = owner(original.source, original.route, active_field);
        assert_eq!(pending.consume(RequestId(7), Some(&active)), Err(ReceiptError::OwnerChanged));
    }
}

#[test]
fn cancellation_and_new_request_do_not_allow_old_reply_to_clear_new_slot() {
    let active = owner(stamp(3,9,0), 10, None);
    let mut slot = PendingReceipt::new(RequestId(7), active.clone());
    slot.cancel();
    assert_eq!(slot.consume(RequestId(7), Some(&active)), Err(ReceiptError::AlreadyConsumed));
    let mut next = PendingReceipt::new(RequestId(8), active.clone());
    assert_eq!(next.consume(RequestId(7), Some(&active)), Err(ReceiptError::WrongRequest));
    assert_eq!(next.consume(RequestId(8), Some(&active)), Ok(()));
}
