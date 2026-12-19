#!/usr/bin/env python3
"""Restart the real desktop executable with a private, preseeded image cache. No fixture DNS exceptions."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

root = Path(__file__).resolve().parents[1]
app = Path(sys.argv[1]).resolve()
with tempfile.TemporaryDirectory(prefix="nomder-image-restart-") as temp:
    home = Path(temp)
    state = home / "state"
    cache = state / "cache" / "https-images-v1"
    cache.mkdir(mode=0o700, parents=True)
    doc = home / "cache.md"
    url = "https://images.example.invalid/nomder.png"
    doc.write_text(f"# Cached image\n\n![Restart bitmap]({url})", encoding="utf-8")
    data = (root / "assets" / "nomder.png").read_bytes()
    digest = lambda data: hashlib.sha256(data).hexdigest()
    entry = cache / (digest(url.encode()) + ".nimg")
    stamp = int(time.time())
    meta = f"NIMG1\n{stamp} {stamp+1800} 0 0\n:\"fixture\"\n:\n:max-age=1800\n:\n{digest(data)}\n\n"
    entry.write_bytes(meta.encode() + data)
    env = dict(os.environ, NOMDER_STATE_DIR=str(state), NOMDER_REMOTE_IMAGES="1", NOMDER_IMAGE_CACHE_TRACE="1")
    expected = ["disk-fresh", "disk-fresh", "offline-unavailable","disk-stale-revalidate","blocking-validation","blocking-validation"]
    for ix, ((offline, should_render),event) in enumerate(zip([(False, True), (True, True), (True, False),(False,True),(False,False),(False,False)], expected)):
        if offline:
            (state / "image-cache-settings-v1").write_text("disk=1\noffline=1\n")
        if ix == 2:
            entry.unlink()
        if ix >= 3:
            (state / "image-cache-settings-v1").write_text("disk=1\noffline=0\n")
            policy = ["max-age=0, stale-while-revalidate=3600", "no-cache", "max-age=0, must-revalidate"][ix-3]
            old = int(time.time())-10
            meta = f'NIMG1\n{old} {old} {3600 if ix==3 else 0} {0 if ix==3 else 1}\n:"fixture"\n:\n:{policy}\n:\n{digest(data)}\n\n'
            entry.write_bytes(meta.encode()+data)
        tree = home / "tree.json"
        cmd = [str(app), str(doc), "--size", "957x620", "--at", "2.5", "--realtime",
               "--tree", str(tree), "--snap", str(home / "view.png")]
        run = subprocess.run(cmd, cwd=root, env=env, check=True, capture_output=True,
                             text=True, timeout=25)
        actual = [line.split()[-1] for line in run.stderr.splitlines()
                  if line.startswith("nomder-image-cache ")]
        assert actual == [event], actual
        assert url not in run.stderr, "diagnostics printed a private address"
        els = json.loads(tree.read_text(encoding="utf-8"))["elements"]
        painted = any(e.get("role") == "image" and e.get("label") == "Restart bitmap"
                      and e["rect"][3] >= 30 for e in els)
        assert painted == should_render, [(e.get("label"),e.get("text"),e.get("role")) for e in els]
    print("PASS: real process first open from fresh L2, restart offline hit, restart offline miss, permitted stale paints before network, restricted stale stays hidden")
