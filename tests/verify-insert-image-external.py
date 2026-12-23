#!/usr/bin/env python3
"""Real-app gate for #34: Insert image dialog copies external images to <doc_dir>/assets/.
Uses only generated files.
Usage: xvfb-run -a python3 tests/verify-insert-image-external.py --binary BIN --out DIR [--baseline-red]

Destination inputs expose no text in the inspector tree, so the staged destination is checked
by comparing the rendered field pixels with the same field after typing the expected text."""
import argparse, importlib.util, json, shutil, time
from pathlib import Path
from PIL import Image

BASE = importlib.util.spec_from_file_location("ins", Path(__file__).with_name("verify-format-insertions.py"))
INS = importlib.util.module_from_spec(BASE); BASE.loader.exec_module(INS)
Inspector, until, node, event, key, menu, blank_line, write_field = [INS.__dict__[k] for k in
    ("Inspector", "until", "node", "event", "key", "menu", "blank_line", "write_field")]


def source(ui):
    return ((node(ui, "input") or {}).get("text") or "").replace("\r\n", "\n")


def names(d):
    return sorted(p.name for p in d.iterdir()) if d.exists() else None


def same_pixels(a, b):
    """Equal rendered text, ignoring the blinking text caret (a <=3px-wide vertical strip)."""
    if a.size != b.size:
        return False
    from PIL import ImageChops
    box = ImageChops.difference(a, b).getbbox()
    return box is None or box[2] - box[0] <= 3


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--binary", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--baseline-red", action="store_true")
    a = ap.parse_args()
    out = a.out.resolve(); out.mkdir(parents=True, exist_ok=False)
    checks = []

    def check(name, ok, detail=None):
        checks.append({"check": name, "ok": bool(ok), "detail": detail})
        print(("PASS " if ok else "FAIL ") + name + ("" if detail is None else f" :: {detail}"), flush=True)

    docs = out / "docs"; docs.mkdir(); assets = docs / "assets"
    doc = docs / "note.md"; doc.write_text("First\n\nLast\n")
    ext_a = out / "downloads"; ext_a.mkdir(); ext_b = out / "desktop"; ext_b.mkdir()
    img_a = ext_a / "photo.png"; Image.new("RGB", (40, 30), (200, 30, 30)).save(img_a)
    img_b = ext_b / "photo.png"; Image.new("RGB", (40, 30), (30, 30, 200)).save(img_b)
    spaced = ext_a / "My Pic.png"; Image.new("RGB", (20, 20), (0, 200, 0)).save(spaced)
    link_ext = ext_a / "other.md"; link_ext.write_text("x")
    gone = ext_a / "gone.png"; Image.new("RGB", (10, 10), (9, 9, 9)).save(gone)
    assets.mkdir(); inside = assets / "inside.png"; Image.new("RGB", (10, 10), (1, 2, 3)).save(inside)

    def field_crop(ui, name):
        path = out / f"crop-{name}.png"
        ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
        local = ui.folder / path.name
        ui.rpc("snap", {"path": str(local)}, timeout=30)
        x, y, w, h = node(ui, "format-insert-destination")["rect"]
        with Image.open(local) as im:
            c = im.convert("RGB").crop((int(x) + 4, int(y) + 3, int(x + w) - 4, int(y + h) - 3))
        c.save(out / f"field-{name}.png")
        return c

    def snap(ui, name):
        local = ui.folder / name
        ui.rpc("snap", {"path": str(local)}, timeout=30)
        shutil.copyfile(local, out / name)

    def pick(ui, path):
        ui.tap("format-insert-browse")
        until(lambda: ui.rpc("tree")["tree"].get("fileDialog"), "picker did not appear")
        event(ui, "file-dialog", path=str(path))
        until(lambda: not ui.rpc("tree")["tree"].get("fileDialog"), "picker did not resolve")
        ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)

    def open_dialog(ui, kind="image"):
        blank_line(ui)
        menu(ui, "format-menu-insert-" + kind)
        until(lambda: node(ui, "format-insert-dialog"), "dialog not shown")

    def err(ui):
        return (node(ui, "format-insert-error") or {}).get("text")

    def cancel(ui):
        ui.tap("format-insert-cancel")
        until(lambda: not node(ui, "format-insert-dialog"), "dialog did not close")

    def submit(ui):
        ui.tap("format-insert-submit")
        ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20); time.sleep(0.3)

    def undo(ui):
        ui.tap("input"); key(ui, "z", cmd=True)
        ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)

    with Inspector(a.binary.resolve(strict=True), out / "host", [doc], watching=False, autosave=False,
                   size=(1440, 900), scale=1, duration=400) as ui:
        ui.rpc("hello", timeout=45); ui.rpc("wait", {"idle": True, "timeout": 20}, timeout=30)
        for _ in range(4):
            if node(ui, "format-menu-trigger"):
                break
            ui.tap("mode-split"); time.sleep(0.4); ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
        until(lambda: node(ui, "format-menu-trigger"), "toolbar missing")
        original = source(ui)

        refs = {}
        if not a.baseline_red:
            for label in ("assets/photo.png", "assets/My Pic.png", "assets/inside.png"):
                open_dialog(ui)
                write_field(ui, "format-insert-destination", label)
                refs[label] = field_crop(ui, "ref-" + label.replace("/", "-").replace(" ", "_"))
                cancel(ui)

        # 1. external image -> staged, not copied
        open_dialog(ui); pick(ui, img_a)
        e1 = err(ui)
        snap(ui, "staged-external.png")
        if a.baseline_red:
            check("baseline: external image chosen is rejected", e1 == "Choose a file inside this document's folder.", f"err={e1!r}")
        else:
            d1 = same_pixels(field_crop(ui, "staged-photo"), refs["assets/photo.png"])
            check("external image chosen: destination renders exactly like typed 'assets/photo.png', no error", d1 and not e1, f"same_pixels={d1} err={e1!r}")
        check("choosing external image does not copy before Insert", names(assets) == ["inside.png"], names(assets))
        # 2. cancel leaves assets untouched
        cancel(ui)
        check("Cancel after choosing external image leaves assets/ untouched", names(assets) == ["inside.png"], names(assets))
        check("Cancel leaves document unchanged", source(ui) == original, source(ui))

        if not a.baseline_red:
            # 3. submit copies and inserts, undoable
            open_dialog(ui); write_field(ui, "format-insert-label", "Photo"); pick(ui, img_a); submit(ui)
            s3 = source(ui)
            check("Insert copies external image to assets/photo.png",
                  (assets / "photo.png").exists() and (assets / "photo.png").read_bytes() == img_a.read_bytes(), names(assets))
            check("Insert writes ![Photo](<assets/photo.png>) and closes dialog",
                  "![Photo](<assets/photo.png>)" in s3 and not node(ui, "format-insert-dialog"), s3)
            snap(ui, "after-insert.png")
            undo(ui)
            check("one Undo reverts the inserted image text", source(ui) == original, source(ui))

            # 4. same name from another folder -> photo-1.png
            open_dialog(ui); pick(ui, img_b); submit(ui)
            s4 = source(ui)
            check("same-named external image saved as assets/photo-1.png without overwrite",
                  (assets / "photo-1.png").exists() and (assets / "photo-1.png").read_bytes() == img_b.read_bytes()
                  and (assets / "photo.png").read_bytes() == img_a.read_bytes() and "assets/photo-1.png" in s4,
                  f"assets={names(assets)} src={s4!r}")
            undo(ui)

            # 5. name with spaces
            open_dialog(ui); pick(ui, spaced)
            d5 = same_pixels(field_crop(ui, "staged-spaced"), refs["assets/My Pic.png"])
            submit(ui); s5 = source(ui)
            check("external image with spaces staged as assets/My Pic.png and inserted",
                  d5 and "![](<assets/My Pic.png>)" in s5 and (assets / "My Pic.png").exists(), f"same_pixels={d5} src={s5!r}")
            undo(ui)

            # 6. inside assets: linked without duplicate
            before6 = names(assets)
            open_dialog(ui); pick(ui, inside)
            d6 = same_pixels(field_crop(ui, "inside"), refs["assets/inside.png"])
            submit(ui); s6 = source(ui)
            check("image already in assets/ linked as assets/inside.png without duplicate",
                  d6 and "assets/inside.png" in s6 and names(assets) == before6, f"same_pixels={d6} assets={names(assets)} src={s6!r}")
            undo(ui)

            # 7. manual edit after staging respected
            before7 = names(assets)
            open_dialog(ui); pick(ui, img_a)
            write_field(ui, "format-insert-destination", "assets/inside.png"); submit(ui); s7 = source(ui)
            check("manual destination edit after staging is respected (no extra copy)",
                  "assets/inside.png" in s7 and names(assets) == before7 and not node(ui, "format-insert-dialog"),
                  f"assets={names(assets)} src={s7!r}")
            undo(ui)

            # 8. copy failure keeps dialog open, document unchanged
            open_dialog(ui); pick(ui, gone); gone.unlink(); before8 = names(assets); submit(ui)
            e8 = err(ui)
            check("copy failure shows error, keeps dialog open, no document change",
                  bool(e8) and node(ui, "format-insert-dialog") and source(ui) == original and names(assets) == before8,
                  f"err={e8!r} src={source(ui)!r}")
            if node(ui, "format-insert-dialog"):
                cancel(ui)

            # 9. link dialog still rejects external files
            open_dialog(ui, "link"); pick(ui, link_ext); e9 = err(ui)
            check("Insert link still rejects external files", e9 == "Choose a file inside this document's folder." and source(ui) == original, f"err={e9!r}")
            cancel(ui)
        check("saved file on disk untouched (no implicit save)", doc.read_text() == "First\n\nLast\n")
        check("document text restored to original after Undo steps", source(ui) == original, source(ui))
    (out / "checks.json").write_text(json.dumps(checks, indent=2, ensure_ascii=False))
    failed = [c for c in checks if not c["ok"]]
    print(f"{len(checks) - len(failed)}/{len(checks)} passed")
    raise SystemExit(1 if failed else 0)


if __name__ == "__main__":
    main()
