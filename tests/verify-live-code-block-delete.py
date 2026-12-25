#!/usr/bin/env python3
"""Real-window check: deleting fenced code blocks in Live Edit (#145).
Synthetic fixtures only."""
from __future__ import annotations

import argparse
import json
import runpy
import sys
from pathlib import Path

BOM = b"\xef\xbb\xbf"
HERE = Path(__file__).resolve().parent


def prep():
    mod = runpy.run_path(str(HERE / "verify-live-boundaries.py"))
    mod["bind"](HERE)
    g = mod["bind"].__globals__
    g["HELPER_DIR"] = HERE
    return g


def blen(s: str) -> int:
    return len(s.encode())


F = chr(96) * 3
RAW = (
    "## 3. 模块边界\n\n现有本地识别 / 对齐 / 配音入口\n\n"
    + F + "\n"
    "→ Nosub 任务层：输入快照、排队、取消、进度、提交与撤销\n"
    "→ AudioCppBackend：加载模块、模型加载、会话、请求、结果复制、错误映射\n"
    "→ audiocpp.dll：上游 C ABI 与推理。\n"
    + F + "\n\n"
    "### 3.1 Nosub 任务层\n\n"
    "负责媒体解码。\n"
)
SHOWN = (
    "3. 模块边界\n\n现有本地识别 / 对齐 / 配音入口\n\n"
    "→ Nosub 任务层：输入快照、排队、取消、进度、提交与撤销\n"
    "→ AudioCppBackend：加载模块、模型加载、会话、请求、结果复制、错误映射\n"
    "→ audiocpp.dll：上游 C ABI 与推理。\n\n"
    "3.1 Nosub 任务层\n\n"
    "负责媒体解码。\n"
)
CODE_FIRST = "→ Nosub 任务层"
CODE_LAST = "→ audiocpp.dll：上游 C ABI 与推理。"


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--binary", required=True, type=Path)
    ap.add_argument("--out", required=True, type=Path)
    ap.add_argument("--screenshot", required=True, type=Path)
    args = ap.parse_args()
    H = prep()
    Inspector = H["H"]["Inspector"]
    key = H["key"]
    idle = H["idle"]
    mode = H["mode"]
    screenshot = H["screenshot"]
    display = H["display"]
    pointer = H["pointer"]
    drag = H["drag_between"]
    exact = H["exact"]
    save = H["save"]

    out = args.out
    out.mkdir(parents=True, exist_ok=True)
    results = []

    def open_live(name, raw, shown, docs_extra=()):
        run = out / name
        run.mkdir(parents=True, exist_ok=True)
        doc = run / "Doc.md"
        doc.write_bytes(BOM + raw.encode())
        docs = [doc, *docs_extra]
        ui = Inspector(
            args.binary.resolve(), run / "host", docs,
            watching=True, autosave=False, size=(1120, 860), scale=1,
            theme="light", duration=240,
        ).__enter__()
        ui.rpc("hello", timeout=45)
        if docs_extra:
            H["tap_tab"](ui, doc.name)
        mode(ui, "live", shown)
        return ui, doc, run

    def undo_redo(ui, doc, raw, want_raw, want_shown, shown):
        key(ui, "z", cmd=True)
        idle(ui)
        display(ui, shown)
        save(ui, doc, raw)
        exact(doc, raw)
        key(ui, "z", cmd=True, shift=True)
        idle(ui)
        display(ui, want_shown)
        save(ui, doc, want_raw)
        exact(doc, want_raw)

    def offsets(shown, start, end):
        s_idx = shown.index(start)
        e_idx = shown.index(end, s_idx) + len(end)
        return blen(shown[:s_idx]), blen(shown[:e_idx]), s_idx, e_idx

    def selection_case(name, raw, shown, start, end, want_raw, want_shown, action="Delete", reverse=False, shot=None, preshot=None):
        extra = []
        sink = None
        if action == "Cut":
            sink_dir = out / name
            sink_dir.mkdir(parents=True, exist_ok=True)
            sink = sink_dir / "Sink.md"
            sink.write_bytes(BOM + b"target:\n")
            extra = [sink]
        ui, doc, run = open_live(name, raw, shown, extra)
        try:
            a, b, s_idx, e_idx = offsets(shown, start, end)
            sel = [b, a] if reverse else [a, b]
            drag(ui, sel[0], sel[1])
            idle(ui)
            if preshot:
                screenshot(ui, preshot)
            if action == "Cut":
                key(ui, "x", cmd=True)
            else:
                key(ui, action)
            idle(ui)
            display(ui, want_shown)
            save(ui, doc, want_raw)
            exact(doc, want_raw)
            status = [e.get("text") for e in ui.tree() if e.get("text") and "Cannot safely delete" in e["text"]]
            assert not status, status
            if shot:
                screenshot(ui, shot)
            if action == "Cut":
                H["tap_tab"](ui, sink.name)
                mode(ui, "editor", "target:\n")
                key(ui, "End", cmd=True)
                key(ui, "v", cmd=True)
                idle(ui)
                save(ui, sink, "target:\n" + shown[s_idx:e_idx])
                H["tap_tab"](ui, doc.name)
                mode(ui, "live", want_shown)
            undo_redo(ui, doc, raw, want_raw, want_shown, shown)
            results.append({"case": name, "ok": True, "action": action, "reverse": reverse})
            print("PASS", name, flush=True)
        finally:
            ui.__exit__(None, None, None)

    # 1. Screenshot scenario: blank line above the code block through the end of the code block.
    shot_want_raw = "## 3. 模块边界\n\n现有本地识别 / 对齐 / 配音入口\n\n\n### 3.1 Nosub 任务层\n\n负责媒体解码。\n"
    shot_want_shown = "3. 模块边界\n\n现有本地识别 / 对齐 / 配音入口\n\n\n3.1 Nosub 任务层\n\n负责媒体解码。\n"
    for action, reverse in (("Delete", False), ("Backspace", True), ("Cut", False)):
        selection_case(
            f"screenshot-blank-above-through-code-{action.lower()}{'-reverse' if reverse else ''}",
            RAW, SHOWN, "\n" + CODE_FIRST, CODE_LAST, shot_want_raw, shot_want_shown, action, reverse,
            shot=args.screenshot if action == "Delete" else None,
            preshot=out / "selected.png" if action == "Delete" else None,
        )

    # 2. All visible text of the code block itself: the fence goes away too.
    body_want_raw = "## 3. 模块边界\n\n现有本地识别 / 对齐 / 配音入口\n\n\n\n### 3.1 Nosub 任务层\n\n负责媒体解码。\n"
    body_want_shown = "3. 模块边界\n\n现有本地识别 / 对齐 / 配音入口\n\n\n\n3.1 Nosub 任务层\n\n负责媒体解码。\n"
    for action, reverse in (("Delete", False), ("Backspace", False), ("Cut", True)):
        selection_case(
            f"whole-code-body-{action.lower()}{'-reverse' if reverse else ''}",
            RAW, SHOWN, CODE_FIRST, CODE_LAST, body_want_raw, body_want_shown, action, reverse,
        )

    # 3. Code block together with adjacent blocks.
    para_want_raw = "## 3. 模块边界\n\n\n\n### 3.1 Nosub 任务层\n\n负责媒体解码。\n"
    para_want_shown = "3. 模块边界\n\n\n\n3.1 Nosub 任务层\n\n负责媒体解码。\n"
    for action in ("Delete", "Backspace", "Cut"):
        selection_case(f"paragraph-plus-code-{action.lower()}", RAW, SHOWN, "现有本地识别", CODE_LAST, para_want_raw, para_want_shown, action)
    sub_want_raw = "## 3. 模块边界\n\n现有本地识别 / 对齐 / 配音入口\n\n\n\n负责媒体解码。\n"
    sub_want_shown = "3. 模块边界\n\n现有本地识别 / 对齐 / 配音入口\n\n\n\n负责媒体解码。\n"
    for action in ("Delete", "Backspace", "Cut"):
        selection_case(f"code-plus-subheading-{action.lower()}", RAW, SHOWN, CODE_FIRST, "3.1 Nosub 任务层", sub_want_raw, sub_want_shown, action, action == "Backspace")
    head_want_raw = "\n\n### 3.1 Nosub 任务层\n\n负责媒体解码。\n"
    head_want_shown = "\n\n3.1 Nosub 任务层\n\n负责媒体解码。\n"
    selection_case("heading-through-code", RAW, SHOWN, "3. 模块边界", CODE_LAST, head_want_raw, head_want_shown, "Delete")

    # 4. Empty fenced code block: collapsed Backspace / Delete removes the fence.
    empty_raw = "Para\n\n" + F + "\n\n" + F + "\n\nTail\n"
    empty_shown = "Para\n\n\n\nTail\n"
    empty_want = "Para\n\n\n\nTail\n"

    def caret_case(name, raw, shown, at, action, want_raw):
        ui, doc, run = open_live(name, raw, shown)
        try:
            pointer(ui, at)
            idle(ui)
            key(ui, action)
            idle(ui)
            save(ui, doc, want_raw)
            exact(doc, want_raw)
            undo_redo(ui, doc, raw, want_raw, shown, shown)
            results.append({"case": name, "ok": True, "action": action})
            print("PASS", name, flush=True)
        finally:
            ui.__exit__(None, None, None)

    at = blen("Para\n\n")
    caret_case("empty-code-backspace", empty_raw, empty_shown, at, "Backspace", empty_want)
    caret_case("empty-code-delete", empty_raw, empty_shown, at, "Delete", empty_want)

    # Partial crossing into a code block stays refused and unchanged.
    ui, doc, run = open_live("partial-paragraph-into-code-refused", RAW, SHOWN)
    try:
        a, b, _, _ = offsets(SHOWN, "现有本地识别", "→ Audio")
        drag(ui, a, b)
        idle(ui)
        key(ui, "Delete")
        idle(ui)
        display(ui, SHOWN)
        save(ui, doc, RAW)
        exact(doc, RAW)
        results.append({"case": "partial-paragraph-into-code-refused", "ok": True, "action": "Delete"})
        print("PASS partial-paragraph-into-code-refused", flush=True)
    finally:
        ui.__exit__(None, None, None)

    (out / "results.json").write_text(json.dumps({"results": results}, indent=2) + "\n")
    print(json.dumps({"ok": True, "count": len(results)}, indent=2))
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except Exception as e:
        print(f"FAIL: {e}", file=sys.stderr)
        raise
