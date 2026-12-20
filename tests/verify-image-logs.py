#!/usr/bin/env python3
"""Check the running desktop's local diagnostics using only private synthetic data."""
from pathlib import Path
import hashlib
import os
import re
import subprocess
import sys
import tempfile
import time

app = Path(sys.argv[1]).resolve()
repo = Path(__file__).resolve().parents[1]
digest = lambda x: hashlib.sha256(x).hexdigest()

with tempfile.TemporaryDirectory(prefix="NOMDER_PRIVATE_PATH_SENTINEL-") as root:
    state = Path(root) / "state"
    cache = state / "cache" / "https-images-v1"
    cache.mkdir(mode=0o700, parents=True)
    (state / "image-cache-settings-v1").write_text("disk=1\noffline=1\n")
    doc = Path(root) / "NOMDER_DOCUMENT_SENTINEL.md"
    url = "https://images.example.invalid/NOMDER_PRIVATE_URL_SENTINEL"
    absent = "https://images.example.invalid/secret?token=NOMDER_QUERY_SENTINEL"
    doc.write_text(f"# NOMDER_TEXT_SENTINEL\n\n![cached]({url})\n\n![uncached]({absent})\n")
    png = (repo / "assets" / "nomder.png").read_bytes()
    now = int(time.time())
    meta = f"NIMG1\n{now} {now+1800} 0 0\n:\"NOMDER_ETAG_SENTINEL\"\n:\n:max-age=1800\n:\n{digest(png)}\n\n"
    (cache / (digest(url.encode()) + ".nimg")).write_bytes(meta.encode() + png)
    subprocess.run(
        [str(app), str(doc), "--size", "957x620", "--at", "2.5", "--realtime",
         "--tree", str(Path(root) / "preview.json"), "--snap", str(Path(root) / "preview.png")],
        env={**os.environ, "NOMDER_STATE_DIR": str(state), "NOMDER_REMOTE_IMAGES": "1"},
        check=True, capture_output=True, timeout=30,
    )
    files = list((state / "logs").glob("nomder-images-*.log"))
    assert len(files) == 1, files
    lines = files[0].read_text().splitlines()
    pattern = re.compile(r"v=[\w.\-]+ platform=[\w-]+/[\w-]+ level=INFO module=image "
                         r"request=(\d+) elapsed_ms=(\d+) event=(\w+) value=(\d+)")
    by_id = {}
    for line in lines:
        assert "SENTINEL" not in line and "://" not in line, line
        m = pattern.fullmatch(line)
        assert m, line
        by_id.setdefault(m[1], []).append(m[3])
    assert any({"Started", "DiskFresh", "DecodeReady"} <= set(v) for v in by_id.values()), by_id
    assert any({"Started", "OfflineUnavailable"} <= set(v) for v in by_id.values()), by_id
    assert sum("DiskFresh" in v for v in by_id.values()) == 1
    print("PASS: actual app wrote a redacted, correlated local diagnostic log")
