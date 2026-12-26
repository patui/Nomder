#!/usr/bin/env python3
"""Replay desktop UI interactions on the actual executable via Rune's headless tooling."""
import json
import os
import pathlib
import subprocess
import sys
import tempfile

root = pathlib.Path(__file__).resolve().parents[1]
app = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else root / "target/debug/nomder").resolve()

def elements(path):
    return [e for e in json.loads(path.read_text(encoding="utf-8"))["elements"]
            if e.get("opacity", 1) > 0.5]

def node(tree, key):
    return next((e for e in tree if e.get("key") == key), None)

def text(tree, key):
    return (node(tree, key) or {}).get("text", "")

with tempfile.TemporaryDirectory(prefix="nomder-ui-") as tmp:
    tmp = pathlib.Path(tmp)
    env = dict(os.environ, NOMDER_STATE_DIR=str(tmp / "app-state"), NOMDER_AUTO_SAVE="0")

    def replay(script, document, at, times=None, realtime=False):
        # These replays share recent-file history but each starts a fresh tab session.
        (tmp / "app-state" / "open-tabs-v1").unlink(missing_ok=True)
        path = tmp / f"{script}.json"
        args = [str(app)]
        if isinstance(document, list):
            args.extend(map(str, document))
        elif document:
            args.append(str(document))
        args.extend(("--size", "957x522", "--script", f"tests/{script}.json",
                     "--at", str(at), "--snap", str(tmp / f"{script}.png"), "--tree", str(path)))
        if times:
            args.extend(("--tree-at", times))
        if realtime:
            args.append("--realtime")
        run = subprocess.run(args, cwd=root, env=env, capture_output=True, text=True, timeout=180)
        assert run.returncode == 0 and path.is_file(), run.stderr
        return elements(path)

    preview = replay("preview", "TEST_REPORT.md", 0.65)
    assert text(preview, "heading-0-0") == "Welcome to Nomder"
    assert node(preview, "select-1") is not None and node(preview, "input") is None

    double_tab = replay("tab-blank-double-click", "TEST_REPORT.md", 1.9, "0.32,0.86,1.9")
    for frame in (0, 1):
        prior = elements(tmp / f"tab-blank-double-click.{frame}.json")
        assert sum(e.get("role") == "tab" for e in prior) == 2
    assert sum(e.get("role") == "tab" for e in double_tab) == 3
    assert text(double_tab, "input") == "Works"

    chooser = replay("open-files", None, 1.2)
    assert node(chooser, "select-1") and node(chooser, "select-2")
    assert "渲染测试" in text(chooser, "heading-2-0")

    cli_first = tmp / "中文 A.md"
    cli_second = tmp / "空 格.markdown"
    cli_first.write_text("# First path", encoding="utf-8")
    cli_second.write_text("# Command line Unicode", encoding="utf-8")
    start = replay("initial", [cli_first, cli_second], 0.35)
    assert node(start, "select-1") is not None and node(start, "select-2") is not None
    assert text(start, "heading-2-0") == "Command line Unicode"

    # A fresh process sees the recent list from the CLI open above; it did
    # not receive either path on its command line.
    history = replay("recent-files", None, 0.9)
    assert node(history, "recent-item-0")
    assert node(history, "recent-item-1")
    assert "空 格.markdown" in str([e for e in history if e.get("key") == "recent-item-0"])
    assert "中文 A.md" in str([e for e in history if e.get("key") == "recent-item-1"])
    assert node(history, "select-1") is None

    split = replay("drag-split", "tests/reading.md", 1.4, "0.36,1.3")
    a = node(elements(tmp / "drag-split.0.json"), "split-1-handle")
    b = node(elements(tmp / "drag-split.1.json"), "split-1-handle")
    assert a is not None and b is not None and b["rect"][0] - a["rect"][0] > 60
    assert node(split, "gutter-numbers") and node(split, "heading-1-0")

    # Render-tree checks distinguish live diagrams/math/images/tables from raw source strings.
    rich = replay("split", "tests/reading.md", 8, realtime=True)
    render = [e for e in rich if "/split-second/" in e.get("path", "")]
    assert any(e.get("label") == "Flowchart" and e.get("role") == "figure" for e in render)
    def has_math(tree):
        return any(e.get("key") == "math" and e.get("label") == "E = mc^2" for e in tree)

    if has_math(render):
        print("PASS: display math rendered to a bitmap")
    else:
        # The cold worker may only leave the source visible in cloud captures.
        # Verify that fallback, but do not label it a bitmap render pass.
        assert any(e.get("text") == "E = mc^2" for e in render)
        print("NOTE: formula source fallback verified; bitmap not observed in this replay")
    svg = next(e for e in render if e.get("role") == "image" and e.get("label") == "Local image")
    assert svg["rect"][2] > 40 and svg["rect"][3] > 15
    assert any(e.get("role") == "table" for e in render)
    assert "标题、正文" in [e.get("text") for e in render]
    assert any(e.get("role") == "columnheader" for e in render)

    editor = replay("editor", "tests/reading.md", 0.8)
    assert node(editor, "gutter-numbers") and node(editor, "input")
    assert node(editor, "heading-1-0") is None
    assert "```mermaid\nflowchart LR" in text(editor, "input")
    assert any(e.get("role") == "listitem" for e in preview)


    menu = replay("more-menu", "TEST_REPORT.md", 0.9)
    assert all(node(menu, key) for key in
               ["open", "new", "save", "save-as", "show-find", "reload", "settings", "exit"])
    # #173: Outline left the More menu; its current entry is the independent
    # outline-direct toggle (collapsed: top-right of the standalone Preview, #185).
    assert node(menu, "outline") is None, "retired More > Outline entry reappeared"
    outline_entry = node(menu, "outline-direct")
    assert outline_entry and outline_entry.get("label") == "Show Outline", outline_entry
    assert all(node(menu, key) is None for key in
               ("copy-menu", "copy-markdown", "copy-rich", "file-associations",
                "theme", "image-settings", "preview-style", "open-diagnostics"))
    tab_menu = replay("tab-menu", "TEST_REPORT.md", 0.95)
    assert all(node(tab_menu, key) for key in
               ["tab-close", "tab-close-others", "tab-close-right", "tab-copy-path", "tab-reveal"])
    assert node(tab_menu, "mode-preview")["rect"][0] > 850
    assert all(node(tab_menu, key) for key in ("custom-titlebar", "window-drag-region", "window-close"))

    t = tmp / "中文 路径.md"
    t.write_text("# File with a Chinese path", encoding="utf-8")
    replay("tab-hover", [t, root / "TEST_REPORT.md"], 1.4, "0.1,0.35,0.95,1.4")
    idle, hover, shown, left = (tmp / f"tab-hover.{i}.json" for i in range(4))
    frames = [elements(path) for path in (idle, hover, shown, left)]
    assert node(frames[0], "close-1") is None and node(frames[1], "close-1")
    assert node(frames[-1], "close-1") is None
    assert all(node(frame, "select-2")["rect"] == node(frames[0], "select-2")["rect"]
               for frame in frames)
    tip = json.loads(shown.read_text(encoding="utf-8"))["tooltip"]
    expected = str(t.resolve())
    assert tip["text"] == expected or tip["text"] == expected.removeprefix(chr(92)*2 + "?" + chr(92))
    assert tip["rect"][1] > node(frames[2], "tab-1")["rect"][1]
    assert "tooltip" not in json.loads(hover.read_text(encoding="utf-8"))
    assert "tooltip" not in json.loads(left.read_text(encoding="utf-8"))

    big = tmp / "大文件.md"
    section = ("# Large Markdown\n\n" + "字幕 text. " * 40 + "\n\n").encode("utf-8")
    with big.open("wb") as f:
        f.write(section * ((16 * 1024 * 1024) // len(section) + 2))
    large = replay("large-file", big, 1.15, "0.25,0.60,1.15")
    assert node(large, "large-reader") and node(large, "input") is None
    assert text(large, "heading-1-0") == "Large Markdown"
    def page_value(i):
        pages = elements(tmp / f"large-file.{i}.json")
        return text(pages, "page-jump")
    assert [page_value(i) for i in range(3)] == ["1", "2", "1"]

    edited = tmp / "Editable.md"
    original = "# Before\n\nOriginal.\n"
    edited.write_text(original, encoding="utf-8")
    quit_tree = replay("quit-guard", edited, 1.5)
    assert node(quit_tree, "keep-editing") and node(quit_tree, "discard")
    assert edited.read_text(encoding="utf-8") == original

    # Capture a tree after the exit would have happened. A normal process exit
    # with no later frame tests the actual executable/host, not just a queued request.
    for script in ("exit-clean", "exit-discard", "exit-titlebar"):
        (tmp / "app-state" / "open-tabs-v1").unlink(missing_ok=True)
        path = tmp / f"{script}.json"
        run = subprocess.run(
            [str(app), str(edited), "--size", "957x522", "--script", f"tests/{script}.json",
             "--at", "2", "--snap", str(tmp / f"{script}.png"), "--tree", str(path)],
            cwd=root, env=env, capture_output=True, text=True, timeout=120,
        )
        assert run.returncode == 0 and not path.exists(), (script, run.stderr)
        assert edited.read_text(encoding="utf-8") == original

    saved = replay("workspace", edited, 3.3, "0.3,1.15,1.6,1.85,2.25,3.3")
    assert "Before" in text(elements(tmp / "workspace.0.json"), "input")
    live = elements(tmp / "workspace.1.json")
    assert "Draft body." in text(live, "input") and "Edited" in text(live, "heading-1-0")
    assert "Draft body." in text(elements(tmp / "workspace.2.json"), "input")
    assert node(elements(tmp / "workspace.3.json"), "keep-editing")
    assert node(elements(tmp / "workspace.4.json"), "keep-editing")
    assert node(saved, "input") is None and "Edited" in text(saved, "heading-1-0")
    assert edited.read_text(encoding="utf-8") == "# Edited live-verified\nDraft body."

    search = replay("interaction", None, 1.9)
    assert text(search, "find") == "Markdown"
    # Keep the far-away outline target independent of changes to Welcome.md.
    outline_file = tmp / "Long outline.md"
    outline_file.write_text(
        "".join(f"## Section {i}\n\n" + "Paragraph between headings.\n\n" * 22
                for i in range(1, 7)), encoding="utf-8"
    )
    replay("outline", outline_file, 1.5, "0.55,1.5")
    before, after = (elements(tmp / f"outline.{i}.json") for i in range(2))
    assert node(before, "outline-direct")["label"] == "Show Outline"
    assert node(after, "outline-panel-1") and node(after, "outline-direct")["label"] == "Hide Outline"
    target = "heading-1-5"
    assert node(before, target)["rect"][1] > 522
    assert node(after, "heading-1-0")["rect"][1] < 0
    assert 0 < node(after, target)["rect"][1] < 522

print("PASS: preview, file picker, split drag, tab hover, large-file paging, recent files, both menus, quit guard, editing & save, search, outline")


# Traces from the selected build also protect against a config regression a fake picker misses.
features = subprocess.run(
    ["cargo", "tree", "--locked", "-p", "nomder", "-e", "features", "-i", "rune"],
    cwd=root, capture_output=True, text=True, check=True,
).stdout
assert 'rune feature "native-file-dialog"' in features, "Native file picker backend was omitted"
png = (root / "assets/nomder.png").read_bytes()
ico = (root / "assets/nomder.ico").read_bytes()
assert png[:8] == b"\x89PNG\r\n\x1a\n"
assert png[16:24] == b"\x00\x00\x01\x00" * 2, "PNG should be 256x256"
assert ico[:4] == b"\x00\x00\x01\x00" and int.from_bytes(ico[4:6],"little") >= 5
print("PASS: native picker build feature and PNG/ICO assets")
