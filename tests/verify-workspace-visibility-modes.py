#!/usr/bin/env python3
"""#51: Files workspace visibility stays consistent across Preview, Split and Editor,
including restart and legacy two-flag persisted states. Real app under xvfb."""
import argparse, json, runpy, tempfile
from pathlib import Path
h = runpy.run_path(str(Path(__file__).with_name("verify-files-workspace.py")))
Inspector, live, eventually = h["Inspector"], h["live"], h["eventually"]

MAGIC_V2 = b"Nomder folder workspace v2\0"

def shown(ui):
    return bool(live(ui, key="files-panel"))

def label(ui):
    return eventually(lambda: live(ui, key="workspace-toggle"), "toggle missing")["label"]

def mode(ui, name):
    ui.tap("mode-" + name)
    eventually(lambda: live(ui, key="mode-" + name), f"mode {name} control missing")
    ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=16)

def expect(ui, visible, why):
    # allow the frame to settle, then require stability
    if visible:
        eventually(lambda: shown(ui), why)
    else:
        ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=16)
        assert not shown(ui), why
    want = "Hide Files workspace" if visible else "Show Files workspace"
    assert label(ui) == want, (why, label(ui))

def toggle(ui):
    before = shown(ui)
    ui.tap("workspace-toggle")
    eventually(lambda: shown(ui) != before, "toggle did not change Files panel")

def close(ui):
    try:
        ui.tap("window-close")
    except (RuntimeError, AssertionError, BrokenPipeError, TimeoutError):
        pass
    assert ui.proc.wait(timeout=10) == 0

def open_app(binary, folder, doc, state):
    ui = Inspector(binary, folder, [doc], watching=False, state=state, size=(1280, 800), scale=1)
    ui.rpc("hello", timeout=45)
    eventually(lambda: live(ui, key="workspace-toggle"), "no window")
    ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=16)
    return ui

def sequence(ui, modes, visible, tag):
    for m in modes:
        mode(ui, m)
        expect(ui, visible, f"{tag}: Files visibility changed after switching to {m}")

def run(binary, out):
    out.mkdir(parents=True, exist_ok=True)
    results = {}
    with tempfile.TemporaryDirectory(prefix="nomder-uws-") as d:
        t = Path(d); doc = t / "Doc.md"; doc.write_text("# Title\n\nBody text.\n\n## Second\n\nMore.\n")

        # A: user showed Files in Preview, hid it in Split -> Split->Preview must stay hidden; restart keeps it.
        state = t / "profile-a"; state.mkdir()
        with open_app(binary, t / "a1", doc, state) as ui:
            expect(ui, False, "fresh profile starts with Files hidden in Preview")
            toggle(ui); expect(ui, True, "show in preview")
            mode(ui, "split"); expect(ui, True, "Split keeps shown")
            toggle(ui); expect(ui, False, "hide in split")
            sequence(ui, ["preview", "split", "editor", "preview", "editor", "split"], False, "A")
            close(ui)
        saved = (state / "folder-workspace-v1").read_bytes()
        assert saved.startswith(MAGIC_V2) and saved[-1] == 0, saved[-1:]
        with open_app(binary, t / "a2", doc, state) as ui:
            expect(ui, False, "A restart: hidden state not restored")
            sequence(ui, ["split", "editor", "preview"], False, "A restart")
            close(ui)
        results["A_hide_in_split_stays_hidden"] = True

        # B: show in Preview, switch through Split/Editor, stays shown; restart keeps it.
        state = t / "profile-b"; state.mkdir()
        with open_app(binary, t / "b1", doc, state) as ui:
            expect(ui, False, "fresh profile starts hidden")
            toggle(ui); expect(ui, True, "show in preview")
            sequence(ui, ["split", "editor", "preview", "editor", "split", "preview"], True, "B")
            close(ui)
        saved = (state / "folder-workspace-v1").read_bytes()
        assert saved.startswith(MAGIC_V2) and saved[-1] == 3, saved[-1:]
        with open_app(binary, t / "b2", doc, state) as ui:
            expect(ui, True, "B restart: shown state not restored")
            sequence(ui, ["split", "preview"], True, "B restart")
            close(ui)
        results["B_show_in_preview_stays_shown"] = True

        # C: legacy two-flag v2 states. bit0 = reading, bit1 = editing; migrate to reading AND editing.
        for flags, visible in [(0, False), (1, False), (2, False), (3, True)]:
            state = t / f"legacy-{flags}"; state.mkdir()
            (state / "folder-workspace-v1").write_bytes(MAGIC_V2 + (0).to_bytes(4, "little") + b"\0" + bytes([flags]))
            with open_app(binary, t / f"legacy-{flags}-run", doc, state) as ui:
                expect(ui, visible, f"legacy flags={flags} migrated wrong")
                sequence(ui, ["split", "editor", "preview"], visible, f"legacy {flags}")
                close(ui)
            results[f"C_legacy_flags_{flags}"] = "shown" if visible else "hidden"
    (out / "results.json").write_text(json.dumps(results, indent=2))
    print(json.dumps(results))

if __name__ == "__main__":
    p = argparse.ArgumentParser(); p.add_argument("--binary", type=Path, required=True); p.add_argument("--out", type=Path, required=True)
    a = p.parse_args(); run(a.binary.resolve(), a.out)
