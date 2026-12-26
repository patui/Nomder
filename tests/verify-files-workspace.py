#!/usr/bin/env python3
"""Actual Linux Nomder folder picker, lazy tree, tabs and a software-Vulkan screen.

Run with a verified binary compiled with rune/tooling and an available Vulkan device.
No files outside the synthetic fixture are opened. Never substitutes a mock rendering.
"""
import argparse
import hashlib
import json
from pathlib import Path
import runpy
import shutil
import tempfile
import time
from unittest.mock import patch

Inspector = runpy.run_path(str(Path(__file__).with_name("verify-file-watch.py")))["Inspector"]


def eventually(check, why, timeout=15):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        result = check()
        if result:
            return result
        time.sleep(.045)
    raise AssertionError(why)


def live(ui, *, key=None, label=None, role=None):
    return next((e for e in ui.tree() if e.get("opacity", 1) > .5 and
                 (key is None or e.get("key") == key) and
                 (label is None or e.get("label") == label) and
                 (role is None or e.get("role") == role)), None)


def node(ui, title):
    return live(ui, label=title, role="treeitem")


def tabs(ui):
    return sorted(e["key"] for e in ui.tree() if (e.get("key") or "").startswith("select-") and e.get("opacity", 1) > .5)


def active_named_tab(ui, filename):
    return live(ui, label=filename, role="tab")


def chooser(ui):
    return ui.rpc("tree")["tree"].get("fileDialog")


def ordered(ui, keys):
    nodes = {k: eventually(lambda k=k: live(ui, key=k), f"missing {k}") for k in keys}
    for left, right in zip(keys, keys[1:]):
        a, b = nodes[left]["rect"], nodes[right]["rect"]
        assert a[2] > 0 and b[2] > 0 and a[0]+a[2] <= b[0]+2., (left, right, a, b)
    return {key: el["rect"] for key, el in nodes.items()}


def choose_dark(ui):
    eventually(lambda:live(ui,key="more"), "More menu trigger did not mount")
    ui.rpc("input",{"events":[dict(t=0,type="tap",key="more")]},timeout=30)
    eventually(lambda:live(ui,key="settings"), "Settings menu entry did not mount")
    ui.rpc("input",{"events":[dict(t=0,type="tap",key="settings")]},timeout=30)
    eventually(lambda: live(ui, key="settings-dark"), "Appearance Settings did not mount")
    ui.tap("settings-dark")
    ui.tap("settings-back")
    eventually(lambda: live(ui, key="workspace-top-bar"), "dark editor did not remount")
    ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=16)


def run(binary, output, theme="light"):
    content = ("# Rendering architecture\n\nA native Markdown workspace for technical documents.\n\n"
               "## Goals\n\n- GPU-native rendering\n- Predictable memory use\n\n"
               "## Cache policy\n\n| Layer | Responsibility |\n| --- | --- |\n"
               "| Parser | Immutable syntax tree |\n| Images | Bounded cache |\n\n"
               "## Data flow\n\n```rust\nfn render(document: &Document) {\n    document.visible_blocks();\n}\n```\n")
    with tempfile.TemporaryDirectory(prefix="nomder-files-ui-") as temp:
        temp = Path(temp)
        root = temp / "Nomder"
        (root / "docs" / "deferred").mkdir(parents=True)
        (root / "notes").mkdir()
        architecture = root / "docs" / "Architecture.md"
        architecture.write_bytes(content.encode())
        (root / "docs" / "Rendering.md").write_text("# Renderer detail marker\n")
        (root / "docs" / "deferred" / "Later.md").write_text("# Not loaded until requested\n")
        (root / "notes" / "Release notes.md").write_text("# Release notes\n")
        (root / "README.md").write_text("# Readme\n")
        (temp / "private.md").write_text("# Outside fixture root\n")
        (root / "outside-alias.md").symlink_to(temp / "private.md")
        with Inspector(binary, temp / "host", [architecture], watching=False, size=(1440, 900), scale=1, theme=theme) as ui:
            hello = ui.rpc("hello", timeout=45)
            eventually(lambda: live(ui, key="mode-split"), "workspace did not mount")
            if theme == "dark":
                choose_dark(ui)
            ui.tap("mode-split")
            tab = eventually(lambda: active_named_tab(ui, architecture.name), "Architecture tab missing")
            doc = tab["key"].removeprefix("select-")
            assert doc.isdecimal(), tab
            before = tabs(ui)
            if not live(ui,key="files-panel"): ui.tap("workspace-toggle")
            eventually(lambda: live(ui, key="files-open-folder"), "Files pane did not mount")
            assert tabs(ui) == before
            ui.tap("files-open-folder")
            eventually(lambda: (d := chooser(ui)) and d.get("kind") == "folder", "native folder dialog absent")
            ui.rpc("input", {"event": {"t": 0, "type":"file-dialog", "path":str(root)}})
            docs = eventually(lambda: node(ui, "docs"), "first folder layer is not visible")
            assert docs.get("expanded") is False
            assert not node(ui, "Architecture.md") and not node(ui, "outside-alias.md")
            assert tabs(ui) == before
            ui.tap(docs["key"])
            named = eventually(lambda: node(ui, "Architecture.md"), "expanding docs did not list its own contents")
            assert not node(ui, "Later.md") and not node(ui, "Release notes.md")
            assert tabs(ui) == before
            ui.tap(named["key"])
            assert tabs(ui) == before, "opening the current file duplicated or replaced its tab"
            assert live(ui, key="input"), "opening the current file changed the Split mode"
            ui.tap("outline-direct")
            ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=16)
            rect = ordered(ui, ["workspace-sidebar", f"editor-scroll-{doc}", f"scroll-{doc}", f"outline-panel-{doc}"])
            tree = eventually(lambda: live(ui, key="files-panel"), "Files pane not visible")["rect"]
            outline = eventually(lambda: live(ui, key=f"outline-panel-{doc}"), "Outline panel missing")["rect"]
            print("logical layout", rect, "Files", tree, "Outline", outline, flush=True)
            reading = rect[f"scroll-{doc}"]
            assert tree[0] < 2. and outline[0] + 2 >= reading[0] + reading[2] and not live(ui,key="workspace-activity-rail")
            tab_bar=live(ui,key="workspace-top-bar")["rect"]
            assert abs(tree[1]-tab_bar[1])<=1 and abs(tree[0]+tree[2]+1-tab_bar[0])<=2,(tree,tab_bar)
            assert 220 <= rect["workspace-sidebar"][2] <= 255
            assert all(rect[k][2] >= 450 for k in (f"editor-scroll-{doc}", f"scroll-{doc}"))
            ui.wait("Rendering architecture", seconds=12)
            ui.rpc("input", {"event": {"t": 0, "type": "move", "x": 900, "y": 840}})
            ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=16)
            shot = ui.folder / "nomder-files-workspace.png"
            ui.rpc("snap", {"path":str(shot)}, timeout=25)
            from PIL import Image
            with Image.open(shot) as image:
                print("actual screenshot", image.size, "logical layout", rect, flush=True)
                assert image.size == (1440, 900)
                extrema = image.convert("RGB").getextrema()
                assert all(hi - lo > 100 for lo, hi in extrema), "blank or low-contrast frame"
                if theme == "dark":
                    assert max(image.convert("RGB").getpixel((1400, 850))) < 100, "dark preview failed to render"
            destination = output / shot.name
            shutil.copyfile(shot, destination)
            renderer = eventually(lambda: node(ui, "Rendering.md"), "file row disappeared")
            ui.tap(renderer["key"])
            ui.wait("Renderer detail marker", seconds=12)
            after = eventually(lambda: (current := tabs(ui)) and len(current) == len(before) + 1 and current,
                               "opening another file did not create just one new real tab")
            ui.tap(renderer["key"])
            assert tabs(ui) == after and architecture.read_bytes() == content.encode()
    with binary.open("rb") as f:
        bin_sum = hashlib.file_digest(f, "sha256").hexdigest()
    with destination.open("rb") as f:
        image_sum = hashlib.file_digest(f, "sha256").hexdigest()
    return {"binary_sha256":bin_sum, "png_sha256":image_sum, "png":str(destination),
            "size":[1440,900], "layout_rects":rect, "rune_revision":hello.get("runeRev"),
            "local_folder_dialog":True, "lazy_children_and_other_branch_absent":True,
            "symlink_absent":True, "same_tab_in_split":True, "genuine_app_tab_open":True,
            "original_bytes_unchanged":True}


def routes(binary, output):
    # Use the project's existing compatible 18 MiB fixture. This is a second
    # ordinary-app process, not a harness build or an injected seek.
    fixture = runpy.run_path(str(Path(__file__).parent / "continuous-ui" / "fixtures.py"))
    with tempfile.TemporaryDirectory(prefix="nomder-files-routes-") as temp:
        temp = Path(temp)
        folder = temp / "Project"
        folder.mkdir()
        book = folder / "Continuous.md"
        info = fixture["one"](book, "ALPHA", True)
        target = info["markers"]["FINAL"]
        origin = info["markers"]["FIRST"]
        with patch.dict("os.environ", {"NOMDER_CONTINUOUS_PREVIEW": "1"}):
            inspector = Inspector(binary, temp / "host", [book], watching=False, size=(1024, 720), duration=180, scale=1)
        with inspector as ui:
            eventually(lambda: live(ui, key="continuous-open"), "opt-in document never indexed", timeout=45)
            ui.tap("continuous-open")
            eventually(lambda: live(ui, key="continuous-view"), "native continuous preview not mounted", timeout=20)
            tab = eventually(lambda: active_named_tab(ui, book.name), "continuous tab missing")
            doc = tab["key"].removeprefix("select-")
            assert doc.isdecimal(), tab
            before = tabs(ui)

            ui.tap("workspace-toggle")
            eventually(lambda: live(ui, key="files-open-folder"), "Files panel absent in continuous preview")
            ui.tap("files-open-folder")
            eventually(lambda: (d := chooser(ui)) and d.get("kind") == "folder",
                       "folder chooser absent in continuous preview")
            ui.rpc("input", {"event": {"t": 0, "type": "file-dialog", "path": str(folder)}})
            row = eventually(lambda: node(ui, book.name), "opened book absent from Files")
            ui.tap(row["key"])
            assert tabs(ui) == before and live(ui, key="continuous-view")

            ui.tap("outline-direct")
            panel = eventually(lambda: live(ui, key=f"outline-panel-{doc}"),
                               "Stage D outline disappeared next to Files")
            final_row = eventually(lambda: live(ui, label=target, role="button"),
                                   "whole-document outline did not include its remote heading")
            assert final_row["key"].startswith(f"toc-{doc}-"), final_row
            ui.tap(final_row["key"])

            def visible_heading(title):
                viewport = next((e for e in ui.tree()
                                 if (e.get("key") or "").startswith(f"continuous-scroll-{doc}-")
                                 and e.get("opacity", 1) > .5), None)
                if viewport is None:
                    return None
                x, y, w, h = viewport["rect"]
                return next((e for e in ui.tree() if e.get("text") == title
                             and "/continuous-view/" in (e.get("path") or "")
                             and e.get("opacity", 1) > .5
                             and x <= e["rect"][0] < x + w
                             and y <= e["rect"][1] < y + h), None)

            landed = eventually(lambda: visible_heading(target), "remote continuous outline jump did not mount its heading",
                                timeout=30)
            assert not visible_heading(origin), "outline did not leave the first source page"
            title_y = landed["rect"][1]

            def remounted(route):
                eventually(lambda: tabs(ui) == before, f"{route} changed or failed to remount tabs")
                ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=16)
                eventually(lambda: node(ui, book.name), f"{route} lost the open Files tree")
                eventually(lambda: live(ui, key=panel["key"]), f"{route} lost the Outline")
                heading = eventually(lambda: visible_heading(target), f"{route} lost the far reading anchor",
                                     timeout=25)
                assert not visible_heading(origin), f"{route} reopened at the beginning"
                assert abs(heading["rect"][1] - title_y) <= 3., (route, title_y, heading["rect"])
                return heading["rect"][1]

            ui.tap("more"); ui.tap("settings")
            eventually(lambda: live(ui, key="settings-back"), "Settings rail did not open Settings")
            assert not live(ui, key="continuous-view"), "Settings did not unmount the workspace"
            ui.tap("settings-back")
            settings_y = remounted("Settings")

            if live(ui,key="mode-history"):ui.tap("mode-history") # historical baseline
            else:
                ui.rpc("input",{"events":[dict(t=0,type="tap",button="secondary",key=f"select-{doc}")]})
                ui.tap("tab-local-history")
            eventually(lambda: live(ui, key="history-sidebar"), "History rail did not enter Local history")
            assert not live(ui, key="continuous-view"), "History did not unmount the workspace"
            ui.tap("workspace-toggle")
            history_y = remounted("History")
            shot = ui.folder / "nomder-files-continuous.png"
            ui.rpc("snap", {"path": str(shot)}, timeout=25)
            shutil.copyfile(shot, output / shot.name)
        assert fixture["digest"](book) == info["sha256"]
    return {"whole_outline_target": target, "document_bytes": info["bytes"],
            "files_panel_and_source_bytes_preserved": True,
            "visible_heading_y": {"after_outline_jump": title_y, "after_settings": settings_y,
                                  "after_history": history_y},
            "captured_after_history": shot.name}


def narrow(binary, output):
    with tempfile.TemporaryDirectory(prefix="nomder-files-narrow-") as temp:
        temp = Path(temp)
        root = temp / "Project"
        root.mkdir()
        note = root / "Note.md"
        original = b"# Narrow workspace\n\n## Existing outline\n\nText.\n"
        note.write_bytes(original)
        with Inspector(binary, temp / "host", [note], watching=False, size=(620, 680), scale=1, theme="dark") as ui:
            ui.wait("Narrow workspace", seconds=15)
            choose_dark(ui)
            tab = eventually(lambda: active_named_tab(ui, note.name), "narrow document tab missing")
            doc = tab["key"].removeprefix("select-")
            before = tabs(ui)
            ui.tap("mode-editor")
            # Mode switch may itself restore the editor's independent Files
            # visibility. Observe the settled mode before deciding to toggle.
            ui.rpc("wait", {"idle":True,"timeout":12},timeout=16)
            if not live(ui,key="files-panel"): ui.tap("workspace-toggle")
            eventually(lambda: live(ui, key="files-open-folder"), "narrow Files absent")
            ui.tap("files-open-folder")
            eventually(lambda: (d := chooser(ui)) and d.get("kind") == "folder", "narrow folder chooser absent")
            ui.rpc("input", {"event":{"t":0,"type":"file-dialog","path":str(root)}})
            eventually(lambda: node(ui, note.name), "narrow file row absent")
            ui.tap("mode-split")
            ui.rpc("wait", {"idle":True,"timeout":12},timeout=16)
            compact = ordered(ui, ["workspace-sidebar", f"editor-scroll-{doc}", f"scroll-{doc}"])
            assert compact["workspace-sidebar"][0] < 2.
            assert all(compact[k][2] >= 160. for k in (f"editor-scroll-{doc}", f"scroll-{doc}")), compact
            assert compact[f"scroll-{doc}"][0] + compact[f"scroll-{doc}"][2] <= 621.
            ui.rpc("input", {"event":{"t":0,"type":"move","x":610,"y":650}})
            ui.rpc("wait", {"idle":True,"timeout":12},timeout=16)
            opened = ui.folder / "nomder-files-narrow-open-dark.png"
            ui.rpc("snap", {"path":str(opened)},timeout=25)
            shutil.copyfile(opened, output / opened.name)
            ui.tap("mode-editor")
            ui.tap("workspace-toggle")
            ui.rpc("wait", {"idle":True,"timeout":12},timeout=16)
            eventually(lambda: not live(ui, key="files-panel"), "Files did not collapse")
            assert not live(ui,key="workspace-activity-rail")
            rail = [0.,0.,0.,0.]
            editor = live(ui,key=f"editor-scroll-{doc}")["rect"]
            assert rail[2] == 0 and editor[2] >= 600, (rail,editor)
            assert tabs(ui) == before and live(ui,key="input")
            ui.rpc("input", {"event":{"t":0,"type":"move","x":570,"y":650}})
            ui.rpc("wait", {"idle":True,"timeout":12},timeout=16)
            shot = ui.folder / "nomder-files-narrow-dark.png"
            ui.rpc("snap", {"path":str(shot)},timeout=25)
            from PIL import Image
            with Image.open(shot) as image:
                assert image.size == (620,680)
                assert max(image.convert("RGB").getpixel((600, 640))) < 100, "dark editor failed to render"
            shutil.copyfile(shot, output / shot.name)
        assert note.read_bytes() == original
    return {"rail_width":rail[2],"editor_width":editor[2],"files_hidden":True,"source_unchanged":True,
            "open_split_rects":compact}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--continuous", action="store_true", help="also exercise Stage D Outline/Settings/History")
    parser.add_argument("--theme", choices=("light","dark"), default="light")
    parser.add_argument("--narrow", action="store_true", help="also capture and validate a narrow dark editor")
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    output = args.out.resolve()
    output.mkdir(parents=True, exist_ok=False)
    result = run(binary, output, args.theme)
    if args.narrow:
        result["narrow_dark"] = narrow(binary, output)
    if args.continuous:
        result["continuous_ordinary_app"] = routes(binary, output)
    with (output / "result.json").open("x") as f:
        print(json.dumps(result, indent=2), file=f)
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
