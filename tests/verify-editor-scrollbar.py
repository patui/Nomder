#!/usr/bin/env python3
"""Issue #52: pure Editor mode and the Split editor pane show the native scrollbar.

Runs the real Nomder process through Rune's stdio inspector (under xvfb on Linux),
in light and dark themes. Checks that the editor scrollbar exists in the UI tree,
that its thumb is visibly painted in the screenshot, and that wheel scrolling and
thumb dragging move both the content and the thumb. Pass a pre-fix binary to see
the original failure.
"""
import importlib.util
import sys
import tempfile
import time
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
APP = Path(sys.argv[1] if len(sys.argv) > 1 else ROOT / "target/debug/nomder").resolve()
OUT = Path(sys.argv[2]).resolve() if len(sys.argv) > 2 else Path(tempfile.mkdtemp(prefix="nomder-editor-scrollbar-"))
SPEC = importlib.util.spec_from_file_location("replay", ROOT / "tests/verify-file-watch.py")
REPLAY = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(REPLAY)
Inspector = REPLAY.Inspector
PASSED = 0


def check(condition, message):
    global PASSED
    assert condition, message
    PASSED += 1
    print("PASS:", message, flush=True)


def node(elements, *, key=None, suffix=None):
    for e in elements:
        if key is not None and e.get("key") == key:
            return e
        if suffix is not None and (e.get("path") or "").endswith(suffix):
            return e
    return None


def editor_key(elements):
    keys = [e["key"] for e in elements if (e.get("key") or "").startswith("editor-scroll-")
            and not e["key"].endswith("-scroll-area")]
    assert keys, "editor viewport missing"
    return keys[0]


def scrollbar(elements, viewport):
    area = f"{viewport}-scroll-area"
    bar = node(elements, suffix=f"{area}/scroll-bar")
    thumb = node(elements, suffix=f"{area}/scroll-bar/thumb-slot/thumb")
    return bar, thumb


def content_top(elements, viewport):
    """Top of the first source line inside the editor viewport (moves when scrolled)."""
    view = node(elements, key=viewport)
    vx, vy, vw, vh = view["rect"]
    tops = [e["rect"][1] for e in elements
            if e.get("text") and vx <= e["rect"][0] < vx + vw and e["rect"][1] > vy - 5000
            and (e.get("path") or "").find(f"/{viewport}/") >= 0]
    return max(tops) if tops else None


def thumb_contrast(image, thumb):
    x, y, w, h = thumb
    im = image.convert("RGB")
    inside = [im.getpixel((int(x + w / 2), int(y + h * f))) for f in (0.2, 0.5, 0.8)]
    outside = im.getpixel((int(x - 14), int(y + h / 2)))
    diff = max(sum(abs(a - b) for a, b in zip(p, outside)) for p in inside)
    return diff, inside, outside


def settle(ui, seconds=0.6):
    time.sleep(seconds)


def choose_dark(ui):
    """Nomder keeps its own appearance setting; switch it through Settings like verify-files-workspace.py."""
    ui.tap("more")
    settle(ui)
    ui.tap("settings")
    settle(ui)
    assert node(ui.tree(), key="settings-dark"), "Appearance Settings did not mount"
    ui.tap("settings-dark")
    settle(ui)
    ui.tap("settings-back")
    settle(ui, 1.0)


def run_case(tmp, mode, theme):
    label = f"{mode}-{theme}"
    src = tmp / f"{label}.md"
    src.write_text("".join(f"# Section {i:02}\n\n" + "Plain paragraph text between headings. " * 12 + "\n\n"
                           for i in range(40)))
    folder = tmp / label
    with Inspector(APP, folder, [src], size=(1200, 800), scale=1, theme=theme) as ui:
        settle(ui, 1.5)
        if theme == "dark":
            choose_dark(ui)
        ui.tap(f"mode-{mode}")
        settle(ui, 1.0)
        els = ui.tree()
        key = editor_key(els)
        bar, thumb = scrollbar(els, key)
        check(bar is not None and thumb is not None, f"{label}: editor scrollbar is present in the UI tree")
        check(thumb["rect"][2] > 0 and thumb["rect"][3] > 0 and thumb.get("opacity", 1) > 0.5,
              f"{label}: editor thumb has a visible size {thumb['rect']}")
        view = node(els, key=key)["rect"]
        check(thumb["rect"][0] + thumb["rect"][2] <= view[0] + view[2] + 1
              and thumb["rect"][0] >= view[0] + view[2] - 16,
              f"{label}: thumb sits at the editor's right edge (thumb {thumb['rect']}, viewport {view})")
        if mode == "split":
            preview = next(e["key"] for e in els if (e.get("key") or "").startswith("scroll-")
                           and e["key"][7:].isdigit())
            pbar, _ = scrollbar(els, preview)
            check(pbar is not None, f"{label}: preview pane keeps its scrollbar")
        shot = folder / f"{label}-top.png"
        ui.rpc("snap", {"path": str(shot)})
        bg = Image.open(shot).convert("RGB").getpixel((int(view[0] + view[2] / 2), int(view[1] + view[3] - 6)))
        if theme == "dark":
            check(max(bg) < 100, f"{label}: dark theme is actually rendered (editor background {bg})")
        else:
            check(min(bg) > 200, f"{label}: light theme is actually rendered (editor background {bg})")
        diff, inside, outside = thumb_contrast(Image.open(shot), thumb["rect"])
        check(diff >= 12, f"{label}: thumb is visibly painted (diff {diff}, thumb {inside[1]}, background {outside})")
        (OUT / shot.name).write_bytes(shot.read_bytes())

        top0 = content_top(els, key)
        thumb0 = thumb["rect"][1]
        vx, vy, vw, vh = view
        ui.rpc("input", {"events": [dict(t=0, type="wheel", x=vx + vw / 2, y=vy + vh / 2, dy=-1200, precise=True)]})
        settle(ui)
        els = ui.tree()
        _, thumb = scrollbar(els, key)
        top1 = content_top(els, key)
        check(thumb["rect"][1] > thumb0 + 5, f"{label}: wheel scroll moves the thumb down ({thumb0:.1f} -> {thumb['rect'][1]:.1f})")
        check(top0 is None or top1 is None or top1 < top0 - 50,
              f"{label}: wheel scroll moves the editor content ({top0} -> {top1})")

        # Drag the thumb further down.
        tx, ty, tw, th = thumb["rect"]
        cx, cy = tx + tw / 2, ty + th / 2
        ui.rpc("input", {"events": [
            dict(t=0, type="move", x=cx, y=cy),
            dict(t=0.05, type="down", x=cx, y=cy),
            dict(t=0.15, type="move", x=cx, y=cy + 60),
            dict(t=0.25, type="move", x=cx, y=cy + 150),
            dict(t=0.4, type="up", x=cx, y=cy + 150),
        ]})
        settle(ui)
        els = ui.tree()
        _, dragged = scrollbar(els, key)
        top2 = content_top(els, key)
        check(dragged["rect"][1] > thumb["rect"][1] + 40,
              f"{label}: dragging the thumb moves it ({thumb['rect'][1]:.1f} -> {dragged['rect'][1]:.1f})")
        check(top1 is None or top2 is None or top2 < top1 - 50,
              f"{label}: dragging the thumb scrolls the editor content ({top1} -> {top2})")
        shot = folder / f"{label}-dragged.png"
        ui.rpc("snap", {"path": str(shot)})
        (OUT / shot.name).write_bytes(shot.read_bytes())


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="nomder-editor-scrollbar-") as tmp:
        for theme in ("light", "dark"):
            for mode in ("editor", "split"):
                run_case(Path(tmp), mode, theme)
    print(f"editor scrollbar: {PASSED} checks passed; screenshots in {OUT}")


if __name__ == "__main__":
    main()
