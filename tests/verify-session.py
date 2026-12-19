#!/usr/bin/env python3
"""Drive separate actual Nomder processes to verify the tab session."""
import json
import os
import pathlib
import subprocess
import sys
import tempfile

root = pathlib.Path(__file__).resolve().parents[1]
app = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else root / "target/debug/nomder").resolve()

with tempfile.TemporaryDirectory(prefix="nomder-session-") as temp:
    home = pathlib.Path(temp)
    state = home / "state"
    env = dict(os.environ, NOMDER_STATE_DIR=str(state))
    one, two, three, external = [home / f"{title}.md" for title in ("甲", "乙", "丙", "外部")]
    for path, body in zip((one, two, three, external), ("First", "Second", "Third", "External")):
        path.write_text(f"# {body}\n", encoding="utf-8")

    original = "# Second\n\n" + "Some sample text.\n" * 110 + "编辑位置"
    two.write_text(original, encoding="utf-8")

    def run(name, files=(), steps=None):
        tree = home / f"{name}.json"
        args = [str(app), *map(str, files), "--size", "957x522", "--at", "1.25",
                "--snap", str(home / f"{name}.png"), "--tree", str(tree)]
        if steps:
            script = home / f"{name}-script.json"
            script.write_text(json.dumps(steps), encoding="utf-8")
            args.extend(("--script", str(script)))
        subprocess.run(args, env=env, cwd=root, capture_output=True, check=True, timeout=30)
        return json.loads(tree.read_text(encoding="utf-8"))["elements"] if tree.exists() else []

    def tabs(elements):
        return [e["label"] for e in elements if e.get("role") == "tab"]

    # Select a non-final tab then exit normally before the first periodic checkpoint.
    flow = [{"t": .10, "type": "tap", "key": "select-2"},
            {"t": .24, "type": "tap", "key": "mode-editor"},
            {"t": .35, "type": "key", "name": "a", "cmd": True},
            {"t": .46, "type": "key", "name": "Right"},
            {"t": .58, "type": "tap", "key": "more"},
            {"t": .82, "type": "tap", "key": "exit"}]
    assert not run("start", [one, two, three], flow)
    assert (state / "open-tabs-v1").is_file()
    restored = run("restored")
    assert tabs(restored) == ["甲.md", "乙.md", "丙.md"], tabs(restored)
    source = next(e for e in restored if e.get("key") == "input")
    assert source.get("text") == original, source
    assert source["rect"][1] < -500, source["rect"]
    edited = run("continue", steps=[
        {"t": .25, "type": "tap", "key": "mode-split"},
        {"t": .5, "type": "type", "text": "!"},
    ])
    assert any(e.get("key") == "input" and e.get("text") == original + "!" for e in edited)

    # A deleted file is skipped; an explicit file takes focus without duplicating a tab.
    two.unlink()
    restored = run("missing", [one, external])
    assert tabs(restored) == ["甲.md", "丙.md", "外部.md"], tabs(restored)
    assert any(e.get("text") == "External" for e in restored)
    print("PASS: real restart restored ordered Unicode tabs and active tab; editor mode, caret reveal, continued typing, missing file and explicit open handled")
