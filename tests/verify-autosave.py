#!/usr/bin/env python3
"""Process-level autosave and hard-stop recovery using the actual desktop build."""
import json
import os
import pathlib
import subprocess
import sys
import tempfile
import time

ROOT = pathlib.Path(__file__).resolve().parents[1]
APP = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else ROOT / "target/debug/nomder").resolve()

with tempfile.TemporaryDirectory(prefix="nomder-autosave-") as temp:
    home = pathlib.Path(temp)
    state = home / "state"
    env = dict(os.environ, NOMDER_STATE_DIR=str(state), NOMDER_AUTO_SAVE="1")
    named = home / "现有 文件.md"
    named.write_text("# Original", encoding="utf-8")

    def command(items, name, at, script=None, realtime=False):
        args = [str(APP), *map(str, items), "--size", "957x522", "--at", str(at),
                "--snap", str(home / f"{name}.png"), "--tree", str(home / f"{name}.json")]
        if script:
            args += ["--script", str(script) if isinstance(script, pathlib.Path) else f"tests/{script}.json"]
        if realtime:
            args.append("--realtime")
        return args

    subprocess.run(command([named], "write", 2.20, "autosave-named", True),
                   env=env, cwd=ROOT, check=True, capture_output=True, timeout=30)
    assert named.read_text(encoding="utf-8") == "# Auto-saved by Nomder"
    assert not list(state.glob("drafts/*/*.draft")), "successful write should clear its journal"

    # Wait for a committed local checkpoint, then hard-kill without closing the UI.
    crash = subprocess.Popen(command([], "interrupted", 22, "autosave-untitled", True),
                             env=env, cwd=ROOT, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        deadline = time.monotonic() + 18
        while time.monotonic() < deadline:
            assert crash.poll() is None, "process exited before the hard-stop test"
            if list(state.glob("drafts/*/*.draft")):
                break
            time.sleep(.05)
        else:
            raise AssertionError("no draft checkpoint after typing")
        crash.kill()
        crash.wait(timeout=10)
    finally:
        if crash.poll() is None:
            crash.kill()
            crash.wait(timeout=10)

    subprocess.run(command([], "recovered", 0.55),
                   env=env, cwd=ROOT, check=True, capture_output=True, timeout=30)
    elements = json.loads((home / "recovered.json").read_text(encoding="utf-8"))["elements"]
    assert any(e.get("key") == "input" and e.get("text") == "# Crash recovery draft" for e in elements)
    assert any(e.get("role") == "tab" and "Recovered" in (e.get("label") or "") for e in elements)
    continuation = home / "continue.json"
    continuation.write_text(json.dumps([
        {"t": .15, "type": "tap", "key": "mode-editor"},
        {"t": .35, "type": "type", "text": "§"},
    ]), encoding="utf-8")
    subprocess.run(command([], "continued", .85, continuation),
                   env=env, cwd=ROOT, check=True, capture_output=True, timeout=30)
    elements = json.loads((home / "continued.json").read_text(encoding="utf-8"))["elements"]
    assert any(e.get("key") == "input" and e.get("text") == "# §Crash recovery draft" for e in elements)
    print("PASS: named file wrote itself; hard-killed untitled buffer and its caret recovered")
