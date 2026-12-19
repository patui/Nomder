#!/usr/bin/env python3
"""Replay preview in the real Nomder process. Optionally exercise a public HTTPS PNG."""
import json
import os
import pathlib
import subprocess
import sys
import tempfile

root = pathlib.Path(__file__).resolve().parents[1]
app = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else root / "target/debug/nomder").resolve()
public_image = os.environ.get("NOMDER_TEST_HTTPS_IMAGE")

with tempfile.TemporaryDirectory(prefix="nomder-images-") as directory:
    home = pathlib.Path(directory)
    env = dict(os.environ, NOMDER_STATE_DIR=str(home / "state"), NOMDER_REMOTE_IMAGES="1")
    (home / "local.svg").write_text(
        '<svg xmlns="http://www.w3.org/2000/svg" width="240" height="100">'
        '<rect width="240" height="100" fill="#7654ff"/></svg>', encoding="utf-8")
    document = home / "images.md"
    body = "# Markdown image preview\n\n![Local diagram](local.svg)\n\n"
    body += "![Blocked private host](https://127.0.0.1/image.png)\n\n"
    if public_image:
        body += f"![Public image]({public_image})\n"
    document.write_text(body, encoding="utf-8")
    capture = home / "preview.json"
    command = [str(app), str(document), "--size", "957x620",
               "--at", "14" if public_image else "1.4", "--realtime",
               "--tree", str(capture), "--snap", str(home / "preview.png")]
    subprocess.run(command, cwd=root, check=True, capture_output=True, env=env, timeout=35)
    elements = json.loads(capture.read_text(encoding="utf-8"))["elements"]
    assert any(e.get("text") == "Blocked private host" for e in elements), elements
    assert any(e.get("label") == "Local diagram" and e["rect"][3] >= 60 for e in elements), elements
    assert not any(e.get("text") == "Local diagram" for e in elements), elements
    if public_image:
        assert any(e.get("label") == "Public image" and e["rect"][3] >= 30 for e in elements), elements
        assert not any(e.get("text") == "Public image" for e in elements), elements
    print("PASS: native local image auto-rendered; blocked URL kept alt text"
          + ("; public HTTPS rendered without a click" if public_image else ""))
