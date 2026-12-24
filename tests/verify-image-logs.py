#!/usr/bin/env python3
"""Check the running desktop's local diagnostics using only private synthetic data.

Since #62 image loading records live in the application log (nomder-app.log)
with target "image"/"workspace"; no separate nomder-images-*.log is created.
"""
from pathlib import Path
import hashlib
import json
import os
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
    logs = state / "logs"
    separate = sorted(p.name for p in logs.glob("nomder-images-*.log"))
    assert not separate, f"separate image logs were created: {separate}"
    app_log = logs / "nomder-app.log"
    assert app_log.is_file(), sorted(p.name for p in logs.iterdir())
    lines = app_log.read_text().splitlines()
    by_id = {}
    image_lines = 0
    for line in lines:
        assert "SENTINEL" not in line and "://" not in line, line
        record = json.loads(line)
        if record.get("target") not in ("image", "workspace"):
            continue
        image_lines += 1
        fields = record["fields"]
        assert set(fields) == {"module", "request", "elapsed_ms", "value"}, line
        assert fields["module"] == record["target"], line
        assert record["level"] in ("INFO", "WARN"), line
        assert all(isinstance(fields[k], int) for k in ("request", "elapsed_ms", "value")), line
        by_id.setdefault(fields["request"], []).append(record["event"])
    assert image_lines, lines
    assert any({"Started", "DiskFresh", "DecodeReady"} <= set(v) for v in by_id.values()), by_id
    assert any({"Started", "OfflineUnavailable"} <= set(v) for v in by_id.values()), by_id
    assert sum("DiskFresh" in v for v in by_id.values()) == 1
    print(f"PASS: image loading wrote {image_lines} redacted, correlated records into nomder-app.log; "
          "no nomder-images-*.log was created")
