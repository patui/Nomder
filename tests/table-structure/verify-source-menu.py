#!/usr/bin/env python3
"""Fail-first actual Linux F1 versus opt-in Source table command. No benchmark."""
import argparse
from hashlib import file_digest
import json
from pathlib import Path
import runpy
import shutil
import time

ROOT = Path(__file__).resolve().parents[1]
Inspector = runpy.run_path(str(ROOT / "verify-file-watch.py"))["Inspector"]
BEFORE = "| Component | Status |\r\n| :--- | ----: |\r\n| Alpha | first |\r\n| Bravo | second |"
AFTER_ROW = "| Component | Status |\r\n| :--- | ----: |\r\n| Bravo | second |\r\n| Alpha | first |"
AFTER_COLUMN = "| Status | Component |\r\n| ----: | :--- |\r\n| second | Bravo |\r\n| first | Alpha |"
BOM = b"\xef\xbb\xbf"


def wait(check, message, timeout=25):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        value = check()
        if value:
            return value
        time.sleep(.045)
    raise AssertionError(message)


def node(ui, key):
    return next((n for n in ui.tree() if n.get("key") == key and n.get("opacity", 1) > .5), None)


def event(ui, **event):
    response = ui.rpc("input", {"events": [{"t": 0, **event}], "awaitFrame": True, "timeout": 20}, timeout=26)
    assert response.get("dispatched") and response.get("presented"), response


def source_is(ui, expected):
    # Inspector renders plain text, which may normalize line endings in the payload.
    # The separate Save below validates exact disk bytes, including UTF-8 BOM and CRLF.
    actual = node(ui, "input")
    return actual is not None and (actual.get("text") or "").replace("\r\n", "\n") == expected.replace("\r\n", "\n")


def shortcut(ui, name, **mods):
    event(ui, type="key", name=name, **mods)


def open_from_cell(ui, line):
    shortcut(ui, "Home", ctrl=True)
    for _ in range(line):
        shortcut(ui, "Down")
    for _ in range(3):
        shortcut(ui, "Right")
    shortcut(ui, "F10", shift=True)


def file_sha(path):
    with path.open("rb") as f:
        return file_digest(f, "sha256").hexdigest()


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("binary", type=Path)
    p.add_argument("--output", required=True, type=Path)
    p.add_argument("--red", action="store_true")
    p.add_argument("--width", default=1020, type=int)
    p.add_argument("--theme", choices=("light", "dark"), default="light")
    args = p.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    doc = output / "Native-table.md"
    original = BOM + BEFORE.encode()
    doc.write_bytes(original)
    binary = args.binary.resolve()
    with Inspector(binary, output / "host", [doc], watching=False, autosave=False,
                   size=(args.width, 780), duration=170, scale=1, theme=args.theme) as ui:
        assert ui.rpc("hello", timeout=40).get("transport") == "stdin"
        if args.theme == "dark":
            wait(lambda: node(ui, "rail-settings"), "settings rail missing")
            ui.tap("rail-settings")
            wait(lambda: node(ui, "settings-dark"), "dark appearance missing")
            ui.tap("settings-dark")
            ui.tap("settings-back")
            wait(lambda: node(ui, "workspace-activity-rail"), "document did not return")
            ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=16)
        ui.wait("Component", seconds=20)
        assert not node(ui, "table-actions-trigger"), "read-only preview should not mount a source action"
        event(ui, type="tap", key="mode-split")
        wait(lambda: node(ui, "markdown-format-toolbar") and source_is(ui, BEFORE),
             "the actual F1 editor/split did not display the before-table")
        open_from_cell(ui, 2)
        if args.red:
            assert not node(ui, "table-actions-trigger") and not node(ui, "table-move-row-down")
            assert source_is(ui, BEFORE) and doc.read_bytes() == original
            result = "valid baseline display, structure command absent"
        else:
            wait(lambda: node(ui, "table-move-row-down"), "no real table menu after Shift+F10")
            event(ui, type="tap", key="table-move-row-down")
            wait(lambda: source_is(ui, AFTER_ROW), "native move did not mutate the raw editor")
            assert doc.read_bytes() == original, "structure action wrote the original file"
            shortcut(ui, "z", cmd=True, ctrl=True)
            wait(lambda: source_is(ui, BEFORE), "one native undo did not restore source")
            shortcut(ui, "z", cmd=True, ctrl=True, shift=True)
            wait(lambda: source_is(ui, AFTER_ROW), "native redo did not restore the single table change")
            open_from_cell(ui, 0)
            wait(lambda: node(ui, "table-move-column-right"), "column menu absent")
            event(ui, type="tap", key="table-move-column-right")
            wait(lambda: source_is(ui, AFTER_COLUMN), "column move did not retain matching header/alignment/body")
            assert doc.read_bytes() == original
            open_from_cell(ui, 0)
            wait(lambda: node(ui, "table-delete-column"), "column delete menu absent")
            event(ui, type="tap", key="table-delete-column")
            wait(lambda: node(ui, "table-delete-cancel"), "destructive action was not confirmed first")
            assert source_is(ui, AFTER_COLUMN)
            event(ui, type="tap", key="table-delete-cancel")
            assert source_is(ui, AFTER_COLUMN) and doc.read_bytes() == original
            # This is the only explicit document write requested by this replay.
            shortcut(ui, "s", cmd=True, ctrl=True)
            wait(lambda: doc.read_bytes() == BOM + AFTER_COLUMN.encode(), "normal Save lost BOM/CRLF or byte order")
            result = "live row/column action, one Undo/Redo, cancel and exact Save"
        shot = output / "table-source.png"
        ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=16)
        local_shot = ui.folder / shot.name
        ui.rpc("snap", {"path": str(local_shot)}, timeout=30)
        shutil.copyfile(local_shot, shot)
        from PIL import Image
        with Image.open(shot) as fp:
            assert fp.size == (args.width, 780)
            if args.theme == "dark":
                assert max(fp.convert("RGB").getpixel((args.width-20,760))) < 100, "dark appearance was not rendered"
    report = {"binary_sha256": file_sha(binary), "source_sha256": file_sha(doc),
              "shot_sha256": file_sha(shot), "result": result}
    (output / "result.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report))


if __name__ == "__main__":
    main()
