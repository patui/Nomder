#!/usr/bin/env python3
"""Ordinary Nomder Vulkan replay for the native source formatting toolbar (synthetic files only)."""
import argparse
import hashlib
import json
from pathlib import Path
import runpy
import shutil
import time

from PIL import Image

Inspector = runpy.run_path(str(Path(__file__).with_name("verify-file-watch.py")))["Inspector"]
SOURCE = "# Context\r\n\r\nALPHA\r\n\r\nUnchanged\r\n"
MARKED = SOURCE.replace("ALPHA", "**ALPHA**")
BOM = b"\xef\xbb\xbf"


def until(predicate, message, seconds=15):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if result := predicate():
            return result
        time.sleep(.035)
    raise AssertionError(message)


def node(ui, key):
    return next((n for n in ui.tree() if n.get("key") == key and n.get("opacity", 1) > .5), None)


def raw_source(ui, expected):
    def check():
        entry = node(ui, "input")
        return entry and (entry.get("text") or "").replace("\r\n", "\n") == expected.replace("\r\n", "\n")
    until(check, f"source did not display {expected!r}")


def key(ui, name, **mods):
    ui.rpc("input", {"events": [{"t": 0, "type": "key", "name": name, **mods}]})


def sha(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def screenshot(ui, dest, rect=None):
    ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=16)
    shot = ui.folder / dest.name
    params = {"path": str(shot)}
    if rect is not None:
        params["rect"] = rect
    ui.rpc("snap", params, timeout=25)
    shutil.copyfile(shot, dest)
    with Image.open(dest) as img:
        assert img.width > 0 and img.height > 0
        rgba = img.convert("RGB")
        assert any(hi - lo > 100 for lo, hi in rgba.getextrema()), "capture did not contain visible dark text"
        return hashlib.sha256(rgba.tobytes()).hexdigest()


def wide(binary, output):
    run = output / "wide"
    run.mkdir()
    project = run / "Nomder"
    (project / "docs").mkdir(parents=True)
    path = project / "docs" / "Architecture.md"
    path.write_bytes(BOM + SOURCE.encode())
    (project / "README.md").write_text("# Local files\n", encoding="utf-8")
    (project / "docs" / "Rendering.md").write_text("# Rendering\n", encoding="utf-8")
    with Inspector(binary, run / "host", [path], watching=False, size=(1440, 900), scale=1) as ui:
        ui.rpc("hello", timeout=45)
        ui.tap("mode-split")
        until(lambda: node(ui, "format-bold"), "missing native Bold command on this binary")
        raw_source(ui, SOURCE)
        tab = next(x for x in ui.tree() if x.get("role") == "tab" and x.get("label") == path.name)
        doc = tab["key"].removeprefix("select-")
        preview = until(lambda: node(ui, f"scroll-{doc}"), "split preview not visible")
        left, top, width, height = preview["rect"]
        rect = [left + 10, top + 6, min(width - 20, 220), min(height - 8, 176)]
        plain = screenshot(ui, run / "before-preview.png", rect)
        ui.tap("input")
        key(ui, "Home", cmd=True)
        key(ui, "Down")
        key(ui, "Down")
        key(ui, "Home")
        key(ui, "End", shift=True)
        ui.tap("format-bold")
        raw_source(ui, MARKED)
        assert path.read_bytes() == BOM + SOURCE.encode(), "toolbar wrote original before Save"
        bold = screenshot(ui, run / "bold-preview.png", rect)
        assert bold != plain, "source changed but actual preview pixels did not"
        key(ui, "z", cmd=True)
        raw_source(ui, SOURCE)
        assert screenshot(ui, run / "undo-preview.png", rect) == plain
        key(ui, "z", cmd=True, shift=True)
        raw_source(ui, MARKED)
        assert screenshot(ui, run / "redo-preview.png", rect) == bold
        ui.tap("format-visibility")
        until(lambda: node(ui, "format-visibility") and not node(ui, "format-bold"), "Hide did not hide the commands")
        raw_source(ui, MARKED)
        ui.tap("format-visibility")
        until(lambda: node(ui, "format-bold"), "Show did not restore native commands")
        if not node(ui,"files-panel"): ui.tap("workspace-toggle")
        until(lambda: node(ui, "files-panel"), "Files rail no longer interoperates with Format")
        ui.tap("files-open-folder")
        until(lambda: ui.rpc("tree")["tree"].get("fileDialog"), "Files chooser did not open")
        ui.rpc("input", {"event": {"t": 0, "type": "file-dialog", "path": str(project)}})
        folder = until(lambda: next((n for n in ui.tree() if n.get("role") == "treeitem" and n.get("label") == "docs"), None), "folder row absent")
        ui.tap(folder["key"])
        until(lambda: next((n for n in ui.tree() if n.get("role") == "treeitem" and n.get("label") == path.name), None), "file row absent")
        ui.tap("outline-direct")
        ui.rpc("input", {"event": {"t": 0, "type": "move", "x": 900, "y": 840}})
        screenshot(ui, run / "actual-1440.png")
        ui.tap("input")
        key(ui, "s", cmd=True)
        until(lambda: path.read_bytes() == BOM + MARKED.encode(), "Save did not preserve exact BOM and CRLF bytes")
    return {"before_preview": plain, "formatted_preview": bold,
            "saved_sha256": sha(path), "actual_screenshot": sha(run / "actual-1440.png")}


def narrow(binary, output):
    run = output / "narrow"
    run.mkdir()
    path = run / "Narrow.md"
    path.write_text("Alpha", encoding="utf-8")
    with Inspector(binary, run / "host", [path], watching=False, size=(580, 560), scale=1) as ui:
        ui.rpc("hello", timeout=45)
        ui.tap("mode-split")
        until(lambda: node(ui, "format-bold"), "missing compact toolbar")
        # More is hidden for now (#42); F6 moves to the visible toolbar toggle.
        assert not node(ui, "format-menu-trigger") and not node(ui, "table-actions-trigger"), "hidden More/Table entry is rendered"
        ui.tap("input")
        key(ui, "a", cmd=True)
        key(ui, "F6")
        until(lambda: (el := node(ui, "format-visibility")) and el.get("focused"), "F6 did not focus the toolbar toggle")
        ui.tap("input")
        key(ui, "a", cmd=True)
        ui.tap("format-italic")
        raw_source(ui, "*Alpha*")
        assert path.read_bytes() == b"Alpha"
        ui.tap("more"); ui.tap("settings")
        until(lambda: node(ui, "settings-dark"), "dark settings absent")
        ui.tap("settings-dark")
        ui.tap("settings-back")
        until(lambda: node(ui, "format-bold"), "format did not remount after Settings")
        raw_source(ui, "*Alpha*")
        if not node(ui,"files-panel"): ui.tap("workspace-toggle")
        until(lambda: node(ui, "files-panel"), "narrow Files absent")
        if node(ui, "files-open-folder"): ui.tap("files-open-folder")
        else:
            ui.tap("files-more"); until(lambda: node(ui, "workspace-add-folder"), "Files header menu missing"); ui.tap("workspace-add-folder")
        until(lambda: ui.rpc("tree")["tree"].get("fileDialog"), "narrow folder chooser absent")
        ui.rpc("input", {"event": {"t": 0, "type": "file-dialog", "path": str(run)}})
        until(lambda: next((n for n in ui.tree() if n.get("role") == "treeitem" and n.get("label") == path.name), None), "narrow file row absent")
        ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=16)
        doc = next(x for x in ui.tree() if x.get("role") == "tab" and x.get("label") == path.name)["key"].removeprefix("select-")
        assert all(node(ui, k)["rect"][2] >= 160 for k in (f"editor-scroll-{doc}", f"scroll-{doc}"))
        assert node(ui, "format-bold") and node(ui, "format-visibility")
        assert not node(ui, "format-menu-trigger") and not node(ui, "table-actions-trigger"), "hidden More/Table entry is rendered"
        ui.rpc("input", {"event": {"t": 0, "type": "move", "x": 570, "y": 530}})
        screenshot(ui, run / "actual-580.png")
        with Image.open(run / "actual-580.png") as image:
            assert max(image.convert("RGB").getpixel((570, 520))) < 100, "dark app pixels not rendered"
    return {"actual_screenshot": sha(run / "actual-580.png"),
            "source_unmodified_without_save": True, "keyboard_overflow": True}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("new_output", type=Path)
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    output = args.new_output.resolve()
    output.mkdir(parents=True)
    value = {"binary_sha256": sha(binary), "wide": wide(binary, output), "narrow": narrow(binary, output)}
    (output / "result.json").write_text(json.dumps(value, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
