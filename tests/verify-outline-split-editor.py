#!/usr/bin/env python3
"""Issue #45: Outline navigation in Split mode must scroll the preview and the source editor."""
import json
import os
from pathlib import Path
import subprocess
import sys
import time
import tempfile

ROOT = Path(__file__).resolve().parents[1]
APP = Path(sys.argv[1] if len(sys.argv) > 1 else ROOT / "target/debug/nomder").resolve()
PASSED = 0
# Debug builds spend ~100 s per run on the wrapped CJK/CRLF document (single frames
# take several seconds), so the per-run bound only guards against real hangs.
RUN_TIMEOUT = float(os.environ.get("NOMDER_VERIFY_RUN_TIMEOUT", "300"))


def check(condition, message):
    global PASSED
    assert condition, message
    PASSED += 1
    print("PASS:", message)


def documents(tmp):
    ascii_doc = "".join(f"# Section {i:02}\n\n" + "Plain paragraph text between headings.\n\n" * 6
                        for i in range(40))
    cjk = "".join(f"# 章节 {i:02}\r\n\r\n" + ("这是一段很长的中文段落，用来让编辑器里的源码行自动换行，检验换行后的定位是否准确。" * 4 + "\r\n\r\n") * 6
                  for i in range(40))
    windowed = "".join(f"# Chapter {i:03}\n\n" + "Section text that keeps chunks far apart. " * 6 + "\n\n"
                       for i in range(305))
    out = {}
    for name, text in (("ascii.md", ascii_doc), ("cjk-crlf.md", cjk), ("windowed.md", windowed)):
        path = tmp / name
        path.write_bytes(text.encode("utf-8"))
        out[name] = path
    return out


def shortcut(t):
    return {"t": t, "type": "key", "name": "o", "cmd": True, "shift": True}


def goto(events, t, index, activate=True):
    """Focus the Outline, move to row `index` from the top and press Enter."""
    events.append(shortcut(t))
    events.append({"t": t + 0.2, "type": "key", "name": "Home"})
    t += 0.3
    for _ in range(index):
        events.append({"t": t, "type": "key", "name": "Down"})
        t += 0.04
    if activate:
        events.append({"t": t + 0.2, "type": "key", "name": "Enter"})
    return t + 0.6


def run(tmp, label, path, events, size="1200x800"):
    tree = tmp / f"{label}.json"
    script = tmp / f"{label}-events.json"
    script.write_text(json.dumps(events))
    env = dict(os.environ, NOMDER_STATE_DIR=str(tmp / f"state-{label}"),
               NOMDER_REMOTE_IMAGES="0", NOMDER_AUTO_SAVE="0")
    # Snapshot shortly after the last scripted event instead of a fixed --at.
    at = max((e["t"] for e in events), default=0.0) + 0.8
    started = time.monotonic()
    proc = subprocess.run([str(APP), str(path), "--size", size, "--at", f"{at:.2f}",
                           "--script", str(script), "--snap", str(tmp / f"{label}.png"),
                           "--tree", str(tree)], env=env, cwd=ROOT, capture_output=True,
                          text=True, timeout=RUN_TIMEOUT)
    print(f"  run {label}: {time.monotonic() - started:.1f}s (--at {at:.2f})", flush=True)
    assert proc.returncode == 0 and tree.is_file(), proc.stderr
    return json.loads(tree.read_text())["elements"]


def node(elements, key):
    found = next((e for e in elements if e.get("key") == key), None)
    assert found is not None, f"missing {key}"
    return found


def doc_id(elements):
    for e in elements:
        key = e.get("key") or ""
        # The scrollbar wrapper is keyed "editor-scroll-{id}-scroll-area" (#52).
        if key.startswith("editor-scroll-") and not key.endswith("-scroll-area"):
            return key.removeprefix("editor-scroll-")
    raise AssertionError("editor pane missing")


def editor_shift(elements, ident):
    """How far the source text moved up inside the editor viewport, in points."""
    pane = node(elements, f"editor-scroll-{ident}")
    source = next(e for e in elements if e.get("key") == "input" and e["path"].startswith(pane["path"]))
    return pane["rect"][1] - source["rect"][1]


def preview_heading_visible(elements, ident, index):
    pane = node(elements, f"scroll-{ident}")
    anchor = next((e for e in elements if e.get("key") == f"heading-{ident}-{index}"), None)
    if anchor is None:
        return False
    top, height = pane["rect"][1], pane["rect"][3]
    # The heading counts as shown when any part of it lies inside the preview viewport
    # (scroll-into-view can leave its top a few points above the viewport edge).
    anchor_top, anchor_height = anchor["rect"][1], anchor["rect"][3]
    return anchor_top + anchor_height > top and anchor_top < top + height


def split_outline(tmp, label, path, index, click=False):
    events = [{"t": .3, "type": "tap", "key": "mode-split"},
              {"t": .6, "type": "tap", "key": "outline-direct"}]
    if click:
        # Resolve the row key after the outline is open; ids are stable per process.
        probe = run(tmp, f"{label}-probe", path, events)
        ident = doc_id(probe)
        events.append({"t": 1.0, "type": "tap", "key": f"toc-{ident}-{index}"})
    else:
        goto(events, 0.9, index)
    return run(tmp, label, path, events)


def main():
    with tempfile.TemporaryDirectory(prefix="nomder-outline-split-") as work:
        tmp = Path(work)
        docs = documents(tmp)
        originals = {name: p.read_bytes() for name, p in docs.items()}

        for name in ("ascii.md", "cjk-crlf.md"):
            path = docs[name]
            start = split_outline(tmp, f"{name}-start", path, 0)
            ident = doc_id(start)
            base = editor_shift(start, ident)

            far = split_outline(tmp, f"{name}-enter", path, 20)
            check(preview_heading_visible(far, ident, 20), f"{name}: Enter on Outline row 20 shows the heading in the preview")
            moved = editor_shift(far, ident)
            check(moved > base + 500, f"{name}: Enter on Outline row 20 scrolled the editor ({base:.1f} -> {moved:.1f})")

            clicked = split_outline(tmp, f"{name}-click", path, 12, click=True)
            check(preview_heading_visible(clicked, ident, 12), f"{name}: clicking Outline row 12 shows the heading in the preview")
            clicked_shift = editor_shift(clicked, ident)
            check(base + 200 < clicked_shift < moved, f"{name}: clicking Outline row 12 scrolled the editor ({clicked_shift:.1f})")

            events = [{"t": .3, "type": "tap", "key": "mode-split"},
                      {"t": .6, "type": "tap", "key": "outline-direct"}]
            t = goto(events, 0.9, 20)
            probe = run(tmp, f"{name}-top-probe", path, events)
            ident = doc_id(probe)
            events.append({"t": t + 0.2, "type": "tap", "key": f"toc-{ident}-0"})
            back = run(tmp, f"{name}-back", path, events)
            back_shift = editor_shift(back, ident)
            check(abs(back_shift - base) < 3, f"{name}: clicking Outline row 0 returns the editor to the top ({back_shift:.1f})")

        path = docs["windowed.md"]
        start = split_outline(tmp, "windowed-start", path, 0)
        ident = doc_id(start)
        base = editor_shift(start, ident)
        far = split_outline(tmp, "windowed-enter", path, 150)
        moved = editor_shift(far, ident)
        check(moved > base + 500, f"windowed preview: Enter on Outline row 150 scrolled the editor ({base:.1f} -> {moved:.1f})")
        heading = next((e for e in far if e.get("role") == "heading" and e.get("text") == "Chapter 150"), None)
        pane = node(far, f"scroll-{ident}")
        check(heading is not None and pane["rect"][1] - 1 <= heading["rect"][1] < pane["rect"][1] + pane["rect"][3],
              "windowed preview: Outline row 150 shows Chapter 150 in the preview")

        # Preview-only navigation keeps working and never queues an editor reveal.
        events = [{"t": .3, "type": "tap", "key": "mode-split"},
                  {"t": .6, "type": "tap", "key": "outline-direct"}]
        t = goto(events, 0.9, 20)
        events.append({"t": t, "type": "tap", "key": "mode-preview"})
        goto(events, t + 0.4, 5)
        events.append({"t": t + 1.6, "type": "tap", "key": "mode-split"})
        preview_only = run(tmp, "preview-only", docs["ascii.md"], events)
        ident = doc_id(preview_only)
        check(preview_heading_visible(preview_only, ident, 5),
              "preview-only Outline navigation still moves the preview to the chosen heading")

        check(all(p.read_bytes() == originals[name] for name, p in docs.items()), "Markdown sources on disk are unchanged")
    print(f"{PASSED} checks passed")


if __name__ == "__main__":
    main()
