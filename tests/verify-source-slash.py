#!/usr/bin/env python3
"""Actual Nomder/Rune stdio replay; generated Linux fixtures, no network."""
import argparse
import importlib.util
import json
from pathlib import Path
import time

from PIL import Image

SPEC = importlib.util.spec_from_file_location("source_replay", Path(__file__).with_name("verify-file-watch.py"))
R = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(R)
Inspector = R.Inspector
BOM = b"\xef\xbb\xbf"
SOURCE = "First\r\n\r\nLast\r\n\r\n```md\r\n\r\n```\r\n"
LITERAL = SOURCE.replace("First\r\n\r\n", "First\r\n/\r\n", 1)
PATH = LITERAL.replace("/\r\n", "/assets/example.md\r\n", 1)
CODE = SOURCE.replace("```md\r\n\r\n", "```md\r\n/\r\n", 1)
RULE = SOURCE.replace("First\r\n\r\n", "First\r\n\r\n---\r\n\r\n", 1)
LINK = LITERAL.replace("/\r\n", "[Preview link](<https://example.test/path>)\r\n", 1)


def wait_for(fn, message, seconds=12):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if value := fn():
            return value
        time.sleep(.035)
    raise AssertionError(message)


def node(ui, key):
    return next((row for row in ui.tree() if row.get("key") == key
                 and row.get("opacity", 1) > .7), None)


def raw(ui, expected):
    expected = expected.replace("\r\n", "\n")
    wait_for(lambda: any(n.get("key") == "input" and n.get("opacity", 1) > .7
                         and (n.get("text") or "").replace("\r\n", "\n") == expected
                         for n in ui.tree()), f"source did not show {expected!r}")


def event(ui, event_type, **fields):
    ui.rpc("input", {"event": {"t": 0, "type": event_type, **fields}})


def key(ui, name, **mods):
    event(ui, "key", name=name, **mods)


def top_line(ui, down):
    ui.tap("input")
    key(ui, "Home", cmd=True)
    for _ in range(down):
        key(ui, "Down")
    key(ui, "Home")


def clear_current_line(ui):
    key(ui, "Home")
    key(ui, "End", shift=True)
    key(ui, "Backspace")


def no_popup(ui):
    wait_for(lambda: not node(ui, "source-slash-option-rule"), "the slash option stayed visible")


def typed_slash(ui):
    event(ui, "type", text="/")


def screenshot(ui, dest, dark=False):
    ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=16)
    ui.rpc("snap", {"path": str(dest)}, timeout=25)
    with Image.open(dest) as img:
        color = img.convert("RGB")
        assert color.width >= 400 and color.height >= 450
        assert max(hi - lo for lo, hi in color.getextrema()) >= 30
        if dark:
            samples=sorted(max(color.getpixel((int(color.width*x),int(color.height*y)))) for x in (.94,.96,.98) for y in (.45,.60,.75,.90))
            assert samples[len(samples)//2] < 100, "actual dark theme not rendered"


def replay(binary, out, baseline, narrow):
    out.mkdir()
    path = out / "slash.md"
    path.write_bytes(BOM + SOURCE.encode())
    size = (580, 760) if narrow else (1440, 900)
    with Inspector(binary, out / "host", [path], watching=False, size=size,
                   scale=1, theme="dark" if narrow else None) as ui:
        ui.rpc("hello", timeout=45)
        assert not node(ui, "source-slash-option-rule"), "Preview must not contain source commands"
        if narrow:
            ui.tap("more"); ui.tap("settings")
            wait_for(lambda: node(ui,"settings-dark"), "Appearance Settings did not mount")
            ui.tap("settings-dark"); ui.tap("settings-back")
            wait_for(lambda: node(ui,"workspace-top-bar"), "dark workspace did not remount")
        ui.tap("mode-editor" if narrow else "mode-split")
        raw(ui, SOURCE)
        wait_for(lambda: node(ui, "markdown-format-toolbar"), "wrong baseline: no frozen Format toolbar")
        top_line(ui, 1)
        typed_slash(ui)
        raw(ui, LITERAL)
        if baseline:
            ui.rpc("wait", {"idle": True, "timeout": 5}, timeout=9)
            assert not node(ui, "source-slash-option-rule"), "baseline unexpectedly opens the Slash list"
            assert path.read_bytes() == BOM + SOURCE.encode()
            return {"expected_red": "F1b baseline types '/' natively but has no Slash list"}

        option = wait_for(lambda: node(ui, "source-slash-option-rule"), "no native slash option")
        x, y, w, h = option["rect"]
        assert 0 <= x < size[0] and 0 <= y < size[1] and w > 0 and h > 0, option
        screenshot(ui, ui.folder / "slash-menu.png", dark=narrow)
        key(ui, "Escape")
        no_popup(ui)
        raw(ui, LITERAL)  # Escape is presentation-only.
        clear_current_line(ui)
        raw(ui, SOURCE)

        top_line(ui, 1)
        event(ui, "paste", text="/")
        raw(ui, LITERAL)
        no_popup(ui)
        clear_current_line(ui)
        raw(ui, SOURCE)
        top_line(ui, 1)
        typed_slash(ui)
        wait_for(lambda: node(ui, "source-slash-option-rule"), "native Slash menu did not reopen on explicit typing")
        event(ui, "type", text="assets/example.md")
        raw(ui, PATH)
        no_popup(ui)
        clear_current_line(ui)
        raw(ui, SOURCE)

        top_line(ui, 5)
        typed_slash(ui)
        raw(ui, CODE)
        no_popup(ui)
        clear_current_line(ui)
        raw(ui, SOURCE)

        top_line(ui, 1)
        typed_slash(ui)
        wait_for(lambda: node(ui, "source-slash-option-rule"), "rule option absent")
        # First Down explicitly selects; Enter commits the validated replacement.
        key(ui, "Down")
        key(ui, "Enter")
        raw(ui, RULE)
        no_popup(ui)
        key(ui, "z", cmd=True)
        raw(ui, LITERAL)
        no_popup(ui)
        key(ui, "z", cmd=True, shift=True)
        raw(ui, RULE)
        key(ui, "z", cmd=True)
        raw(ui, LITERAL)
        clear_current_line(ui)
        raw(ui, SOURCE)

        top_line(ui, 1)
        typed_slash(ui)
        wait_for(lambda: node(ui, "source-slash-option-link"), "link option absent")
        ui.tap("source-slash-option-link")
        wait_for(lambda: node(ui, "format-insert-dialog"), "Slash did not call the shared Insert dialog")
        raw(ui, LITERAL)
        ui.tap("format-insert-cancel")
        wait_for(lambda: not node(ui, "format-insert-dialog"), "shared Cancel did not close")
        raw(ui, LITERAL)
        assert path.read_bytes() == BOM + SOURCE.encode()
        clear_current_line(ui)
        raw(ui, SOURCE)

        top_line(ui, 1)
        typed_slash(ui)
        wait_for(lambda: node(ui, "source-slash-option-link"), "link option absent on second attempt")
        ui.tap("source-slash-option-link")
        wait_for(lambda: node(ui, "format-insert-dialog"), "second Insert dialog did not open")
        ui.tap("format-insert-label")
        event(ui, "type", text="Preview link")
        ui.tap("format-insert-destination")
        event(ui, "type", text="https://example.test/path")
        ui.tap("format-insert-submit")
        raw(ui, LINK)
        assert path.read_bytes() == BOM + SOURCE.encode()
        key(ui, "s", cmd=True)
        wait_for(lambda: path.read_bytes() == BOM + LINK.encode(), "Save failed to preserve exact BOM/CRLF/text")
        return {"escape_preserved": True, "path_literal": True, "code_filtered": True,
                "paste_filtered": True, "one_undo": True, "modal_cancel_preserved": True,
                "confirmed_link_exact_saved_bytes": True, "actual_popup_png": "host/slash-menu.png"}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--baseline-red", action="store_true")
    parser.add_argument("--narrow-dark", action="store_true")
    args = parser.parse_args()
    print(json.dumps(replay(args.binary.resolve(strict=True), args.output.resolve(),
                            args.baseline_red, args.narrow_dark), indent=2))


if __name__ == "__main__":
    main()
