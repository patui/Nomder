#!/usr/bin/env python3
"""Real executable replay for explicitly closed vs. crash-recoverable drafts."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
APP = Path(sys.argv[1] if len(sys.argv) > 1 else ROOT / "target/debug/nomder").resolve()
A = "Closed draft: exact content α"
B = "Open draft: recover this β"

with tempfile.TemporaryDirectory(prefix="nomder-close-regression-") as temp:
    base = Path(temp)
    for mode in ("keyboard", "button", "group", "hard-stop"):
        root = base / mode
        root.mkdir()
        state = root / "state"
        env = dict(os.environ, NOMDER_STATE_DIR=str(state),
                   NOMDER_AUTO_SAVE="1", NOMDER_REMOTE_IMAGES="0")
        events = [
            {"t": .12, "type": "key", "name": "n", "cmd": True},
            {"t": .35, "type": "type", "text": A},
            {"t": 1.52, "type": "key", "name": "n", "cmd": True},
            {"t": 1.76, "type": "type", "text": B},
        ]
        if mode == "group":
            events += [
                {"t": 3.0, "type": "tap", "button": "secondary", "key": "select-2"},
                {"t": 3.30, "type": "tap", "key": "tab-close-others"},
            ]
        elif mode == "button":
            events += [
                {"t": 3.0, "type": "tap", "key": "select-1"},
                {"t": 3.30, "type": "tap", "key": "close-1"},
            ]
        else:
            events += [
                {"t": 3.0, "type": "tap", "key": "select-1"},
                {"t": 3.30, "type": "key", "name": "w", "cmd": True},
            ]
        script = root / "events.json"
        if mode != "hard-stop":
            events += [
                {"t": 3.70, "type": "tap", "key": "more"},
                {"t": 4.0, "type": "tap", "key": "exit"},
            ]
        script.write_text(json.dumps(events), encoding="utf-8")
        args = [
            str(APP), "--size", "957x522", "--at", "40" if mode == "hard-stop" else "4.60",
            "--tree", str(root / "before.json"), "--script", str(script),
        ]
        if mode == "hard-stop":
            proc = subprocess.Popen(args + ["--realtime"], cwd=ROOT, env=env,
                                    stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            try:
                deadline = time.monotonic() + 60
                def open_draft_is_durable():
                    for journal in state.glob("drafts/*/*.draft"):
                        try:
                            if B.encode("utf-8") in journal.read_bytes():
                                return True
                        except FileNotFoundError:
                            pass
                    return False

                while not list(state.glob("closed-drafts/*.md")) or not open_draft_is_durable():
                    assert proc.poll() is None and time.monotonic() < deadline, (
                        "did not observe the closed backup and the open draft checkpoint"
                    )
                    time.sleep(.01)
                proc.kill()
                proc.wait(timeout=10)
            finally:
                if proc.poll() is None:
                    proc.kill()
                    proc.wait(timeout=10)
        else:
            result = subprocess.run(args, cwd=ROOT, env=env, capture_output=True, timeout=120)
            assert result.returncode == 0, result.stderr.decode(errors="replace")
        archive = list(state.glob("closed-drafts/*.md"))
        assert len(archive) == 1 and archive[0].read_text(encoding="utf-8") == A, (mode, archive)
        restored = root / "restored.json"
        result = subprocess.run([str(APP), "--size", "957x522", "--at", "1",
                                 "--tree", str(restored)], cwd=ROOT, env=env,
                                capture_output=True, timeout=120)
        assert result.returncode == 0, result.stderr.decode(errors="replace")
        elements = json.loads(restored.read_text(encoding="utf-8"))["elements"]
        labels = [e["label"] for e in elements if e.get("role") == "tab"]
        assert labels == ["Untitled-2.md"], (mode, labels)
        assert any(e.get("key") == "input" and e.get("text") == B for e in elements), mode
        print(f"PASS: {mode}; A absent and backed up exactly, B restored exactly", flush=True)
