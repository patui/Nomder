#!/usr/bin/env python3
"""Real-window matrix for #113 / #114 / #115 / #119 / #124 (Framework 1 literal input)."""
from __future__ import annotations
import argparse, json, runpy, sys
from pathlib import Path

BOM = b"\xef\xbb\xbf"
HERE = Path(__file__).resolve().parent

def prep():
    mod = runpy.run_path(str(HERE / "verify-live-boundaries.py"))
    mod["bind"](HERE)
    g = mod["bind"].__globals__
    g["HELPER_DIR"] = HERE
    return g

def assert_pipe_cell(tree, target, expected):
    # #174 mounts a native 2x2 grid. The outer field holds the line break.
    visible = [n for n in tree if n.get("opacity", 1) > .5]
    cells = [(n.get("key"), n["role"]) for n in visible
             if n.get("role") in ("cell", "columnheader")]
    grid = {f"live-table-cell-0-{row}-{col}": "cell" if row else "columnheader"
            for row in range(2) for col in range(2)}
    assert len(cells) == 4 and dict(cells) == grid, cells
    inputs = [n for n in visible if n.get("key") == target + "-input"]
    assert len(inputs) == 1 and inputs[0].get("focused"), f"expected focus in {target}"
    assert inputs[0].get("text") == expected, f"wrong rendered text in {target}"


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--binary", required=True, type=Path)
    ap.add_argument("--out", required=True, type=Path)
    ap.add_argument("--screenshot", required=True, type=Path)
    args = ap.parse_args()
    H = prep()
    Inspector = H["H"]["Inspector"]
    key, idle, mode = H["key"], H["idle"], H["mode"]
    until, screenshot, display = H["until"], H["screenshot"], H["display"]
    offset, pointer, exact, save, node = H["offset"], H["pointer"], H["exact"], H["save"], H["node"]
    event = H["event"]
    out = args.out
    out.mkdir(parents=True, exist_ok=True)
    results = []

    def type_text(ui, text):
        for ch in text:
            ui.rpc("input", {"event": {"type": "type", "text": ch}})
            idle(ui)

    def pending(ui):
        return any((n.get("key") or "") in ("live-copy-pending", "live-cell-copy-pending") for n in ui.tree())

    def run_case(name, raw, shown, prepare, want_raw, want_shown, shot=False, undo_to=None, *, cell=None):
        run = out / name
        run.mkdir(parents=True, exist_ok=True)
        doc = run / "Doc.md"
        doc.write_bytes(BOM + raw.encode())
        with Inspector(args.binary.resolve(), run / "host", [doc], watching=True, autosave=False,
                       size=(1120, 860), scale=1, theme="light", duration=240) as ui:
            ui.rpc("hello", timeout=45)
            mode(ui, "live", shown)
            prepare(ui, type_text, event)
            idle(ui)
            assert not pending(ui), f"{name}: pending recovery shown"
            if cell is None:
                display(ui, want_shown)
            else:
                assert_pipe_cell(ui.tree(), cell, want_shown)
            if shot:
                screenshot(ui, args.screenshot)
            save(ui, doc, want_raw)
            exact(doc, want_raw)
            key(ui, "z", cmd=True)
            idle(ui)
            key(ui, "s", cmd=True)
            idle(ui)
            back = raw if undo_to is None else undo_to
            until(lambda: doc.read_bytes() == BOM + back.encode(), f"{name}: undo")
            results.append({"case": name, "ok": True, "saved": want_raw})
            print("PASS", name, repr(want_raw), flush=True)

    def at_source_start(ui):
        ui.tap("input")
        key(ui, "Home", cmd=True)
        idle(ui)

    # #113 empty heading: caret after '# '
    def heading(ui, tt, ev):
        at_source_start(ui)
        key(ui, "End")
        idle(ui)
        tt(ui, "T")
    run_case("113-empty-heading", "# \n\nAlpha\n", "# \n\nAlpha\n", heading, "# T\n\nAlpha\n", "T\n\nAlpha\n")

    def heading_ime(ui, tt, ev):
        at_source_start(ui)
        key(ui, "End")
        idle(ui)
        ev(ui, type="ime", preedit="zhong", cursor=[5, 5])
        idle(ui)
        ev(ui, type="ime", commit="中")
    run_case("113-empty-heading-ime", "## \n\nAlpha\n", "## \n\nAlpha\n", heading_ime, "## 中\n\nAlpha\n", "中\n\nAlpha\n")

    # #114 markers on blank line
    for m in ["-", "*", "+", ">"]:
        def mk(ui, tt, ev, m=m):
            at_source_start(ui)
            tt(ui, m)
        run_case(f"114-blank-{ord(m)}", "\n\nAlpha\n", "\n\nAlpha\n", mk, f"{m}\n\nAlpha\n", "\n\nAlpha\n")

    def ordered(ui, tt, ev):
        at_source_start(ui)
        tt(ui, "1.")
    run_case("114-ordered", "\n\nAlpha\n", "\n\nAlpha\n", ordered, "1.\n\nAlpha\n", "\n\nAlpha\n", undo_to="1\n\nAlpha\n")

    def paste_marker(ui, tt, ev):
        at_source_start(ui)
        key(ui, "Down")
        key(ui, "Down")
        idle(ui)
        ev(ui, type="paste", text="-")
    run_case("114-paste-marker", "Alpha\n\n\nOmega\n", "Alpha\n\n\nOmega\n", paste_marker, "Alpha\n\n-\nOmega\n", "Alpha\n\n\nOmega\n")

    def list_continue(ui, tt, ev):
        at_source_start(ui)
        tt(ui, "- item")
    run_case("114-marker-then-text", "\n\nAlpha\n", "\n\nAlpha\n", list_continue, "- item\n\nAlpha\n", "item\n\nAlpha\n", undo_to="- ite\n\nAlpha\n")

    # #115 completing inline syntax
    def end_of_beta(ui):
        pointer(ui, offset(ui, "beta", inside=4))
        idle(ui)

    for typed, want_raw, want_shown in [
        ("**b**", "Alpha beta**b**\n", "Alpha betab\n"),
        ("*s*", "Alpha beta*s*\n", "Alpha betas\n"),
        ("`s`", "Alpha beta`s`\n", "Alpha betas\n"),
        ("~~s~~", "Alpha beta~~s~~\n", "Alpha betas\n"),
        ("[a](b)", "Alpha beta[a](b)\n", "Alpha betaa\n"),
    ]:
        def mk(ui, tt, ev, typed=typed):
            end_of_beta(ui)
            tt(ui, typed)
        run_case("115-type-" + typed.replace("*", "s").replace("`", "c").replace("~", "t").replace("[", "l").replace("]", "").replace("(", "").replace(")", ""),
                 "Alpha beta\n", "Alpha beta\n", mk, want_raw, want_shown, undo_to=want_raw[:-2] + "\n")

    for pasted in ["**bold**", "`x`", "[a](b)"]:
        def mk(ui, tt, ev, pasted=pasted):
            end_of_beta(ui)
            ev(ui, type="paste", text=pasted)
        shown = {"**bold**": "Alpha betabold\n", "`x`": "Alpha betax\n", "[a](b)": "Alpha betaa\n"}[pasted]
        run_case("115-paste-" + str(len(pasted)) + pasted[0].replace("*", "s").replace("`", "c").replace("[", "l"),
                 "Alpha beta\n", "Alpha beta\n", mk, "Alpha beta" + pasted + "\n", shown)

    def paste_heading(ui, tt, ev):
        at_source_start(ui)
        ev(ui, type="paste", text="# ")
    run_case("115-paste-heading-marker", "Alpha\n", "Alpha\n", paste_heading, "# Alpha\n", "Alpha\n")

    # #119 pipe in table cell
    table = "| A | B |\n| --- | --- |\n| one | two |\n"
    escaped = "| A | B |\n| --- | --- |\n| one\\| | two |\n"
    first_body = "live-table-cell-0-1-0"

    def cell_pipe(ui, tt, ev, seq="|"):
        until(lambda: node(ui, first_body), "first body cell missing")
        ui.tap(first_body)
        idle(ui)
        key(ui, "End")
        idle(ui)
        tt(ui, seq)

    def cell_paste_pipe(ui, tt, ev):
        cell_pipe(ui, lambda u, t: None, ev)
        ev(ui, type="paste", text="|")

    run_case("119-cell-pipe", table, None, cell_pipe, escaped, "one|", shot=True, cell=first_body)
    run_case("119-cell-backslash-pipe", table, None, lambda ui, tt, ev: cell_pipe(ui, tt, ev, "\\|"),
             escaped, "one|", undo_to="| A | B |\n| --- | --- |\n| one\\ | two |\n", cell=first_body)
    run_case("119-cell-paste-pipe", table, None, cell_paste_pipe, escaped, "one|", cell=first_body)

    # #124 link at empty list item
    raw124 = "## Index\n- [First](#first) - first\n- [Second](#second) - second\n- \n\n## First\n"
    shown124 = "Index\nFirst - first\nSecond - second\n\n\nFirst\n"
    for mode_name in ["editor", "live"]:
        run = out / f"124-{mode_name}"
        run.mkdir(parents=True, exist_ok=True)
        doc = run / "Doc.md"
        doc.write_bytes(BOM + raw124.encode())
        with Inspector(args.binary.resolve(), run / "host", [doc], watching=True, autosave=False,
                       size=(1120, 860), scale=1, theme="light", duration=240) as ui:
            ui.rpc("hello", timeout=45)
            if mode_name == "live":
                mode(ui, "live", None)
            else:
                mode(ui, "editor", None)
            ui.tap("input")
            key(ui, "Home", cmd=True)
            idle(ui)
            for _ in range(3):
                key(ui, "Down")
            key(ui, "End")
            idle(ui)
            ui.tap("format-link")
            idle(ui)
            until(lambda: node(ui, "format-insert-dialog"), f"124 {mode_name}: link dialog")
            ui.tap("format-insert-label")
            key(ui, "a", cmd=True)
            ui.rpc("input", {"event": {"type": "type", "text": "Label"}})
            ui.tap("format-insert-destination")
            ui.rpc("input", {"event": {"type": "type", "text": "#first"}})
            idle(ui)
            ui.tap("format-insert-submit")
            idle(ui)
            want = "## Index\n- [First](#first) - first\n- [Second](#second) - second\n- [Label](<#first>)\n\n## First\n"
            save(ui, doc, want)
            exact(doc, want)
            key(ui, "z", cmd=True)
            idle(ui)
            key(ui, "s", cmd=True)
            idle(ui)
            until(lambda: doc.read_bytes() == BOM + raw124.encode(), f"124 {mode_name}: undo")
            results.append({"case": f"124-{mode_name}", "ok": True})
            print("PASS", f"124-{mode_name}", flush=True)

    (out / "results.json").write_text(json.dumps({"results": results}, indent=2) + "\n")
    print(json.dumps({"ok": True, "count": len(results)}, indent=2))
    return 0

if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except Exception as e:
        print(f"FAIL: {e}", file=sys.stderr)
        raise
