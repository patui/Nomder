#!/usr/bin/env python3
"""Real-app gate for #34/#36/#38: Insert image dialog copies external images to <doc_dir>/assets/
with short content-hash names (<stem>-<8 hex SHA-256>.<ext>), and defaults Alt text to the
original filename stem (without extension or hash).
Uses only generated files.
Usage: xvfb-run -a python3 tests/verify-insert-image-external.py --binary BIN --out DIR [--baseline-red]

Destination and Alt text inputs expose no text in the inspector tree, so the staged destination
and the auto-filled Alt text are checked by comparing the rendered field pixels with the same
field after typing the expected text."""
import argparse, hashlib, importlib.util, json, shutil, time
from pathlib import Path
from PIL import Image

BASE = importlib.util.spec_from_file_location("ins", Path(__file__).with_name("verify-format-insertions.py"))
INS = importlib.util.module_from_spec(BASE); BASE.loader.exec_module(INS)
Inspector, until, node, event, key, blank_line, write_field = [INS.__dict__[k] for k in
    ("Inspector", "until", "node", "event", "key", "blank_line", "write_field")]

# The "More ▾" menu is hidden for now (#42); open insertions from the direct toolbar buttons.
def menu(ui, action):
    direct = {"format-menu-insert-image": "format-image", "format-menu-insert-link": "format-link"}[action]
    assert not node(ui, "format-menu-trigger"), "hidden More entry is rendered"
    until(lambda: node(ui, direct), "no direct command " + direct)
    ui.tap(direct)



def source(ui):
    return ((node(ui, "input") or {}).get("text") or "").replace("\r\n", "\n")


def hashed(stem, path, ext="png"):
    return f"{stem}-{hashlib.sha256(Path(path).read_bytes()).hexdigest()[:8]}.{ext}"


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

    def label_crop(ui, name):
        path = out / f"crop-{name}.png"
        ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
        local = ui.folder / path.name
        ui.rpc("snap", {"path": str(local)}, timeout=30)
        x, y, w, h = node(ui, "format-insert-label")["rect"]
        with Image.open(local) as im:
            c = im.convert("RGB").crop((int(x) + 4, int(y) + 3, int(x + w) - 4, int(y + h) - 3))
        c.save(out / f"label-{name}.png")
        return c

    def clear_label(ui):
        ui.tap("format-insert-label")
        key(ui, "a", cmd=True)
        key(ui, "Backspace")
        ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)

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
            if node(ui, "format-image"):
                break
            ui.tap("mode-split"); time.sleep(0.4); ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=20)
        until(lambda: node(ui, "format-image"), "toolbar missing")
        assert not node(ui, "format-menu-trigger") and not node(ui, "table-actions-trigger"), "hidden More/Table entry is rendered"
        original = source(ui)

        ha = "assets/" + hashed("photo", img_a)
        hb = "assets/" + hashed("photo", img_b)
        hs = "assets/" + hashed("My Pic", spaced)
        refs = {}
        lrefs = {}
        if not a.baseline_red:
            for label in (ha, hb, hs, "assets/inside.png"):
                open_dialog(ui)
                write_field(ui, "format-insert-destination", label)
                refs[label] = field_crop(ui, "ref-" + label.replace("/", "-").replace(" ", "_"))
                cancel(ui)
            for label in ("photo", "My Pic", "inside", "Photo"):
                open_dialog(ui)
                write_field(ui, "format-insert-label", label)
                lrefs[label] = label_crop(ui, "ref-" + label.replace(" ", "_"))
                cancel(ui)
            open_dialog(ui)
            lrefs[""] = label_crop(ui, "ref-empty")
            cancel(ui)

        # 1. external image -> staged, not copied
        open_dialog(ui); pick(ui, img_a)
        e1 = err(ui)
        snap(ui, "staged-external.png")
        if a.baseline_red:
            check("baseline: external image chosen is rejected", e1 == "Choose a file inside this document's folder.", f"err={e1!r}")
        else:
            d1 = same_pixels(field_crop(ui, "staged-photo"), refs[ha])
            check(f"external image chosen: destination renders exactly like typed hashed '{ha}', no error", d1 and not e1, f"same_pixels={d1} err={e1!r}")
            a1 = same_pixels(label_crop(ui, "auto-photo"), lrefs["photo"])
            check("external image chosen: Alt text auto-filled with original stem 'photo' (no extension, no hash)", a1, f"same_pixels={a1}")
        check("choosing external image does not copy before Insert", names(assets) == ["inside.png"], names(assets))
        # 2. cancel leaves assets untouched
        cancel(ui)
        check("Cancel after choosing external image leaves assets/ untouched", names(assets) == ["inside.png"], names(assets))
        check("Cancel leaves document unchanged", source(ui) == original, source(ui))

        if not a.baseline_red:
            # 3. submit copies and inserts, undoable
            open_dialog(ui); write_field(ui, "format-insert-label", "Photo"); pick(ui, img_a); submit(ui)
            s3 = source(ui)
            check(f"Insert copies external image to {ha}",
                  (docs / ha).exists() and (docs / ha).read_bytes() == img_a.read_bytes(), names(assets))
            check(f"Insert writes ![Photo](<{ha}>) and closes dialog",
                  f"![Photo](<{ha}>)" in s3 and not node(ui, "format-insert-dialog"), s3)
            snap(ui, "after-insert.png")
            undo(ui)
            check("one Undo reverts the inserted image text", source(ui) == original, source(ui))

            # 4. same name, different content, from another folder -> distinct hashed name
            open_dialog(ui); pick(ui, img_b)
            d4 = same_pixels(field_crop(ui, "staged-photo-b"), refs[hb])
            submit(ui)
            s4 = source(ui)
            check("same-named external image with different content saved under its own hashed name, first untouched",
                  ha != hb and (docs / hb).exists() and (docs / hb).read_bytes() == img_b.read_bytes()
                  and (docs / ha).read_bytes() == img_a.read_bytes() and f"assets/{Path(hb).name}" in s4
                  and not (assets / "photo-1.png").exists(),
                  f"assets={names(assets)} src={s4!r}")
            undo(ui)

            # 4b. same image again -> reuse the existing hashed file
            before4b = names(assets)
            open_dialog(ui); pick(ui, img_a)
            d4b = same_pixels(field_crop(ui, "staged-photo-again"), refs[ha])
            submit(ui); s4b = source(ui)
            check("inserting the same external image again reuses the hashed file (preview matches, no duplicate)",
                  d4b and f"![photo](<{ha}>)" in s4b and names(assets) == before4b, f"same_pixels={d4b} assets={names(assets)} src={s4b!r}")
            undo(ui)

            # 4c. simulated collision: hashed name occupied by different bytes -> -1 suffix, preview matches
            collide = ext_a / "collide.png"; Image.new("RGB", (12, 12), (77, 77, 77)).save(collide)
            hc = hashed("collide", collide); hcf = hc[:-4] + "-1.png"
            (assets / hc).write_bytes(b"different-bytes")
            open_dialog(ui); write_field(ui, "format-insert-destination", "assets/" + hcf)
            refs["fallback"] = field_crop(ui, "ref-fallback"); cancel(ui)
            open_dialog(ui); pick(ui, collide)
            d4c = same_pixels(field_crop(ui, "staged-collide"), refs["fallback"])
            submit(ui); s4c = source(ui)
            check("hashed name taken by different bytes: preview and insert use -1 suffix, existing file untouched",
                  d4c and (assets / hc).read_bytes() == b"different-bytes" and (assets / hcf).read_bytes() == collide.read_bytes()
                  and f"assets/{hcf}" in s4c, f"same_pixels={d4c} assets={names(assets)} src={s4c!r}")
            undo(ui)

            # 5. name with spaces
            open_dialog(ui); pick(ui, spaced)
            d5 = same_pixels(field_crop(ui, "staged-spaced"), refs[hs])
            label_crop_before5 = label_crop(ui, "spaced")
            submit(ui); s5 = source(ui)
            l5 = same_pixels(label_crop_before5, lrefs["My Pic"])
            check(f"external image with spaces staged as '{hs}' and inserted as ![My Pic](<{hs}>)",
                  d5 and l5 and f"![My Pic](<{hs}>)" in s5 and (docs / hs).exists(), f"same_pixels={d5} alt_pixels={l5} src={s5!r}")
            undo(ui)

            # 6. inside assets: linked without duplicate
            before6 = names(assets)
            open_dialog(ui); pick(ui, inside)
            d6 = same_pixels(field_crop(ui, "inside"), refs["assets/inside.png"])
            submit(ui); s6 = source(ui)
            check("image already in assets/ linked as ![inside](<assets/inside.png>) without duplicate",
                  d6 and "![inside](<assets/inside.png>)" in s6 and names(assets) == before6, f"same_pixels={d6} assets={names(assets)} src={s6!r}")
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

            # 8b. switching files updates the auto-filled Alt text
            open_dialog(ui); pick(ui, img_a)
            la = same_pixels(label_crop(ui, "switch-a"), lrefs["photo"])
            pick(ui, spaced)
            lb = same_pixels(label_crop(ui, "switch-b"), lrefs["My Pic"])
            submit(ui); s8b = source(ui)
            check("picking another file replaces the auto-filled Alt text (photo -> My Pic)",
                  la and lb and f"![My Pic](<{hs}>)" in s8b, f"first={la} second={lb} src={s8b!r}")
            undo(ui)

            # 8c. manually clearing the auto-filled Alt text inserts empty Alt text
            open_dialog(ui); pick(ui, img_a)
            clear_label(ui)
            le = same_pixels(label_crop(ui, "cleared"), lrefs[""])
            submit(ui); s8c = source(ui)
            check("clearing the auto-filled Alt text inserts ![](...)",
                  le and f"![](<{ha}>)" in s8c and not node(ui, "format-insert-dialog"), f"empty_pixels={le} src={s8c!r}")
            undo(ui)

            # 8d. typed Alt text wins over a later file choice
            open_dialog(ui); write_field(ui, "format-insert-label", "Photo"); pick(ui, spaced)
            lt = same_pixels(label_crop(ui, "typed"), lrefs["Photo"])
            submit(ui); s8d = source(ui)
            check("typed Alt text is kept when a file is chosen afterwards",
                  lt and f"![Photo](<{hs}>)" in s8d, f"same_pixels={lt} src={s8d!r}")
            undo(ui)

            # 8e. cancel resets the auto-fill, reopening starts with empty Alt text
            open_dialog(ui); pick(ui, img_a); cancel(ui)
            open_dialog(ui)
            lr = same_pixels(label_crop(ui, "reopened"), lrefs[""])
            check("reopened dialog starts with empty Alt text", lr, f"same_pixels={lr}")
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
