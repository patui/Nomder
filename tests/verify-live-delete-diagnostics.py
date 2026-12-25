#!/usr/bin/env python3
"""Validate actual local startup/operation logs from formal #107 candidate replays.
Only structured metadata, no document text/path/URL or attempted data in
the changed diagnostic event schemas. The test traces validate the exact
clipboard and source bytes separately.
"""
import argparse,json,hashlib,runpy
from pathlib import Path
ap=argparse.ArgumentParser();ap.add_argument("matrix",type=Path);ap.add_argument("out",type=Path);ap.add_argument("--expected-version",required=True);args=ap.parse_args()
matrix=json.loads((args.matrix/"result.json").read_text(encoding="utf-8"))
assert matrix["complete"] and not matrix["baseline"] and not matrix["failures"]
report=dict(version=args.expected_version,elf_sha256=matrix["elf_sha256"],cases={})
log_schema=runpy.run_path(str(Path(__file__).with_name("live-input-log-schema.py")))["issues"]
for case,receipt in matrix["cases"].items():
    logs=list((args.matrix/case).rglob("nomder-app.log"))
    assert logs,(case,"actual app log absent")
    new=[];cell=[]
    for logfile in logs:
        raw=logfile.read_bytes();rows=[json.loads(l) for l in raw.decode(errors="replace").splitlines() if l.startswith("{")]
        starts=[r["fields"].get("build_version") for r in rows if r.get("target")=="app" and r.get("event")=="startup"]
        assert starts and all(v==args.expected_version for v in starts),(case,starts)
        for r in rows:
            fields=r.get("fields",{})
            if r.get("target")=="live_input":
                bad=log_schema(r)
                assert not bad,(case,r.get("event"),bad)
                if r.get("event") in ("delete_intent","mode_guard","recovery"):new.append(r)
            if r.get("target")=="live_table" and r.get("event")=="cell_transaction":
                bad=log_schema(r)
                assert not bad,(case,"cell_transaction",bad)
                if fields.get("operation")=="delete":cell.append(r)
    classification=receipt["classification"]
    if case.startswith("cell-word"):
        accepted=[r for r in cell if r["fields"].get("outcome")=="accepted"]
        assert accepted and all(r["fields"]["source_rev_after"]!=r["fields"]["source_rev_before"] for r in accepted),(case,cell)
    elif classification=="accepted_exact":
        if case.endswith("-cut"):
            assert any(r["event"]=="delete_intent" and r["fields"].get("gesture")=="cut" and r["fields"]["outcome"]=="accepted" for r in new),(case,new)
        else:
            assert any(r["event"]=="delete_intent" and r["fields"]["outcome"]=="accepted" and r["fields"]["source_rev_before"]!=r["fields"]["source_rev_after"] for r in new),(case,new)
        assert not any(r["event"]=="recovery" and r["fields"].get("outcome")=="pending_created" for r in new)
    elif classification=="certified_refusal_not_feature_complete":
        denied=[r for r in new if r["event"]=="delete_intent" and r["fields"].get("outcome") not in ("accepted","noop")]
        assert denied and all(r["fields"]["source_rev_before"]==r["fields"]["source_rev_after"] for r in denied)
        assert not any(r["event"]=="recovery" and r["fields"].get("outcome")=="pending_created" for r in new)
    elif classification=="genuine_pending_recovered":
        assert any(r["event"]=="mode_guard" and r["fields"].get("reason")=="pending" for r in new)
        assert any(r["event"]=="recovery" and r["fields"].get("outcome")=="pending_created" for r in new)
        actions=[r["fields"].get("action") for r in new if r["event"]=="recovery"]
        assert "copy_attempt_requested" in actions and "discard_attempt" in actions,(case,actions)
        assert receipt["clipboard_exact"] and receipt["reachable"]
    else:raise AssertionError(("unexpected classification",case,classification))
    report["cases"][case]=dict(classification=classification,native_logs=len(logs),changed_events=len(new),cell_delete_events=len(cell),
        startup_version=args.expected_version,log_sha256=[hashlib.sha256(f.read_bytes()).hexdigest() for f in logs])
args.out.write_text(json.dumps(report,indent=2))
print("verified actual startup, source revision, success/refusal/recovery and protected diagnostic schemas",len(report["cases"]),"scenarios")
