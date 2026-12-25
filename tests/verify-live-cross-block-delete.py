#!/usr/bin/env python3
"""Real-window check: Live Edit cross-block selection deletion (Refs #110)
and empty task item Backspace/Enter. Synthetic fixtures only."""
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


USER_RAW = (
    "Intro\n\n**这三套是验收组合，不是模型上限。**\n\n"
    "- 同家族的兼容权重，通过新增清单项和回归测试接入。\n"
    "- 新家族若未编入运行库，先升级或重编运行库，再补清单、能力映射和实测。\n"
    "- 个别模型需要参考音频、额外组件或不同选项时，只扩对应能力的适配，不复制整套 Nosub 工作流。\n"
    "- 不同引擎的 GGUF 转换不假定可互换。\n\n"
    "## 3. 模块边界\n\n现有本地识别 / 对齐 / 配音入口\n"
)
USER_SHOWN = (
    "Intro\n\n这三套是验收组合，不是模型上限。\n\n"
    "同家族的兼容权重，通过新增清单项和回归测试接入。\n"
    "新家族若未编入运行库，先升级或重编运行库，再补清单、能力映射和实测。\n"
    "个别模型需要参考音频、额外组件或不同选项时，只扩对应能力的适配，不复制整套 Nosub 工作流。\n"
    "不同引擎的 GGUF 转换不假定可互换。\n\n"
    "3. 模块边界\n\n现有本地识别 / 对齐 / 配音入口\n"
)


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

    def selection_case(name, raw, shown, start, end, want_raw, want_shown, action="Delete", reverse=False, shot=None):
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
            a = blen(shown[: shown.index(start)])
            e_idx = shown.index(end, shown.index(start)) + len(end)
            b = blen(shown[:e_idx])
            sel = [b, a] if reverse else [a, b]
            drag(ui, sel[0], sel[1])
            idle(ui)
            if shot:
                screenshot(ui, run / "selected.png")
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
                save(ui, sink, "target:\n" + shown[shown.index(start):e_idx])
                H["tap_tab"](ui, doc.name)
                mode(ui, "live", want_shown)
            undo_redo(ui, doc, raw, want_raw, want_shown, shown)
            results.append({"case": name, "ok": True, "action": action, "reverse": reverse})
        finally:
            ui.__exit__(None, None, None)

    user_want_raw = "Intro\n\n\n\n## 3. 模块边界\n\n现有本地识别 / 对齐 / 配音入口\n"
    user_want_shown = "Intro\n\n\n\n3. 模块边界\n\n现有本地识别 / 对齐 / 配音入口\n"
    selection_case("user-bold-para-plus-4-items-delete", USER_RAW, USER_SHOWN, "这三套", "不假定可互换。", user_want_raw, user_want_shown, "Delete", shot=args.screenshot)
    selection_case("user-bold-para-plus-4-items-backspace-reverse", USER_RAW, USER_SHOWN, "这三套", "不假定可互换。", user_want_raw, user_want_shown, "Backspace", reverse=True)
    selection_case("user-bold-para-plus-4-items-cut", USER_RAW, USER_SHOWN, "这三套", "不假定可互换。", user_want_raw, user_want_shown, "Cut")
    # Partial: middle of bold paragraph to middle of third item.
    selection_case(
        "partial-bold-middle-to-item-middle", USER_RAW, USER_SHOWN, "组合", "个别模型",
        "Intro\n\n**这三套是验收**需要参考音频、额外组件或不同选项时，只扩对应能力的适配，不复制整套 Nosub 工作流。\n- 不同引擎的 GGUF 转换不假定可互换。\n\n## 3. 模块边界\n\n现有本地识别 / 对齐 / 配音入口\n",
        "Intro\n\n这三套是验收需要参考音频、额外组件或不同选项时，只扩对应能力的适配，不复制整套 Nosub 工作流。\n不同引擎的 GGUF 转换不假定可互换。\n\n3. 模块边界\n\n现有本地识别 / 对齐 / 配音入口\n",
        "Delete", reverse=True,
    )
    selection_case("heading-plus-paragraph", "Top\n\n# Head\n\nPara one\n\nTail\n", "Top\n\nHead\n\nPara one\n\nTail\n", "Head", "Para one", "Top\n\n\n\nTail\n", "Top\n\n\n\nTail\n", "Backspace")
    selection_case("list-plus-paragraph", "Top\n\n- a\n- b\n\nPara\n\nTail\n", "Top\n\na\nb\n\nPara\n\nTail\n", "a", "Para", "Top\n\n\n\nTail\n", "Top\n\n\n\nTail\n", "Delete", reverse=True)
    selection_case("quote-plus-paragraph", "Top\n\n> quote\n> more\n\nPara\n\nTail\n", "Top\n\nquote\nmore\n\nPara\n\nTail\n", "quote", "Para", "Top\n\n\n\nTail\n", "Top\n\n\n\nTail\n", "Cut")

    def caret_case(name, raw, shown, needle, inside, action, want_raw, want_shown):
        ui, doc, run = open_live(name, raw, shown)
        try:
            at = blen(shown[: shown.index(needle)]) + blen(inside)
            pointer(ui, at)
            idle(ui)
            key(ui, action)
            idle(ui)
            display(ui, want_shown)
            save(ui, doc, want_raw)
            exact(doc, want_raw)
            undo_redo(ui, doc, raw, want_raw, want_shown, shown)
            results.append({"case": name, "ok": True, "action": action})
        finally:
            ui.__exit__(None, None, None)

    for mark in ("[ ]", "[x]"):
        tag = "unchecked" if mark == "[ ]" else "checked"
        caret_case(f"empty-task-{tag}-standalone-backspace", f"- {mark} \n", "\n", "\n", "", "Backspace", "\n", "\n")
        caret_case(f"empty-task-{tag}-standalone-enter", f"- {mark} \n", "\n", "\n", "", "Enter", "\n", "\n")
        raw = f"- a\n- {mark} \n"
        caret_case(f"empty-task-{tag}-after-item-backspace", raw, "a\n\n", "a\n", "a\n", "Backspace", "- a\n\n", "a\n\n")
        caret_case(f"empty-task-{tag}-after-item-enter", raw, "a\n\n", "a\n", "a\n", "Enter", "- a\n\n", "a\n\n")
        raw = f"- a\n- {mark} \n\nPara\n"
        caret_case(f"empty-task-{tag}-followed-block-backspace", raw, "a\n\n\nPara\n", "a\n", "a\n", "Backspace", "- a\n\n\nPara\n", "a\n\n\nPara\n")
        caret_case(f"empty-task-{tag}-followed-block-enter", raw, "a\n\n\nPara\n", "a\n", "a\n", "Enter", "- a\n\n\n\nPara\n", "a\n\n\n\nPara\n")
        raw = f"- a\n  - {mark} \n"
        caret_case(f"empty-task-{tag}-nested-backspace", raw, "a\n\n", "a\n", "a\n", "Backspace", f"- a\n- {mark} \n", "a\n\n")
        caret_case(f"empty-task-{tag}-nested-enter", raw, "a\n\n", "a\n", "a\n", "Enter", "- a\n\n", "a\n\n")
        raw = f"- a\n  - {mark} \n  - b\n"
        caret_case(f"empty-task-{tag}-nested-sibling-backspace", raw, "a\n\nb\n", "a\n", "a\n", "Backspace", "- a\n\n  - b\n", "a\n\nb\n")
        caret_case(f"empty-task-{tag}-nested-sibling-enter", raw, "a\n\nb\n", "a\n", "a\n", "Enter", "- a\n  - b\n", "a\nb\n")

    (out / "results.json").write_text(json.dumps({"results": results}, indent=2) + "\n")
    print(json.dumps({"ok": True, "count": len(results), "results": results}, indent=2))
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except Exception as e:
        print(f"FAIL: {e}", file=sys.stderr)
        raise
