#!/usr/bin/env python3
"""Closed test schemas for local Live editor diagnostics (no payload values).

These schemas mirror the actual typed facade. They reject unknown events,
unexpected or missing keys, non-enumerated string values, and wrong numeric
or boolean types. Updating a new event requires updating this test contract.
"""
_COUNT="count";_FLAG="flag"
def _counts(names):return {k:_COUNT for k in names.split()}
def _flags(names):return {k:_FLAG for k in names.split()}
def _codes(**values):return {k:frozenset(v.split()) for k,v in values.items()}
_BASE=_counts("model field_model field_rev input_epoch source_rev_before source_rev_after source_bytes_before source_bytes_after source_anchor_before source_focus_before visible_anchor_before visible_focus_before source_anchor_after source_focus_after")|_codes(mode="live")
_AFTER=_counts("visible_anchor_after visible_focus_after")
_OUTCOME="accepted selection_only noop ime_deferred ime_cancelled ime_guard pending external_conflict modal limit boundary structural stale commit_refused"
_SCHEMAS={
    "line_break":_BASE|_AFTER|_counts("elapsed_us")|_codes(gesture="plain shift",route="none plain shift list_continue list_exit quote_continue quote_exit code",eol="none lf crlf",outcome=_OUTCOME),
    "history":_BASE|_AFTER|_codes(operation="undo redo",outcome=_OUTCOME),
    "paste":_BASE|_AFTER|_counts("payload_bytes elapsed_us")|_codes(route="exact_eol_payload",outcome=_OUTCOME),
    "source_escape":_BASE|_codes(target_mode="source",outcome="opened_exact_selection not_exact"),
    "delete_intent":_BASE|_AFTER|_counts("intent_range_start intent_range_end coalesced_repeats elapsed_us")|_flags("has_intent_range repeat")|_codes(gesture="backspace delete modified_backspace modified_delete delete_guard native_boundary cut native_delete",outcome=_OUTCOME),
    "mode_guard":_BASE|_codes(target_mode="editor live split preview",outcome="blocked",reason="pending pending_cell ime_active"),
}
_PENDING=_BASE|_flags("recovery_unavailable")|_codes(route="delete typed line_break paste ime_commit drop cut other",outcome="pending_created")
_RECOVERY_ACTION=_BASE|_codes(action="copy_attempt_requested discard_attempt",outcome="accepted stale")
_TABLE=_counts("table_offset row column model source_rev_before source_rev_after input_epoch field_rev_before field_rev_after local_anchor_before local_focus_before local_anchor_after local_focus_after source_anchor_before source_focus_before source_anchor_after source_focus_after source_bytes_before source_bytes_after visible_bytes_before visible_bytes_after sampled_operations elapsed_us")|_flags("conflict")|_codes(mode="live",operation="input delete format paste cut ime_commit ime_pin undo redo",outcome="accepted noop stale guarded ime_active boundary structural limit external_conflict recovery_unavailable missing_geometry invalid_offset pending unsupported ime_canceled")
def issues(record):
    """Return only field-name/category failures; never echo rejected payload."""
    target=record.get("target");event=record.get("event");fields=record.get("fields")
    if type(fields) is not dict:return ["missing_fields"]
    if target=="live_input":
        if event=="recovery":schema=_PENDING if fields.get("outcome")=="pending_created" else _RECOVERY_ACTION
        else:schema=_SCHEMAS.get(event)
    elif target=="live_table" and event=="cell_transaction":schema=_TABLE
    else:schema=None
    if schema is None:return ["unknown_event"]
    invalid=["missing:"+k for k in sorted(set(schema)-set(fields))]
    invalid+=["unexpected:"+k for k in sorted(set(fields)-set(schema))]
    for k in set(schema)&set(fields):
        requirement=schema[k];v=fields[k]
        if requirement==_COUNT:valid=type(v) is int and v>=0
        elif requirement==_FLAG:valid=type(v) is bool
        else:valid=type(v) is str and v in requirement
        if not valid:invalid.append("invalid:"+k)
    return sorted(invalid)
