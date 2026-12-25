#!/usr/bin/env python3
"""Real-window matrix for #110 / #117 / #120 (edit-command layer)."""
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


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--binary", required=True, type=Path)
    ap.add_argument("--out", required=True, type=Path)
    ap.add_argument("--screenshot", required=True, type=Path)
    args = ap.parse_args()
    H = prep()
    Inspector = H["H"]["Inspector"]
    key = H["key"]
    until = H["until"]
    idle = H["idle"]
    mode = H["mode"]
    screenshot = H["screenshot"]
    display = H["display"]
    offset = H["offset"]
    pointer = H["pointer"]
    exact = H["exact"]
    save = H["save"]

    out = args.out
    out.mkdir(parents=True, exist_ok=True)
    results = []

    def run_case(name, raw, shown, prepare, want_raw, want_shown):
        run = out / name
        run.mkdir(parents=True, exist_ok=True)
        doc = run / "Doc.md"
        doc.write_bytes(BOM + raw.encode())
        with Inspector(
            args.binary.resolve(),
            run / "host",
            [doc],
            watching=True,
            autosave=False,
            size=(1120, 860),
            scale=1,
            theme="light",
            duration=180,
        ) as ui:
            ui.rpc("hello", timeout=45)
            mode(ui, "live", shown)
            prepare(ui)
            idle(ui)
            display(ui, want_shown)
            save(ui, doc, want_raw)
            exact(doc, want_raw)
            key(ui, "z", cmd=True)
            idle(ui)
            key(ui, "s", cmd=True)
            idle(ui)
            until(lambda: doc.read_bytes() == BOM + raw.encode(), f"{name}: undo restore")
            exact(doc, raw)
            results.append({"case": name, "ok": True})

    run_case(
        "117-backspace-trim",
        "First\n\n\nSecond\n",
        "First\n\n\nSecond\n",
        lambda ui: (pointer(ui, offset(ui, "Second")), key(ui, "Backspace")),
        "First\n\nSecond\n",
        "First\n\nSecond\n",
    )
    run_case(
        "120-heading-unwrap",
        "Para\n\n# Hello\n",
        "Para\n\nHello\n",
        lambda ui: (pointer(ui, offset(ui, "Hello")), key(ui, "Backspace")),
        "Para\n\nHello\n",
        "Para\n\nHello\n",
    )
    run_case(
        "120-quote-unwrap",
        "> quoted text\n\nAfter\n",
        "quoted text\n\nAfter\n",
        lambda ui: (pointer(ui, offset(ui, "quoted")), key(ui, "Backspace")),
        "quoted text\n\nAfter\n",
        "quoted text\n\nAfter\n",
    )
    run_case(
        "120-list-outdent",
        "- parent\n  - child\n- next\n",
        "parent\nchild\nnext\n",
        lambda ui: (pointer(ui, offset(ui, "child")), key(ui, "Backspace")),
        "- parent\n- child\n- next\n",
        "parent\nchild\nnext\n",
    )

    # #110 select-all + screenshot
    run = out / "110-select-all-delete"
    run.mkdir(parents=True, exist_ok=True)
    doc = run / "Doc.md"
    raw = "# Title\n\n- item\n\nPara\n"
    shown = "Title\n\nitem\n\nPara\n"
    doc.write_bytes(BOM + raw.encode())
    with Inspector(
        args.binary.resolve(),
        run / "host",
        [doc],
        watching=True,
        autosave=False,
        size=(1120, 860),
        scale=1,
        theme="light",
        duration=180,
    ) as ui:
        ui.rpc("hello", timeout=45)
        mode(ui, "live", shown)
        ui.tap("input")
        key(ui, "a", cmd=True)
        idle(ui)
        screenshot(ui, args.screenshot)
        key(ui, "Delete")
        idle(ui)
        display(ui, "")
        save(ui, doc, "")
        exact(doc, "")
        key(ui, "z", cmd=True)
        idle(ui)
        key(ui, "s", cmd=True)
        idle(ui)
        until(lambda: doc.read_bytes() == BOM + raw.encode(), "110: undo restore")
        exact(doc, raw)
        results.append({"case": "110-select-all-delete", "ok": True, "screenshot": str(args.screenshot)})

    (out / "results.json").write_text(json.dumps({"results": results}, indent=2) + "\n")
    print(json.dumps({"ok": True, "count": len(results), "results": results}, indent=2))
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except Exception as e:
        print(f"FAIL: {e}", file=sys.stderr)
        raise
