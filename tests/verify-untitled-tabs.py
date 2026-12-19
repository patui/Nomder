#!/usr/bin/env python3
"""Native executable replay for numbered unnamed tabs and mixed-session restore."""
import json
import os
import pathlib
import subprocess
import sys
import tempfile

root = pathlib.Path(__file__).resolve().parents[1]
app = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else root / "target/debug/nomder").resolve()

with tempfile.TemporaryDirectory(prefix="nomder-untitled-") as temp:
    home = pathlib.Path(temp)
    state = home / "state"
    env = dict(os.environ, NOMDER_STATE_DIR=str(state), NOMDER_AUTO_SAVE="1",
               NOMDER_REMOTE_IMAGES="0")
    named = home / "已保存.md"
    named.write_text("# Saved", encoding="utf-8")

    def run(name, *, args=(), events=(), at=2.0):
        capture = home / f"{name}.json"
        command = [str(app), *map(str, args), "--size", "1100x550", "--at", str(at),
                   "--tree", str(capture), "--snap", str(home / f"{name}.png")]
        if events:
            script = home / f"{name}-events.json"
            script.write_text(json.dumps(events), encoding="utf-8")
            command += ["--script", str(script)]
        result = subprocess.run(command, env=env, cwd=root, capture_output=True, timeout=40)
        assert result.returncode == 0, result.stderr.decode(errors="replace")
        return json.loads(capture.read_text(encoding="utf-8"))["elements"] if capture.exists() else []

    def names(elements):
        return [e["label"] for e in elements if e.get("role") == "tab"]

    def input_text(elements):
        return next(e.get("text", "") for e in elements if e.get("key") == "input")

    run("create", args=[named], at=3.1, events=[
        {"t": .12, "type": "double-click", "key": "empty-tab-strip"},
        {"t": .65, "type": "key", "name": "n", "cmd": True},
        {"t": .87, "type": "type", "text": "Keep 2"},
        {"t": 1.30, "type": "tap", "key": "select-2"},
        {"t": 1.59, "type": "tap", "key": "close-2"},
        {"t": 1.85, "type": "key", "name": "n", "cmd": True},
        {"t": 2.05, "type": "tap", "key": "more"},
        {"t": 2.31, "type": "tap", "key": "exit"},
    ])
    assert list(state.glob("drafts/*/*.draft")), "typed unnamed tab was not journaled"
    restored = run("restore", at=.7)
    assert names(restored) == ["已保存.md", "Untitled-2.md", "Untitled-3.md"], names(restored)
    assert input_text(restored) == "", "the active blank tab was not restored"
    content = run("restore-typed", events=[{"t": .20, "type": "tap", "key": "select-1"}], at=.72)
    assert input_text(content) == "Keep 2", content
    next_tab = run("next-tab", events=[{"t": .20, "type": "key", "name": "n", "cmd": True}], at=.72)
    assert names(next_tab) == ["已保存.md", "Untitled-2.md", "Untitled-3.md", "Untitled-4.md"], names(next_tab)
    print("PASS: stable numbering, a closed blank tab stays closed, and active blank plus typed drafts restore in order")
