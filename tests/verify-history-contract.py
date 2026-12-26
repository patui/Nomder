#!/usr/bin/env python3
"""Real native history authority gate (#131).

Tests the normal commit, cancellation/reopen, and conflict journeys against the
actual task binary. The deterministic delayed/duplicate/ABA receipt cases remain
in Rust contract tests; this script deliberately does not claim to force an
unobservable race in the OS/worker. All data below are synthetic.
"""
import argparse
import hashlib
import importlib.util
import json
import mmap
import os
import platform
from datetime import datetime, timezone
from pathlib import Path

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("hunks", HERE / "verify-history-hunk-restore.py")
h = importlib.util.module_from_spec(spec)
spec.loader.exec_module(h)
c = h.c
BOM = b"\xef\xbb\xbf"
OLD = BOM + "PRIVATE131_ORIGINAL 中文😀\r\nSecond line".encode()
WORKING = BOM + "PRIVATE131_SAVED\r\nLatest".encode()
DIRTY_TEXT = "PRIVATE131_DIRTY 漢😀"
DIRTY = BOM + DIRTY_TEXT.encode()
EXTERNAL = BOM + "PRIVATE131_EXTERNAL\r\nExternal edit".encode()


def records(root):
    result = []
    for path in sorted((root / "profile" / "logs").glob("nomder-app*.log")):
        raw = path.read_text(encoding="utf-8")
        assert "PRIVATE131_" not in raw and str(root) not in raw, "private data in local log"
        assert path.stat().st_size <= 512 * 1024 + 4096, "unexpected log growth"
        result += [json.loads(line) for line in raw.splitlines() if line.strip()]
    return sorted((x for x in result if x.get("target") == "history_contract"),
                  key=lambda x: x["ts"])


def confirmation(ui):
    h.choose(ui)
    c.tap(ui, "history-restore")
    c.wait(lambda: c.node(ui, "history-restore-confirm"), "no actual restore confirmation")


def path_run(binary, out):
    root = out / "PRIVATE131_normal"
    doc = h.seed(binary, root, OLD)
    doc.write_bytes(WORKING)
    with h.start(binary, root, "normal", doc) as ui:
        c.tap(ui, "mode-editor")
        c.replace(ui, "input", DIRTY_TEXT)
        confirmation(ui)
        c.paint(ui, out, "confirm")
        c.tap(ui, "history-restore-cancel")
        c.wait(lambda: not c.node(ui, "history-restore-confirm"), "cancel still open")
        assert doc.read_bytes() == WORKING
        c.tap(ui, "history-back")
        confirmation(ui)
        c.tap(ui, "history-restore-confirm")
        c.wait(lambda: c.node(ui, "input") and not c.node(ui, "history-sidebar"), "restore did not return")
        c.paint(ui, out, "restored-before-save")
        assert doc.read_bytes() == WORKING, "restore bypassed manual save"
        h.save_equals(ui, doc, OLD)
        h.cmd(ui, "z")
        h.save_equals(ui, doc, DIRTY)
        h.cmd(ui, "z", True)
        h.save_equals(ui, doc, OLD)
        assert h.safe_body(root, DIRTY), "safety snapshot is not the pre-restore dirty buffer"
        h.w.normal_exit(ui)
    logs = records(root)
    issued = [x for x in logs if x["event"] == "request_issued"]
    assert len(issued) == 1, (len(issued), "cancel must not issue a restore")
    request = issued[0]["fields"]["request"]
    chain = [(x["event"], x.get("fields", {}).get("outcome")) for x in logs
             if x.get("fields", {}).get("request") == request]
    assert chain == [("request_issued", None), ("receipt", "accepted"), ("apply", "applied")], chain
    assert any(x["event"] == "cancel" for x in logs), "missing cancel diagnostic"
    return {"case": "cancel, exit/reopen route, dirty restore, Save/Undo/Redo",
            "expected_sha256": hashlib.sha256(OLD).hexdigest(),
            "observed_sha256": hashlib.sha256(doc.read_bytes()).hexdigest(),
            "contract_chain": chain}


def conflict_run(binary, out):
    root = out / "PRIVATE131_conflict"
    doc = h.seed(binary, root, OLD)
    doc.write_bytes(WORKING)
    with h.start(binary, root, "conflict", doc) as ui:
        c.tap(ui, "mode-editor")
        c.replace(ui, "input", DIRTY_TEXT)
        confirmation(ui)
        replacement = root / "PRIVATE131_replacement.md"
        replacement.write_bytes(EXTERNAL)
        # Windows can deny MoveFileEx(REPLACE_EXISTING) while History holds
        # the original handle open. Move that fixture aside and put another
        # file at the same path. Always prove an identity change, not just a
        # rewrite of the same file. Both files are private test fixtures.
        original = doc.stat()
        if os.name == "nt":
            doc.rename(root / "displaced.md")
            replacement.rename(doc)
        else:
            os.replace(replacement, doc)
        assert not os.path.samestat(original, doc.stat()), "external replacement did not change file identity"
        assert doc.read_bytes() == EXTERNAL
        # Native polling may invalidate the confirmation before the click.
        # Both orders must preserve the external bytes and refuse.
        if c.node(ui, "history-restore-confirm"):
            try:
                c.tap(ui, "history-restore-confirm")
            except AssertionError as err:
                if c.node(ui, "history-restore-confirm") or not any(
                    msg in str(err) for msg in ("no element with key", "no key history-restore-confirm")
                ):
                    raise
        c.wait(lambda: c.text_(ui, "Restore not applied") or c.text_(ui, "working copy changed"),
               "external change must refuse")
        assert not c.node(ui, "history-restore-confirm"), "stale confirmation remains actionable"
        assert doc.read_bytes() == EXTERNAL, "external file overwritten"
        c.paint(ui, out, "external-refused")
        c.tap(ui, "history-back")
        c.wait(lambda: c.node(ui, "input"), "no document return")
        # Inspect actual dirty editor before process exit; never save over external bytes.
        assert c.text_(ui, "PRIVATE131_DIRTY"), "unsaved buffer was lost"
        assert doc.read_bytes() == EXTERNAL
        # The forced-close path need not flush a pending background log line.
        # Observe the already written refusal diagnostic before leaving the host.
        def logged_refusal():
            raw = "\n".join(p.read_text(encoding="utf-8") for p in (root / "profile" / "logs").glob("nomder-app*.log"))
            return any("\"target\":\"history_contract\"" in line and any(
                marker in line for marker in ("\"event\":\"invalidated\"", "\"event\":\"admission\"", "owner_changed", "safety_refused")
            ) for line in raw.splitlines())
        c.wait(logged_refusal, "external refusal diagnostic not written")
    logs = records(root)
    assert any(
        x["event"] in ("invalidated", "admission")
        or (x["event"] == "receipt" and x["fields"]["outcome"] == "owner_changed")
        or (x["event"] == "apply" and x["fields"]["outcome"] == "safety_refused")
        for x in logs
    ), "missing diagnostic for external refusal"
    assert not any(x["event"] == "apply" and x["fields"]["outcome"] == "applied" for x in logs)
    assert doc.read_bytes() == EXTERNAL
    return {"case": "external replace during confirmation keeps disk and dirty editor",
            "expected_sha256": hashlib.sha256(EXTERNAL).hexdigest(),
            "observed_sha256": hashlib.sha256(doc.read_bytes()).hexdigest(),
            "contract_records": logs}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--window", action="store_true", help="drive a native window instead of the realtime headless host")
    p.add_argument("--binary", type=Path, required=True)
    p.add_argument("--commit", required=True, help="exact clean built candidate commit")
    p.add_argument("--out", type=Path, required=True)
    a = p.parse_args()
    os.environ["NOMDER_TEST_WINDOW"] = "1" if a.window else "0"
    out = a.out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    binary = a.binary.resolve()
    assert len(a.commit) == 40 and all(ch in "0123456789abcdef" for ch in a.commit), "invalid full commit SHA"
    expected = ("+dev." + a.commit[:7]).encode()
    with binary.open("rb") as f, mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ) as elf:
        assert elf.find(expected) != -1 and elf.find(expected + b".dirty") == -1, "wrong or dirty build identity"
    checks = []
    for case in (path_run, conflict_run):
        start = datetime.now(timezone.utc).isoformat()
        checks.append(dict(case(binary, out), started=start, finished=datetime.now(timezone.utc).isoformat()))
        (out / "results.json").write_text(json.dumps({
            "candidate_commit": a.commit, "binary_sha256": c.hashfile(binary),
            "platform": platform.platform(), "window": a.window, "checks": checks,
        }, indent=2) + "\n", encoding="utf-8")
    print("PASS native history authority journeys and privacy-safe log chain (2/2)")

if __name__ == "__main__":
    main()
