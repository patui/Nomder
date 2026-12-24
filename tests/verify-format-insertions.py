#!/usr/bin/env python3
"""Actual Nomder process gate for F1b. Uses only generated files, with remote loads disabled."""
import argparse
import importlib.util
import json
from pathlib import Path
import time
import shutil

from PIL import Image

BASE = importlib.util.spec_from_file_location("replay", Path(__file__).with_name("verify-file-watch.py"))
REPLAY = importlib.util.module_from_spec(BASE)
BASE.loader.exec_module(REPLAY)
Inspector = REPLAY.Inspector
BOM = b"\xef\xbb\xbf"
SOURCE = "First\r\n\r\nUnchanged\r\n\r\n```md\r\nProtected code\r\n```\r\n"
RULE = SOURCE.replace("First\r\n\r\n", "First\r\n\r\n---\r\n\r\n", 1)
LINK = SOURCE.replace("First", r"[First](<https://example.test/a(b)?x=1\&y=2>)", 1)
IMAGE = SOURCE.replace("First\r\n\r\n", "First\r\n![Test artwork](<assets/Local (one).png>)\r\n", 1)
PIXEL = (229, 19, 181)


def until(check, why, seconds=12):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        result = check()
        if result:
            return result
        time.sleep(.035)
    raise AssertionError(why)


def node(ui, key):
    return next((n for n in ui.tree()
                 if n.get("key") == key and n.get("opacity", 1) > .7), None)


def raw_source(ui, expected):
    decoded = expected.replace("\r\n", "\n")
    until(lambda: any(n.get("key") == "input" and n.get("opacity", 1) > .7
                      and (n.get("text") or "").replace("\r\n", "\n") == decoded
                      for n in ui.tree()), f"source did not match {expected!r}")


def event(ui, event_type, **fields):
    ui.rpc("input", {"event": {"t": 0, "type": event_type, **fields}})


def key(ui, name, **mods):
    event(ui, "key", name=name, **mods)


DIRECT = {"format-menu-insert-rule": "format-rule", "format-menu-insert-link": "format-link",
          "format-menu-insert-image": "format-image"}


def menu(ui, action):
    # The "More ▾" menu is hidden for now (#42); use the direct toolbar button.
    assert not node(ui, "format-menu-trigger"), "hidden More entry is rendered"
    direct = DIRECT[action]
    until(lambda: node(ui, direct), f"no native command {direct}")
    ui.tap(direct)


def first_line(ui, selection=False):
    ui.tap("input")
    key(ui, "Home", cmd=True)
    if selection:
        key(ui, "End", shift=True)


def blank_line(ui):
    first_line(ui)
    key(ui, "Down")
    key(ui, "Home")


def write_field(ui, field, value):
    ui.tap(field)
    key(ui, "a", cmd=True)
    event(ui, "type", text=value)


def snapshot(ui, path):
    ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=16)
    local = ui.folder / path.name
    ui.rpc("snap", {"path": str(local)}, timeout=30)
    shutil.copyfile(local, path)
    with Image.open(path) as image:
        img = image.convert("RGB")
        assert max(img.size) > 100
        return sum(count for count, color in (img.getcolors(img.width * img.height) or ())
                   if all(abs(value - expected) < 6 for value, expected in zip(color, PIXEL)))


def replay(binary, out, baseline=False, narrow=False):
    out.mkdir()
    doc = out / "note.md"
    doc.write_bytes(BOM + SOURCE.encode())
    (out / "assets").mkdir()
    local = out / "assets" / "Local (one).png"
    Image.new("RGB", (80, 54), PIXEL).save(local)
    size = (580, 780) if narrow else (1440, 900)
    with Inspector(binary, out / "host", [doc], watching=False, size=size,
                   theme="dark" if narrow else None, scale=1) as ui:
        ui.rpc("hello", timeout=45)
        if narrow:
            until(lambda: node(ui, "more"), "Settings rail unavailable")
            ui.tap("more"); ui.tap("settings")
            until(lambda: node(ui, "settings-dark"), "Dark appearance option unavailable")
            ui.tap("settings-dark")
            ui.tap("settings-back")
            until(lambda: node(ui, "workspace-top-bar"), "document did not return")
        assert not node(ui, "format-menu-trigger"), "format controls appeared in pure Preview"
        ui.tap("mode-editor" if narrow else "mode-split")
        raw_source(ui, SOURCE)
        if baseline:
            ui.tap("format-menu-trigger")
            until(lambda: node(ui, "format-menu-h1"), "baseline lacks the existing F1 toolbar")
            assert not node(ui, "format-menu-insert-link"), "selected baseline already has F1b"
            assert doc.read_bytes() == BOM + SOURCE.encode()
            return {"expected_red": "the installed F1 menu has no Link/Image/Rule commands"}

        blank_line(ui)
        menu(ui, "format-menu-insert-rule")
        raw_source(ui, RULE)
        key(ui, "z", cmd=True)
        raw_source(ui, SOURCE)
        key(ui, "z", cmd=True, shift=True)
        raw_source(ui, RULE)
        key(ui, "z", cmd=True)
        raw_source(ui, SOURCE)
        assert doc.read_bytes() == BOM + SOURCE.encode()

        first_line(ui, selection=True)
        menu(ui, "format-menu-insert-link")
        until(lambda: node(ui, "format-insert-dialog"), "native Link dialog not presented")
        write_field(ui, "format-insert-destination", "http://example.test/not-https")
        ui.tap("format-insert-submit")
        until(lambda: node(ui, "format-insert-error"), "unsupported URL did not show an error")
        key(ui, "Escape")
        until(lambda: not node(ui, "format-insert-dialog"), "Escape did not cancel the Link dialog")
        raw_source(ui, SOURCE)
        assert doc.read_bytes() == BOM + SOURCE.encode()

        first_line(ui, selection=True)
        menu(ui, "format-menu-insert-link")
        write_field(ui, "format-insert-destination", "https://example.test/a(b)?x=1&y=2")
        snapshot(ui, out / "native-link-dialog.png")
        hint = node(ui, "format-insert-hint")
        assert hint and hint["rect"][3] >= 20, "long destination guidance must wrap rather than clip"
        ui.tap("format-insert-submit")
        raw_source(ui, LINK)
        assert doc.read_bytes() == BOM + SOURCE.encode()
        key(ui, "z", cmd=True)
        raw_source(ui, SOURCE)

        blank_line(ui)
        menu(ui, "format-menu-insert-image")
        write_field(ui, "format-insert-label", "Test artwork")
        ui.tap("format-insert-browse")
        until(lambda: ui.rpc("tree")["tree"].get("fileDialog"), "native local picker did not appear")
        event(ui, "file-dialog", path=str(local))
        until(lambda: not ui.rpc("tree")["tree"].get("fileDialog"), "native local picker did not resolve")
        until(lambda: node(ui, "format-insert-dialog"), "choosing a file skipped explicit Insert")
        raw_source(ui, SOURCE)
        assert doc.read_bytes() == BOM + SOURCE.encode()
        ui.tap("format-insert-submit")
        raw_source(ui, IMAGE)
        assert doc.read_bytes() == BOM + SOURCE.encode()
        if narrow:
            ui.tap("mode-preview")
            until(lambda: not node(ui, "markdown-format-toolbar"), "toolbar leaked into Preview")
        until(lambda: snapshot(ui, out / "rendered-local-image.png") > 400,
              "actual pixels from the local image did not appear", seconds=22)
        if narrow:
            ui.tap("mode-editor")
            raw_source(ui, IMAGE)
        ui.tap("input")
        key(ui, "s", cmd=True)
        until(lambda: doc.read_bytes() == BOM + IMAGE.encode(), "explicit Save lost BOM, CRLF or source")
        return {"rule_undo_redo": True, "cancel_byte_exact": True, "local_file_confirm_only": True,
                "image_source_and_pixels": True, "saved_bom_crlf": True}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--baseline-red", action="store_true")
    parser.add_argument("--narrow-dark", action="store_true")
    args = parser.parse_args()
    result = replay(args.binary.resolve(strict=True), args.output.resolve(),
                    baseline=args.baseline_red, narrow=args.narrow_dark)
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
