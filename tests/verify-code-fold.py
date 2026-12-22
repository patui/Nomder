#!/usr/bin/env python3
"""Real Linux Nomder via Rune stdio; generate fixtures and never use user files.

Run with a Release binary built using rune/tooling and a Vulkan ICD available.
A baseline run (--red) requires seeing real code before deliberately verifying
that the old UI lacks the disclosure control. This is not an FPS benchmark.
"""
import argparse
import hashlib
import json
from pathlib import Path
import runpy
import tempfile
import time


Inspector = runpy.run_path(str(Path(__file__).with_name("verify-file-watch.py")))["Inspector"]
FIRST = "needle-例"
SECOND = "unrelated diff line"
OTHER = "Other body remains open"
LONG_HIT = "windowed-tail-needle"


def state(ui, key):
    return next((e for e in ui.tree() if e.get("key") == key and e.get("opacity", 1) > 0.1), None)


def visible_text(ui, value):
    return any("copy-frame-" in e.get("path", "") and value in (e.get("text") or "") and e.get("opacity", 1) > .5 for e in ui.tree())


def eventually(check, name, timeout=12):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        value = check()
        if value:
            return value
        time.sleep(.045)
    raise AssertionError(name)


def expanded(ui, key, wanted):
    return eventually(
        lambda: (e := state(ui, key)) and e.get("expanded") is wanted and e.get("role") == "button" and e,
        f"{key} never reported expanded={wanted}",
    )


def command(ui, key):
    ui.rpc("input", {"event": {"type":"key", "name":key, "cmd":True, "ctrl":True}})


def type_text(ui, text):
    ui.rpc("input", {"event": {"type":"type", "text":text}})


def paste_and_verify(ui, expected):
    command(ui, "n")
    eventually(lambda: (e := state(ui, "input")) and e.get("focused") is True,
               "new editor was not focused")
    command(ui, "v")
    # Rune stdio cannot read raw clipboard bytes. Its multiline TextEdit
    # intentionally maps CRLF to LF on paste. Compare the complete displayed
    # source; the Rust regression reads the exact raw clipboard separately.
    displayed = expected.replace("\r\n", "\n")
    eventually(lambda: (e := state(ui, "input")) and e.get("text") == displayed,
               "closed code's Copy did not paste the complete source into the editor")


def screenshot_hash(ui, name, rect):
    target = ui.folder / name
    ui.rpc("snap", {"path":str(target), "rect":rect})
    from PIL import Image
    with Image.open(target) as src:
        rgba = src.convert("RGBA")
        assert rgba.width > 0 and rgba.height > 0 and rgba.getbbox()
        return hashlib.sha256(rgba.tobytes()).hexdigest()


def short_test(binary, tmp, red):
    note, neighbor = tmp / "Code-fold.md", tmp / "Other.md"
    payload = f"    {FIRST}();\r\n\tsecond-line();\r\n\r\n"
    d = (f"# Fold workspace\r\n\r\n```rust\r\n{payload}```\r\n\r\n"
         f"```diff\r\n+{SECOND}\r\n```\r\n\r\n" + "Additional document paragraph.\r\n\r\n"*30).encode()
    note.write_bytes(d)
    neighbor.write_text(f"```text\n{OTHER}\n```\n")
    with Inspector(binary, tmp / "short-ui", [note, neighbor], watching=False) as ui:
        ui.rpc("hello", timeout=45)
        eventually(lambda: state(ui, "select-1"), "first tab did not mount")
        ui.tap("select-1")
        eventually(lambda: visible_text(ui, FIRST), "real baseline code is not readable")
        eventually(lambda: visible_text(ui, SECOND), "real diff is not readable")
        fold = "fold-code-1-0"
        if red:
            nodes = ui.tree()
            # The released Copy button is present but intentionally invisible
            # at rest; it is not a prerequisite that the test hover it.
            assert any(e.get("key") == "copy-code-1-0" for e in nodes), "not the expected released code UI"
            assert not any(e.get("key") == fold for e in nodes), "baseline unexpectedly supports folding"
            return {"status":"expected red", "missing_control":fold, "validated_existing_code":True}
        first = expanded(ui, fold, True)
        key_y = first["rect"][1]
        crop = [first["rect"][0], key_y, min(first["rect"][2], 270.), 95.]
        before = screenshot_hash(ui, "expanded.png", crop)
        ui.tap(fold)
        closed = expanded(ui, fold, False)
        eventually(lambda: not visible_text(ui, FIRST), "collapsed text is still painted")
        assert abs(closed["rect"][1]-key_y) < 1.5, "clicked block's header jumped vertically"
        assert visible_text(ui, SECOND), "closing one block unexpectedly closed another"
        after = screenshot_hash(ui, "folded.png", crop)
        assert before != after, "closed block kept the same actual pixels"
        assert state(ui, "copy-code-1-0"), "Copy became inaccessible when folded"
        ui.tap("copy-code-1-0")
        eventually(lambda: (e := state(ui, "copy-code-1-0")) and e.get("label") == "Copied",
                   "closed code's Copy did not acknowledge success")
        paste_and_verify(ui, payload)
        ui.tap("select-2")
        eventually(lambda: visible_text(ui, OTHER), "fold leaked to a different tab")
        ui.tap("select-1")
        expanded(ui, fold, False)
        ui.tap("fold-diff-1-0")
        expanded(ui, "fold-diff-1-0", False)
        command(ui, "f")
        eventually(lambda: state(ui, "find"), "Find did not mount")
        type_text(ui, FIRST)
        eventually(lambda: state(ui, "next"), "Find controls did not mount")
        ui.tap("next")
        eventually(lambda: visible_text(ui, FIRST), "Find did not reveal folded code")
        hit = expanded(ui, fold, True)
        assert hit.get("disabled") is True and "search result" in hit.get("label", "")
        expanded(ui, "fold-diff-1-0", False)
        ui.tap("close-find")
        expanded(ui, fold, False)
        ui.tap(fold)
        expanded(ui, fold, True)
        eventually(lambda: visible_text(ui, FIRST), "code did not paint after opening")
        assert note.read_bytes() == d
        return {"status":"passed", "expanded_pixels_sha256":before, "folded_pixels_sha256":after,
                "copy_complete_after_documented_editor_crlf_normalization":True,
                "raw_clipboard_byte_equality_tested_here":False, "document_bytes_unchanged":True}


def long_test(binary, tmp):
    note = tmp / "Windowed.md"
    text = "# Start marker\n\n```text\nfirst frame\n```\n\n"
    text += "".join(f"## Heading {i}\n\n" + "body ".ljust(200, "x") + "\n\n" for i in range(475))
    text += f"```txt\n  {LONG_HIT}\n\n  final code line\n```\n\nAfter code.\n"
    note.write_text(text)
    with Inspector(binary, tmp / "long-ui", [note], watching=False) as ui:
        ui.rpc("hello", timeout=45)
        eventually(lambda: state(ui, "vblocks"), "fixture did not enter rich block virtualization")
        assert state(ui, "fold-code-1-1") is None, "tail code was eagerly mounted"
        command(ui, "f")
        eventually(lambda: state(ui, "find"), "Find did not mount")
        type_text(ui, LONG_HIT)
        ui.tap("next")
        expanded(ui, "fold-code-1-1", True)
        assert state(ui, "fold-code-1-0") is None, "the offscreen first frame is still mounted"
        ui.tap("close-find")
        ui.tap("fold-code-1-1")
        expanded(ui, "fold-code-1-1", False)
        eventually(lambda: not visible_text(ui, LONG_HIT), "windowed code remained after folding")
        command(ui, "f")
        eventually(lambda: state(ui, "find"), "Find did not reopen")
        type_text(ui, LONG_HIT)
        ui.tap("next")
        expanded(ui, "fold-code-1-1", True)
        eventually(lambda: visible_text(ui, LONG_HIT), "windowed match did not reappear")
        assert note.read_text() == text
    return {"status":"passed", "tail_only_initially_unmounted":True, "find_reveals_fold":True}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("nomder", type=Path)
    p.add_argument("--red", action="store_true")
    p.add_argument("--out", type=Path, required=True)
    args = p.parse_args()
    if args.out.exists():
        p.error("output exists, use a fresh path")
    exe = args.nomder.resolve(strict=True)
    with exe.open("rb") as f:
        digest = hashlib.file_digest(f, "sha256").hexdigest()
    with tempfile.TemporaryDirectory(prefix="nomder-code-fold-") as path:
        directory = Path(path)
        result = {"binary_sha256":digest, "short":short_test(exe, directory, args.red)}
        if not args.red:
            print(json.dumps({"short": result["short"]}, ensure_ascii=False), flush=True)
            result["long"] = long_test(exe, directory)
    with args.out.open("x") as f:
        print(json.dumps(result, indent=2), file=f)
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
