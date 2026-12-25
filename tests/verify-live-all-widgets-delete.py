#!/usr/bin/env python3
"""Real-window check (#148): every Live Edit block widget can be deleted and
restored with one Undo/Redo. Synthetic fixture only: heading, paragraph with
bold/italic/link/inline code, table, image, thematic break, display math,
Mermaid diagram, fenced code, blockquote, HTML block, bullet/ordered/task
lists. Each case is a real pointer drag or caret click plus a real key, then
the saved source bytes are compared exactly."""
from __future__ import annotations

import argparse
import json
import runpy
import sys
from pathlib import Path

BOM = b"\xef\xbb\xbf"
HERE = Path(__file__).resolve().parent
F = chr(96) * 3

TABLE = "| a | b |\n|---|---|\n| 1 | 2 |"
IMAGE = "![alt](img.png)"
RULE = "---"
MATH = "$$\nx^2\n$$"
MERMAID = F + "mermaid\ngraph TD; A-->B\n" + F
CODE = F + "rust\nlet a = 1;\n" + F
INTRO = "Intro **bold** *it* [link](https://example.invalid) `code`."
PARTS = [
    "# Widgets", INTRO, TABLE, IMAGE, RULE, MATH, MERMAID, CODE,
    "> quote line", "<div>html</div>", "- bullet", "1. ordered", "- [ ] task", "Tail",
]
RAW = "\n\n".join(PARTS) + "\n"
SHOWN = (
    "Widgets\n\nIntro bold it link code.\n" + "\n" * 11 + "let a = 1;\n\nquote line\n\n<div>html</div>\n\n"
    "bullet\n\nordered\n\ntask\n\nTail\n"
)
BASE = len("Widgets\n\nIntro bold it link code.\n")
ANCHOR = {"table": BASE + 1, "image": BASE + 3, "rule": BASE + 5, "math": BASE + 7, "mermaid": BASE + 9}
BLOCK_PARTS = [p for p in PARTS if p not in (TABLE, IMAGE, RULE, MATH, MERMAID)]
BLOCK_RAW = "\n\n".join(BLOCK_PARTS) + "\n"
BLOCK_SHOWN = SHOWN[:BASE] + "\n" + SHOWN[BASE + 11:]
SOURCE = {"table": TABLE, "image": IMAGE, "rule": RULE, "math": MATH, "mermaid": MERMAID}


def prep():
    mod = runpy.run_path(str(HERE / "verify-live-boundaries.py"))
    mod["bind"](HERE)
    g = mod["bind"].__globals__
    g["HELPER_DIR"] = HERE
    return g


def drop_row(raw: str, part: str) -> str:
    """The widget row and its own row break go; blank separators remain."""
    out = raw.replace("\n\n" + part + "\n", "\n\n", 1)
    assert out != raw, part
    return out


def drop_block(raw: str, part: str) -> str:
    """Blank row above through the row below: one separator survives."""
    out = raw.replace("\n\n" + part + "\n\n", "\n\n", 1)
    assert out != raw, part
    return out


def shown_without_rows(shown: str, start: int, end: int) -> str:
    return shown[:start] + shown[end:]


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--binary", required=True, type=Path)
    ap.add_argument("--out", required=True, type=Path)
    ap.add_argument("--screenshot", required=True, type=Path)
    args = ap.parse_args()
    H = prep()
    Inspector = H["H"]["Inspector"]
    key, idle, mode, screenshot = H["key"], H["idle"], H["mode"], H["screenshot"]
    display, pointer, drag, exact, save = H["display"], H["pointer"], H["drag_between"], H["exact"], H["save"]
    out = args.out
    out.mkdir(parents=True, exist_ok=True)
    results = []

    base = {"raw": RAW, "shown": SHOWN}

    def open_live(name, extra=(), raw=RAW, shown=SHOWN):
        run = out / name
        run.mkdir(parents=True, exist_ok=True)
        doc = run / "Widgets.md"
        base["raw"], base["shown"] = raw, shown
        doc.write_bytes(BOM + raw.encode())
        ui = Inspector(
            args.binary.resolve(), run / "host", [doc, *extra],
            watching=True, autosave=False, size=(1120, 860), scale=1,
            theme="light", duration=600,
        ).__enter__()
        ui.rpc("hello", timeout=45)
        if extra:
            H["tap_tab"](ui, doc.name)
        mode(ui, "live", shown)
        return ui, doc

    def no_refusal(ui):
        bad = [e.get("text") for e in ui.tree() if e.get("text") and ("Cannot safely" in e["text"] or "Cannot cut" in e["text"])]
        assert not bad, bad

    def check(ui, doc, name, want_raw, want_shown=None):
        idle(ui)
        no_refusal(ui)
        if want_shown is not None:
            display(ui, want_shown)
        save(ui, doc, want_raw)
        exact(doc, want_raw)
        # One Undo restores the exact source, one Redo reapplies, Undo again.
        key(ui, "z", cmd=True)
        idle(ui)
        display(ui, base["shown"])
        save(ui, doc, base["raw"])
        exact(doc, base["raw"])
        key(ui, "z", cmd=True, shift=True)
        idle(ui)
        save(ui, doc, want_raw)
        exact(doc, want_raw)
        key(ui, "z", cmd=True)
        idle(ui)
        display(ui, base["shown"])
        save(ui, doc, base["raw"])
        exact(doc, base["raw"])
        results.append({"case": name, "ok": True})
        print("PASS", name, flush=True)

    def gesture(ui, doc, name, at, k, want_raw):
        pointer(ui, at)
        idle(ui)
        key(ui, k)
        check(ui, doc, name, want_raw)

    def selection(ui, doc, name, a, b, k, want_raw, want_shown=None, shot=None, preshot=None):
        drag(ui, a, b)
        idle(ui)
        if preshot:
            screenshot(ui, preshot)
        if k == "Cut":
            key(ui, "x", cmd=True)
        else:
            key(ui, k)
        idle(ui)
        if shot:
            no_refusal(ui)
            screenshot(ui, shot)
        check(ui, doc, name, want_raw, want_shown)

    # 1. Anchored widgets: table, image, thematic break, math, Mermaid.
    for w, at in ANCHOR.items():
        ui, doc = open_live(f"{w}")
        try:
            part = SOURCE[w]
            block = drop_block(RAW, part)
            row = drop_row(RAW, part)
            first = w == "table"
            selection(ui, doc, f"{w}-blank-above-through-row-below-delete", at - 1, at + 1, "Delete", block,
                      shown_without_rows(SHOWN, at - 1, at + 1),
                      shot=args.screenshot if first else None, preshot=out / "table-selected.png" if first else None)
            selection(ui, doc, f"{w}-reverse-drag-backspace", at + 1, at - 1, "Backspace", block)
            selection(ui, doc, f"{w}-row-drag-delete", at, at + 1, "Delete", row)
            gesture(ui, doc, f"{w}-backspace-on-row-after", at + 1, "Backspace", row)
            gesture(ui, doc, f"{w}-delete-at-end-of-row-before", at - 1, "Delete", row)
        finally:
            ui.__exit__(None, None, None)

    # 2. Cut a table: the clipboard carries its exact Markdown.
    run = out / "table-cut"
    run.mkdir(parents=True, exist_ok=True)
    sink = run / "Sink.md"
    sink.write_bytes(BOM + b"target:\n")
    ui, doc = open_live("table-cut", [sink])
    try:
        at = ANCHOR["table"]
        drag(ui, at - 1, at + 1)
        idle(ui)
        key(ui, "x", cmd=True)
        idle(ui)
        no_refusal(ui)
        want = drop_block(RAW, TABLE)
        save(ui, doc, want)
        exact(doc, want)
        H["tap_tab"](ui, sink.name)
        mode(ui, "editor", "target:\n")
        key(ui, "End", cmd=True)
        key(ui, "v", cmd=True)
        idle(ui)
        key(ui, "s", cmd=True)
        H["until"](lambda: TABLE.encode() in sink.read_bytes(), "pasted table Markdown saved")
        pasted = sink.read_bytes().decode("utf-8-sig")
        assert pasted.startswith("target:\n") and TABLE in pasted, pasted
        H["tap_tab"](ui, doc.name)
        mode(ui, "live", shown_without_rows(SHOWN, at - 1, at + 1))
        key(ui, "z", cmd=True)
        idle(ui)
        display(ui, SHOWN)
        save(ui, doc, RAW)
        exact(doc, RAW)
        results.append({"case": "table-cut-clipboard-markdown", "ok": True})
        print("PASS table-cut-clipboard-markdown", flush=True)
    finally:
        ui.__exit__(None, None, None)

    # 3. Text blocks: heading, paragraph, code, quote, HTML, lists.
    # Anchored widgets are covered above; this fixture keeps every text block
    # inside one viewport so both drag endpoints are co-visible.
    ui, doc = open_live("blocks", raw=BLOCK_RAW, shown=BLOCK_SHOWN)
    try:
        selection(ui, doc, "heading-text-delete", 0, len("Widgets"), "Delete", BLOCK_RAW.replace("# Widgets", "", 1))
        def rows(text):
            s = BLOCK_SHOWN.index(text)
            return s - 1, s + len(text) + 1
        for name, text, part in (
            ("paragraph", "Intro bold it link code.", INTRO),
            ("code", "let a = 1;", CODE),
            ("quote", "quote line", "> quote line"),
            ("html", "<div>html</div>", "<div>html</div>"),
            ("bullet", "bullet", "- bullet"),
            ("ordered", "ordered", "1. ordered"),
            ("task", "task", "- [ ] task"),
        ):
            a, b = rows(text)
            selection(ui, doc, f"{name}-blank-above-through-row-below-delete", a, b, "Delete", drop_block(BLOCK_RAW, part))
        s = BLOCK_SHOWN.index("let a = 1;")
        selection(ui, doc, "code-body-row-backspace", s, s + len("let a = 1;") + 1, "Backspace", drop_row(BLOCK_RAW, CODE))
    finally:
        ui.__exit__(None, None, None)

    # Select all across every widget kind in the full fixture.
    ui, doc = open_live("select-all")
    try:
        key(ui, "a", cmd=True)
        idle(ui)
        key(ui, "Delete")
        check(ui, doc, "select-all-delete", "", "")
    finally:
        ui.__exit__(None, None, None)

    # 4. Partial cut into fenced code stays refused, source unchanged.
    ui, doc = open_live("partial-code-refused")
    try:
        a = SHOWN.index("Intro")
        b = SHOWN.index("let a") + 3
        drag(ui, a, b)
        idle(ui)
        key(ui, "Delete")
        idle(ui)
        display(ui, SHOWN)
        save(ui, doc, RAW)
        exact(doc, RAW)
        results.append({"case": "partial-into-code-refused", "ok": True})
        print("PASS partial-into-code-refused", flush=True)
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
