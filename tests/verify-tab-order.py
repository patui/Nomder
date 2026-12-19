#!/usr/bin/env python3
"""Open real Nomder processes and check reorder motion, pin actions and restart."""
import os
import pathlib
import subprocess
import sys
import tempfile
import json

root = pathlib.Path(__file__).resolve().parents[1]
app = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else root / "target/debug/nomder").resolve()

with tempfile.TemporaryDirectory(prefix="nomder-tab-order-") as temp:
    home = pathlib.Path(temp)
    env = dict(os.environ, NOMDER_STATE_DIR=str(home / "state"), NOMDER_REMOTE_IMAGES="0")
    a, b, c = [home / name for name in ("a.md", "稍长的标签.md", "final.md")]
    for path, body in zip((a, b, c), ("Alpha", "Beta", "Gamma")):
        path.write_text(f"# {body}\n", encoding="utf-8")

    def capture(name, paths=(), steps=(), at=1.3, video_frames=None):
        out = home / f"{name}.json"
        cmd = [str(app), *map(str, paths), "--size", "957x522", "--at", str(at),
               "--tree", str(out), "--snap", str(home / f"{name}.png")]
        if steps:
            script = home / f"{name}-events.json"
            script.write_text(json.dumps(steps), encoding="utf-8")
            cmd += ["--script", str(script)]
        if video_frames:
            cmd += ["--tree-at", video_frames]
        res = subprocess.run(cmd, cwd=root, env=env, capture_output=True, timeout=30)
        assert res.returncode == 0, res.stderr.decode(errors="replace")
        return elements(out)

    def elements(path):
        return json.loads(path.read_text(encoding="utf-8"))["elements"]

    def tab_names(es):
        return [e["label"] for e in es if e.get("role") == "tab"]

    def node(es, key):
        return next((e for e in es if e.get("key") == key), None)

    def center(es, key):
        x, y, w, h = node(es, key)["rect"]
        return x + w / 2, y + h / 2

    original = capture("initial", (a, b, c), at=.28)
    x, y = center(original, "select-1")
    neighbor_x, _ = center(original, "select-2")
    end_x, _ = center(original, "select-3")
    flow = [
        {"t": .10, "type": "tap", "key": "select-2"},
        {"t": .27, "type": "down", "key": "select-1"},
        {"t": .39, "type": "move", "x": end_x + 9, "y": y},
        {"t": .74, "type": "up", "x": end_x + 9, "y": y},
        {"t": 1.18, "type": "secondary-click", "key": "select-3"},
        {"t": 1.42, "type": "tap", "key": "tab-pin"},
    ]
    after = capture("reorder", (a, b, c), flow, at=1.95, video_frames="0.407,0.66")
    partial = center(elements(home / "reorder.0.json"), "select-2")[0]
    advanced = center(elements(home / "reorder.1.json"), "select-2")[0]
    assert advanced < partial - 10 and advanced < neighbor_x - 30, (neighbor_x, partial, advanced)
    assert tab_names(after)[0] == "final.md", tab_names(after)
    restored = capture("restored")
    assert tab_names(restored) == ["final.md", "稍长的标签.md", "a.md"], tab_names(restored)
    assert any(e.get("text") == "Beta" for e in restored)
    assert node(restored, "pin-1")["label"] == "Unpin tab", node(restored, "pin-1")
    after_unpin = capture("unpin", steps=[{"t": .22, "type": "tap", "key": "pin-1"}])
    assert tab_names(after_unpin) == ["final.md", "稍长的标签.md", "a.md"]
    reread = capture("restored-unpinned")
    assert node(reread, "pin-1") is None
    assert any(e.get("text") == "Beta" for e in reread)
    print("PASS: animated tab movement, pin via context, unpin via icon, restart order and active tab")
