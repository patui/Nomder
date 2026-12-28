#!/usr/bin/env python3
"""Scoped native editor release checks. See docs/EDITOR_WINDOW_MATRIX.md."""
import argparse
from collections import Counter
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import platform
import runpy
import shutil
import subprocess
import sys
import time
import traceback

from PIL import Image, ImageSequence

HERE = Path(__file__).resolve().parent
toolbar = runpy.run_path(str(HERE / "verify-format-toolbar.py"))
Inspector, until, node, key = (toolbar[k] for k in ("Inspector", "until", "node", "key"))
BOM = b"\xef\xbb\xbf"


def now():
    return datetime.now(timezone.utc).isoformat()


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def event(ui, **data):
    return ui.rpc("input", {"events": [dict(t=0, **data)]}, timeout=25)


def tap(ui, name):
    until(lambda: node(ui, name), "control missing")
    ui.tap(name)


def shortcut(ui, name, **mods):
    key(ui, name, cmd=True, ctrl=True, **mods)


def save(ui, doc, expected):
    shortcut(ui, "s")
    until(lambda: doc.read_bytes() == BOM + expected.encode(), "unexpected disk bytes")


def telemetry(state, commit):
    rows = []
    for path in (state / "logs").glob("nomder-app*.log"):
        assert path.stat().st_size <= 512 * 1024 + 4096
        raw = path.read_text("utf-8")
        for token in ("PRIVATE221", "zhong221", str(state.parent), str(state.parent).replace("\\", "\\\\")):
            assert token not in raw, "synthetic payload or path in application log"
        rows.extend(json.loads(line) for line in raw.splitlines() if line)
    version = next(row["fields"]["build_version"] for row in rows if row["event"] == "startup")
    assert version.endswith("+dev." + commit[:7]), "build mismatch"
    names = Counter(row["event"] for row in rows)
    assert names["open_batch"] and names["save_ok"]
    return dict(build=version, events=names)


def open_doc(binary, run, doc, state):
    return Inspector(binary, run, [doc], state=state, watching=False,
                     autosave=False, size=(1120, 800))


def edit(binary, run, commit, record, live=False):
    # Mouse focus, keyboard selection, IME composition or replacement, overlay isolation.
    doc = run / "PRIVATE221_edit.md"
    original = "PRIVATE221_alpha 中文😀"
    edited = "中" if live else "PRIVATE221_beta 中文😀"
    doc.write_bytes(BOM + original.encode())
    state = run / "profile"
    with open_doc(binary, run / "host", doc, state) as ui:
        ui.rpc("hello", timeout=45)
        tap(ui, "mode-live" if live else "mode-editor")
        tap(ui, "input")
        shortcut(ui, "a")
        selected = until(lambda: (node(ui, "input") or {}).get("selection"), "selection missing")
        assert selected[0] != selected[1]
        record("select-all", offsets=selected)
        if live:
            event(ui, type="ime", preedit="zhong221", cursor=[5, 5])
            assert doc.read_bytes() == BOM + original.encode()
            event(ui, type="ime", commit=edited)
        else:
            event(ui, type="paste", text=edited)
        save(ui, doc, edited)
        record("replace-save", disk=digest(doc))
        shortcut(ui, "z")
        save(ui, doc, original)
        record("undo-save", disk=digest(doc))
        shortcut(ui, "z", shift=True)
        save(ui, doc, edited)
        record("redo-save", disk=digest(doc))
        tap(ui, "more")
        until(lambda: node(ui, "exit"), "menu did not open")
        key(ui, "Escape")
        until(lambda: not node(ui, "exit"), "menu did not close")
        assert doc.read_bytes() == BOM + edited.encode()
        record("escape", **telemetry(state, commit))
    with open_doc(binary, run / "reopen", doc, run / "fresh") as ui:
        ui.rpc("hello", timeout=45)
        tap(ui, "mode-editor")
        toolbar["raw_source"](ui, edited)
        assert doc.read_bytes() == BOM + edited.encode()
        record("fresh-reopen", disk=digest(doc))


def history(binary, run, commit, record):
    # Retain independent cancel, verified restore, and external replacement journeys.
    cmd = [sys.executable, "-B", str(HERE / "verify-history-contract.py"), "--window",
           "--binary", str(binary), "--commit", commit, "--out", str(run / "journeys")]
    with (run / "replay.log").open("xb") as stdout:
        subprocess.run(cmd, check=True, stdout=stdout, stderr=subprocess.STDOUT)
    data = json.loads((run / "journeys/results.json").read_text("utf-8"))
    assert data["candidate_commit"] == commit and data["window"]
    assert data["binary_sha256"] == digest(binary) and len(data["checks"]) == 2
    record("restore-and-conflict", journeys=len(data["checks"]))


def check_frames(path, record):
    # Check samples from the window's own rendering stream, never the desktop.
    samples, variants, weak = 0, set(), []
    with Image.open(path) as image:
        for frame in ImageSequence.Iterator(image):
            w, h = frame.size
            body = frame.crop((w // 8, h // 3, 7 * w // 8, 4 * h // 5)).convert("L")
            lo, hi = body.getextrema()
            if hi - lo < 24:
                weak.append(samples)
            variants.add(hashlib.sha256(body.resize((128, 64)).tobytes()).digest())
            samples += 1
    record("render-samples", frames=samples, variants=len(variants), low_contrast=weak[:8])
    assert samples >= 3 and len(variants) >= 3 and not weak, "static or blank scroll frames"


def anchor(ui):
    n = node(ui, "input")
    assert n and n.get("focused"), "lost editor focus"
    return n["rect"][1] - n.get("scrolled", [0, 0])[1], n.get("selection")


def presented(ack, last):
    assert ack["presented"] and not ack["offscreen"], "missing window presentation"
    assert ack["frame"] > last, "frame did not advance"
    return ack["frame"]


def scroll(ui, record):
    """Require native presentation for each burst. Preserve the source selection."""
    start, selection = anchor(ui)
    assert selection and selection[0] != selection[1], "selection was not established"
    path = ui.folder / "wheel.gif"
    ui.rpc("record.start", dict(path=str(path), fps=24, maxDuration=12, maxBytes=32 << 20))
    try:
        last, previous_y = -1, start
        for batch in range(8):
            events = [dict(t=0, type="wheel", x=400, y=320, dy=-65, precise=True)] * 4
            before = time.perf_counter()
            ack = ui.rpc("input", dict(events=events, awaitFrame=True), timeout=15)
            elapsed = round((time.perf_counter() - before) * 1000, 2)
            # Pointer moves synthesized by Rune may add dispatches.
            assert ack["dispatched"] >= len(events)
            last = presented(ack, last)
            y, current = anchor(ui)
            record("wheel", batch=batch, frame=last, elapsed_ms=elapsed, dy=round(y - start, 2))
            assert current == selection, "wheel moved source selection"
            assert y < previous_y, "scroll stalled or reversed"
            previous_y = y
    finally:
        ui.rpc("record.stop", timeout=30)
    assert start - y > 100, "viewport did not scroll"
    check_frames(path, record)


def viewport(binary, run, commit, record):
    doc = run / "PRIVATE221_mixed.md"
    body = "".join(f"## Section {i}\r\n\r\n" + "长段落校验滚动锚点 mixed text 😀 " * 14 +
                   "\r\n\r\n- [ ] Task\r\n\r\n> Quote\r\n\r\n~~~rs\r\nlet n = 1;\r\n~~~\r\n\r\n"
                   for i in range(36)) + "End"
    doc.write_bytes(BOM + body.encode())
    state = run / "profile"
    with open_doc(binary, run / "host", doc, state) as ui:
        ui.rpc("hello", timeout=45)
        # A background window can use Rune's offscreen fallback when occluded.
        foreground = ui.rpc("window.foreground", {"confirm": True})
        assert foreground["foreground"] and not foreground["backgroundLocked"]
        record("window-foreground")
        tap(ui, "mode-split")
        until(lambda: node(ui, "input") and any((n.get("key") or "").startswith("heading-")
                                               for n in ui.tree()), "split panes not mounted")
        tap(ui, "workspace-toggle")
        until(lambda: node(ui, "files-panel"), "workspace missing")
        tap(ui, "mode-preview")
        until(lambda: not node(ui, "input") and node(ui, "files-panel"), "preview not ready")
        tap(ui, "workspace-toggle")
        until(lambda: not node(ui, "files-panel"), "workspace still open")
        tap(ui, "mode-editor")
        tap(ui, "input")
        before = sum(n.get("role") == "tab" for n in ui.tree())
        shortcut(ui, "n")
        until(lambda: sum(n.get("role") == "tab" for n in ui.tree()) > before, "new tab missing")
        shortcut(ui, "w")
        until(lambda: (node(ui, "input") or {}).get("text", "").endswith("End"), "old tab missing")
        record("split-preview-workspace-tab", bytes=doc.stat().st_size)
        ui.rpc("wait", {"idle": True, "timeout": 10})
        resized = ui.rpc("window.resize", {"width": 880, "height": 700, "awaitFrame": True})
        presented(resized, -1)
        assert resized["width"] == 880 and resized["height"] == 700
        record("resize", frame=resized["frame"])
        event(ui, type="wheel", x=400, y=320, dy=120, ctrl=True, precise=False)
        until(lambda: node(ui, "zoom-indicator-label"), "zoom indicator missing", seconds=2)
        record("ctrl-wheel-zoom")
        event(ui, type="tap", x=400, y=320)
        shortcut(ui, "Home")
        key(ui, "Right", shift=True)
        scroll(ui, record)
        assert doc.read_bytes() == BOM + body.encode()
        shortcut(ui, "End")
        event(ui, type="type", text="Z")
        save(ui, doc, body + "Z")
        shortcut(ui, "z")
        save(ui, doc, body)
        record("end-edit-undo", disk=digest(doc), **telemetry(state, commit))


def live(*args):
    edit(*args, live=True)


CASES = {"source": edit, "live": live, "history": history, "viewport": viewport}


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--binary", type=Path, required=True)
    ap.add_argument("--commit", required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--case", action="append", choices=CASES)
    a = ap.parse_args()
    if not __debug__:
        ap.error("assertions must be enabled")
    if len(a.commit) != 40 or not all(c in "0123456789abcdef" for c in a.commit):
        ap.error("pass the full commit SHA")
    head = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=HERE, text=True).strip()
    if head != a.commit:
        ap.error("the requested commit must match this checkout")
    binary, out = a.binary.resolve(), a.out.resolve()
    out.mkdir(parents=True)
    os.environ.update(NOMDER_TEST_WINDOW="1", NOMDER_REMOTE_IMAGES="0")
    report = dict(commit=a.commit, binary_sha256=digest(binary), platform=platform.platform(),
                  started=now(), cases={}, excluded=sorted(set(CASES) - set(a.case or CASES)),
                  manual=["physical-ime", "display-scanout"])

    def flush():
        (out / "matrix.json").write_text(json.dumps(report, indent=2) + "\n", "utf-8")

    def record(step, **fields):
        item["steps"].append(dict(time=now(), step=step, **fields))
        flush()

    for name in dict.fromkeys(a.case or CASES):
        run = out / name
        run.mkdir()
        item = report["cases"][name] = dict(status="running", steps=[], started=now())
        flush()
        try:
            if name == "viewport" and not shutil.which("ffmpeg"):
                item.update(status="skip", reason="ffmpeg missing")
            else:
                CASES[name](binary, run, a.commit, record)
                item["status"] = "pass"
        except Exception as exc:
            item.update(status="fail", error=type(exc).__name__,
                        line=traceback.extract_tb(exc.__traceback__)[-1].lineno)
            print(name, item["error"], "line", item["line"], file=sys.stderr)
        item["finished"] = now()
        print(name, item["status"], flush=True)
        flush()
    report["finished"] = now()
    report["binary_unchanged"] = digest(binary) == report["binary_sha256"]
    flush()
    return int(not report["binary_unchanged"] or
               any(item["status"] != "pass" for item in report["cases"].values()))


if __name__ == "__main__":
    sys.exit(main())
