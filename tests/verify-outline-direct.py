#!/usr/bin/env python3
"""Exercise Nomder's real outline and file-picker command routing through Rune tooling."""
from contextlib import nullcontext
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile


def main():
    root = Path(__file__).resolve().parents[1]
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary",nargs="?",type=Path,default=root/"target/debug/nomder")
    parser.add_argument("--out",type=Path,help="Retain synthetic files, operation scripts, trees and logs")
    args=parser.parse_args()
    app=args.binary.resolve()
    if args.out:args.out.mkdir(parents=True,exist_ok=False)
    scope=nullcontext(args.out.resolve()) if args.out else tempfile.TemporaryDirectory(prefix="nomder-outline-")
    with scope as work:
        tmp = Path(work)
        heads = tmp / "many-headings.md"
        opened = tmp / "chosen-via-open.md"
        content = "".join(f"# Chapter {i:03}\n\n" + "Section text. " * 20 + "\n\n"
                          for i in range(305))
        heads.write_text(content, encoding="utf-8")
        opened.write_text("# Normal Open selected this file\n", encoding="utf-8")
        originals = [p.read_bytes() for p in (heads, opened)]

        def run(label, events, paths=(), size="957x522"):
            tree = tmp / f"{label}.json"
            script = tmp / f"{label}-events.json"
            script.write_text(json.dumps(events))
            env = dict(os.environ, NOMDER_STATE_DIR=str(tmp / f"state-{label}"),
                       NOMDER_REMOTE_IMAGES="0", NOMDER_AUTO_SAVE="0")
            proc = subprocess.run([str(app), *map(str, paths), "--size", size, "--at", "2.5",
                                   "--script", str(script), "--snap", str(tmp / f"{label}.png"),
                                   "--tree", str(tree)], env=env, cwd=root, capture_output=True,
                                  text=True, timeout=90)
            (tmp / f"{label}-stderr.log").write_text(proc.stderr)
            (tmp / f"{label}-stdout.log").write_text(proc.stdout)
            assert proc.returncode == 0 and tree.is_file(), proc.stderr
            return json.loads(tree.read_text())["elements"]

        def node(elements, key):
            e = next((element for element in elements if element.get("key") == key), None)
            assert e is not None, key
            return e

        def shortcut(t, shift=False):
            return {"t": t, "type": "key", "name": "o", "cmd": True, "shift": shift}

        ordinary = run("ordinary-open", [
            shortcut(.24),
            {"t": .56, "type": "file-dialog", "paths": [str(opened)]},
        ])
        assert node(ordinary, "heading-1-0")["text"] == "Normal Open selected this file"
        assert not any(e.get("key") == "outline-panel-1" for e in ordinary)
        print("PASS: ordinary Open shortcut created a file-dialog request consumed by Rune tooling")

        outline = run("virtual-outline", [
            {"t": .22, "type": "tap", "key": "mode-editor"},
            shortcut(.55, True),
            shortcut(.74, True),
            {"t": .95, "type": "key", "name": "End"},
            {"t": 1.32, "type": "key", "name": "Enter"},
        ], [heads], "957x522")  # desktop inline Outline; narrow mode has an exclusive drawer
        node(outline, "outline-direct")
        assert node(outline, "toc-1-304")["focused"]
        node(outline, "input")
        _, top, _, height = node(outline, "scroll-1")["rect"]
        anchor = node(outline, "heading-1-304")
        # Windowed previews key the logical block wrapper, not its text
        # node. Require an actual heading inside it, not the identically
        # titled outline label or merely the presence of a scroll anchor.
        tail = next(e for e in outline if e.get("role") == "heading"
                    and e.get("text") == "Chapter 304"
                    and e["path"].startswith(anchor["path"] + "/"))
        assert top - 1 <= tail["rect"][1] < top + height, (tail["rect"], top, height)
        assert not any(e.get("key") == "select-2" for e in outline)
        print("PASS: Shift shortcut kept the active tab, entered desktop Split, and End/Enter reached the visible Markdown tail")

        gone = run("toggle", [
            {"t": .20, "type": "tap", "key": "outline-direct"},
            {"t": .82, "type": "tap", "key": "outline-direct"},
        ], [heads])
        button = node(gone, "outline-direct")
        assert button.get("label") == "Show Outline", button
        assert not any(e.get("key") == "outline-panel-1" for e in gone)
        assert originals == [p.read_bytes() for p in (heads, opened)]
        print("PASS: toolbar toggle, no unwanted document or modifications to Markdown sources")


if __name__ == "__main__":
    main()
