#!/usr/bin/env python3
"""#206: open, focus, navigate and dismiss the real responsive Outline."""
import argparse
import hashlib
import json
import runpy
from pathlib import Path

helpers = runpy.run_path(str(Path(__file__).with_name("verify-format-toolbar.py")))
Inspector, key, screenshot = (helpers[n] for n in ("Inspector", "key", "screenshot"))


def tree(ui):
    ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=16)
    return {n["key"]: n for n in ui.tree() if n.get("key") and n.get("opacity", 1) > .5}


def focused(nodes):
    return next((k for k, n in nodes.items() if n.get("focused")), None)


def mode(nodes):
    if "split-1" in nodes:
        return "split"
    if "editor-scroll-1" in nodes:
        return "editor"
    if any(k.startswith("live-rows-scroll-") for k in nodes):
        return "live"
    assert "scroll-1" in nodes, "no recognized document viewport"
    return "preview"


def check(binary, output, width, initial, theme):
    run = output / f"{width}-{initial}-{theme}"
    run.mkdir()
    path = run / "Synthetic.md"
    count = 305 if initial == "editor" else 24
    # Trailer allows the last heading to align to the viewport top.
    data = ("".join(f"# Chapter {i:03}\r\n\r\nSynthetic body.\r\n\r\n" for i in range(count))
            + "Trailing paragraph.\r\n\r\n" * 40).encode()
    path.write_bytes(data)
    shortcut = lambda: key(ui, "o", cmd=True, shift=True)
    narrow = width < 768
    want = "split" if not narrow and initial == "editor" else initial
    with Inspector(binary, run / "host", [path], watching=False, autosave=False,
                   size=(width, 500), theme=theme, scale=1, duration=180) as ui:
        ui.rpc("hello", timeout=45)
        ui.tap("mode-" + initial)
        before = tree(ui)
        assert mode(before) == initial
        if narrow:
            ui.tap("workspace-toggle")
            assert "narrow-files-drawer" in tree(ui)
        shortcut()
        nodes = tree(ui)
        assert "outline-panel-1" in nodes, (width, initial, "keyboard: panel absent")
        assert mode(nodes) == want and ("narrow-outline-drawer" in nodes) == narrow
        assert "narrow-files-drawer" not in nodes and focused(nodes) == "toc-1-0"
        shortcut()
        assert focused(tree(ui)) == "toc-1-0", "second focus closed the panel or moved focus"
        key(ui, "End")
        target = f"toc-1-{count-1}"
        assert focused(tree(ui)) == target, "End did not focus the last heading"
        key(ui, "Enter")
        nodes = tree(ui)
        assert mode(nodes) == want and focused(nodes) == target
        if want in ("split", "preview"):
            view, head = nodes["scroll-1"]["rect"], nodes[f"heading-1-{count-1}"]["rect"]
            assert view[1] - 96 <= head[1] < view[1] + view[3], (view, head)
        if want == "editor":
            view, inp = nodes["editor-scroll-1"]["rect"], nodes["input"]["rect"]
            assert inp[1] < view[1] - 200, "Source did not scroll to the last heading"
        screenshot(ui, run / "navigated.png")
        key(ui, "Escape")
        nodes = tree(ui)
        assert mode(nodes) == want
        if narrow:
            assert "outline-panel-1" not in nodes and focused(nodes) == "outline-direct", focused(nodes)
            ui.tap("outline-direct")
            assert "narrow-outline-drawer" in tree(ui)
            key(ui, "Escape")
            assert focused(tree(ui)) == "outline-direct"
        else:
            assert "outline-panel-1" in nodes and focused(nodes) != target
        assert path.read_bytes() == data, "navigation changed the fixture"
    records = [json.loads(line) for line in (run/"host/state/logs/nomder-app.log").read_text().splitlines()]
    assert not any("Synthetic body." in json.dumps(r) or "Chapter 000" in json.dumps(r) for r in records)
    if narrow:
        events = [r["fields"] for r in records if r.get("event") == "layout_drawer_changed"]
        assert any(r.get("drawer") == "files" and r.get("reason") == "exclusive" for r in events)
        assert any(r.get("drawer") == "outline" and r.get("reason") == "escape" for r in events)
    print("PASS", width, initial, theme, hashlib.sha256(data).hexdigest(), flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--widths", type=int, nargs="+", default=[580, 720, 957])
    parser.add_argument("--modes", nargs="+", default=["editor", "preview", "split", "live"])
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    for width in args.widths:
        for initial in args.modes:
            check(args.binary.resolve(), args.output.resolve(), width, initial,
                  "dark" if width == 720 else "light")
