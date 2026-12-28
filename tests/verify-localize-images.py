#!/usr/bin/env python3
"""Exercise the native Localize Images menu against an isolated, offline cache."""
import argparse
import hashlib
import json
import os
import platform
import runpy
import time
from datetime import datetime, timezone
from pathlib import Path

HERE = Path(__file__).resolve().parent
helpers = runpy.run_path(str(HERE / "verify-history-compare.py"))
Inspector = helpers["inspector"].Inspector
wait, node, tap, key = (helpers[k] for k in ("wait", "node", "tap", "key"))


def seed(cache, url, data):
    stamp = int(time.time())
    digest = hashlib.sha256(data).hexdigest()
    header = f'NIMG1\n{stamp} {stamp+1800} 0 0\n:"fixture"\n:\n:max-age=1800\n:\n{digest}\n\n'
    name = hashlib.sha256(url.encode()).hexdigest() + ".nimg"
    (cache / name).write_bytes(header.encode() + data)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--commit", required=True)
    args = parser.parse_args()
    out, binary = args.out.resolve(), args.binary.resolve()
    out.mkdir(parents=True, exist_ok=False)
    os.environ["NOMDER_TEST_WINDOW"] = "1"
    state = out / "profile"
    cache = state / "cache" / "https-images-v1"
    cache.mkdir(parents=True)
    (state / "image-cache-settings-v1").write_text("disk=1\noffline=1\n", "utf-8")
    image = (HERE.parent / "assets" / "nomder.png").read_bytes()
    url = "https://img.example.invalid/remote"
    bad = "https://img.example.invalid/bad"
    seed(cache, url, image)
    seed(cache, bad, b"<html>Not an image</html>")
    relative = "assets/remote-" + hashlib.sha256(image).hexdigest()[:8] + ".png"

    def source(dest):
        return (f'# PRIVATE123_文档\r\n\r\n![a]({dest} "Title") ![b](<{dest}>)\r\n\r\n'
                f'![bad]({bad}) ![miss](https://img.example.invalid/miss)\r\n'
                f'![plain](http://img.example.invalid/private) ![local](assets/local.png)\r\n'
                f'\r\n`![skip]({url})` [link]({url})\r\n').encode("utf-8-sig")

    doc = out / "PRIVATE123_test.md"
    original, expected = source(url), source(relative)
    doc.write_bytes(original)
    evidence = dict(commit=args.commit, binary_sha256=helpers["hashfile"](binary),
                    platform=platform.platform(), steps=[])

    def record(name):
        evidence["steps"].append([datetime.now(timezone.utc).isoformat(), name])
        (out / "trace.json").write_text(json.dumps(evidence, indent=2), "utf-8")
        print(name, flush=True)

    def logs():
        rows = []
        for log in (state / "logs").glob("nomder-app*.log"):
            data = log.read_text("utf-8")
            assert not any(s in data for s in ("PRIVATE123_", "img.example.invalid", str(out)))
            assert log.stat().st_size < 512 * 1024 + 4096
            rows.extend(json.loads(line) for line in data.splitlines() if line)
        return rows

    def check_save(wanted):
        key(ui, "s", cmd=True, ctrl=True)
        wait(lambda: doc.read_bytes() == wanted, "saved Markdown differs from expected bytes")

    with Inspector(binary, out / "host", [doc], state=state, autosave=False, remote_images=True,
                   watching=False, size=(1720, 1020)) as ui:
        ui.rpc("hello", timeout=45)
        wait(lambda: any(n.get("role") == "tab" and n.get("label") == doc.name
                         for n in ui.tree()), "no test document")
        version = next(x["fields"]["build_version"] for x in logs() if x["event"] == "startup")
        assert len(args.commit) == 40 and version.endswith("+dev." + args.commit[:7]), version
        evidence["build_version"] = version
        assert not (out / "assets").exists() and doc.read_bytes() == original
        tap(ui, "more")
        wait(lambda: node(ui, "localize-images"), "missing explicit action")
        helpers["paint"](ui, out, "before")
        tap(ui, "localize-images")
        wait(lambda: helpers["text_"](ui, "Images: 2 localized, 2 skipped, 2 failed."),
             "missing mixed completion summary")
        assert doc.read_bytes() == original
        files = list((out / "assets").iterdir())
        assert files == [out / relative] and files[0].read_bytes() == image
        helpers["paint"](ui, out, "after")
        record("Explicit action, two references, one verified asset, skips and offline failures")
        tap(ui, "input")
        check_save(expected)
        record("BOM, CRLF, Unicode, title, alt, brackets, code, ordinary link and failed URLs preserved")
        key(ui, "z", cmd=True, ctrl=True)
        check_save(original)
        key(ui, "z", cmd=True, ctrl=True, shift=True)
        check_save(expected)
        assert files[0].read_bytes() == image
        record("Single Undo and Redo restore exact bytes")
        tap(ui, "more")
        tap(ui, "localize-images")
        wait(lambda: helpers["text_"](ui, "Images: 0 localized, 4 skipped, 2 failed."),
             "no-change summary missing")
        assert doc.read_bytes() == expected and list((out / "assets").iterdir()) == files
        record("Repeat does not rewrite or duplicate")
        tap(ui, "more")
        wait(lambda: node(ui, "exit"), "no exit item")
        try:
            ui.tap("exit")
        except (RuntimeError, BrokenPipeError, AssertionError):
            pass
        assert ui.proc.wait(timeout=15) == 0
    events = [x for x in logs() if x["target"] == "image_localize"]
    assert [x["event"] for x in events] == ["started", "finished"] * 2, events
    assert [x["fields"]["localized"] for x in events[1::2]] == [2, 0]
    assert all(x["fields"]["failed"] == 2 for x in events[1::2])
    evidence["events"] = events
    record("Exit 0, two bounded operation pairs without document or URL canaries")


if __name__ == "__main__":
    main()
