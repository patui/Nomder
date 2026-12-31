#!/usr/bin/env python3
"""Assert actual F3 target pixels in narrow/split windowed tables; not latency."""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import runpy
import time

from fixtures import files as old_fixtures, tabular


STOCK_FIXTURE_SHA = "dc511446680f5ad847eca9baab8597a6561372a47619d1b06ca8253dd0dc7da7"
SINGLE_QUERY = "TABLE ANCHOR CENTRE"
MULTI_QUERY = "Shared Knot Marker"
HISTORICAL_WINDOW = (880, 760)
TIMEOUT = 30  # No relaxed red-response limit.
Inspector = runpy.run_path(str(Path(__file__).resolve().parents[1] / "verify-file-watch.py"))["Inspector"]


def digest(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def record(path, obj):
    path.write_text(json.dumps(obj, ensure_ascii=False, indent=2) + "\n")


def make_fixture(out, scenario):
    out.mkdir(mode=0o700)
    path = out / "source.md"
    if scenario == "historical":
        material = old_fixtures()["windowed.md"]
        query, row_keys = SINGLE_QUERY, ["V057"]
    else:
        pieces = ["# Separate table targets\n\n"]
        query, row_keys = MULTI_QUERY, [f"Table-{label}-Row-057" for label in "AB"]
        for label in "AB":
            rows = [
                [f"Table-{label}-Row-{row:03d}",
                 ("窄栏断行文字，必须保留正文。 " * 7 if row % 7 == 0 else "") +
                 (query if row == 57 else "A routine entry."), str(row)]
                for row in range(104)
            ]
            pieces.append(tabular(["Row", "Description", "Count"], rows))
            pieces.extend(f"## Spacer {label}-{i}\n\n" + "Independent words preserving source byte positions. " * 50 + "\n\n"
                          for i in range(25))
        material = "".join(pieces)
    payload = material.encode()
    assert 64 * 1024 < len(payload) < 500 * 1024
    assert payload.count(query.encode()) == len(row_keys)
    sha = hashlib.sha256(payload).hexdigest()
    if scenario == "historical":
        assert sha == STOCK_FIXTURE_SHA, "must replay the original red bytes"
    path.write_bytes(payload)
    record(out / "fixture.json", {"scenario": scenario, "sha256": sha, "bytes": len(payload),
                                  "needle": query, "markers": row_keys})
    return path, sha, query, row_keys


def node(tree, key):
    return next((e for e in tree if e.get("key") == key and e.get("opacity", 1) > .5), None)


def rendered_text(e):
    return (e.get("text") or "").translate(dict.fromkeys(map(ord, "\u2066\u2067\u2068\u2069")))


def clip(rect, viewport, size, pad=0):
    x, y, w, h = rect
    s, t, v, u = viewport
    left, top = max(0, s, x - pad), max(0, t, y - pad)
    right, bottom = min(size[0], s + v, x + w + pad), min(size[1], t + u, y + h + pad)
    if right > left and bottom > top:
        return (math.ceil(left), math.ceil(top), math.floor(right), math.floor(bottom))


def event(ins, **action):
    res = ins.rpc("input", {"events": [{"t": 0, **action}], "awaitFrame": True, "timeout": TIMEOUT},
                  timeout=TIMEOUT + 5)
    assert res["dispatched"] > 0 and res["presented"], res
    return res


def await_find(ins, condition, path):
    start = time.monotonic()
    while True:
        response = ins.rpc("tree", timeout=TIMEOUT)
        field = node(response["tree"]["elements"], "find")
        count = node(response["tree"]["elements"], "find-count")
        if field and count and condition(field, count):
            return response
        if time.monotonic() - start >= 7:
            record(path, {"frame": response.get("frame"), "field": field, "count": count})
            raise AssertionError(f"Find field failed readiness gate: {path}")
        time.sleep(.02)


def read_pixels(png, boxes, size):
    from PIL import Image
    with Image.open(png) as image:
        sx, sy = image.width / size[0], image.height / size[1]
        assert sx == sy and sx in (1, 2, 3), (image.size, size)
        rgba = image.convert("RGB")
        pixels = sum(1 for x0, y0, x1, y1 in boxes
                     for r, g, b in rgba.crop((int(x0*sx), int(y0*sy), int(x1*sx), int(y1*sy))).getdata()
                     if r >= 180 and g >= 135 and r - g >= 8 and g - b >= 9 and r - b >= 35)
        return pixels / (sx * sy)  # enforce the same threshold in logical pixel area


def proof(ins, folder, label, *, index, expected_row, query, size, at_least, expect_count):
    response = ins.rpc("tree", timeout=TIMEOUT)
    nodes = response["tree"]["elements"]
    viewport = node(nodes, "scroll-1")
    field = node(nodes, "find")
    count = node(nodes, "find-count")
    assert viewport and field and count, "viewport or still-open Find lost"
    assert response["frame"] >= at_least, (response["frame"], at_least)
    assert count["text"] == str(expect_count) and rendered_text(field) == query, (count, field)
    inside = [e for e in nodes if e.get("path", "").startswith(viewport["path"] + "/") and e.get("opacity", 1) > .5]
    markers = [e for e in inside if e.get("key") == f"md-mark-{index}"]
    lines = [clip(m["rect"], viewport["rect"], size, 3) for m in markers]
    boxes = [line for line in lines if line and line[2] > line[0] and line[3] > line[1]]
    row = next((e for e in inside if expected_row in rendered_text(e) and clip(e["rect"], viewport["rect"], size)), None)
    png = folder / f"{label}.png"
    snap = ins.rpc("snap", {"path": str(png)}, timeout=TIMEOUT)
    pixels = read_pixels(png, boxes, size)
    result = {"frame": response["frame"], "snap": snap, "query": query, "match_index": index,
              "expected_row": expected_row, "count": count["text"], "pane": viewport["rect"],
              "visible_expected_row": row and {"path": row["path"], "rect": row["rect"]},
              "matches": [{"path": e["path"], "rect": e["rect"], "text": rendered_text(e)} for e in markers],
              "boxes": boxes, "amber_pixels": pixels}
    record(folder / f"{label}.json", result)
    return bool(row and boxes and pixels > 8)


def replay(args, case, style, material, sha, query, rows):
    folder = args.output / f"{case}-{style}"
    state = folder.with_name(folder.name + "-state")
    state.mkdir(mode=0o700)
    (state / "preview-style-v1").write_text(f"nomder-preview-v1 {style}\n")
    (state / "appearance-v1").write_text(f"nomder-appearance-v1\n13\n{args.zoom}\n\n\n")
    size = HISTORICAL_WINDOW
    samples = []
    # The amber pixel predicate above uses light-theme RGBs, not the ambient OS theme.
    with Inspector(args.binary, folder, [material], watching=False, state=state, size=size, theme="light") as ins:
        hello = ins.rpc("hello", timeout=50)
        assert hello.get("transport") == "stdin", hello
        ins.rpc("wait", {"key": "heading-1-0", "timeout": TIMEOUT}, timeout=TIMEOUT + 5)
        event(ins, type="tap", key="mode-split")
        ins.rpc("wait", {"idle": True, "timeout": TIMEOUT}, timeout=TIMEOUT + 5)
        event(ins, type="key", name="f", cmd=True)
        await_find(ins, lambda field, count: field.get("focused") and not rendered_text(field) and count["text"] == "0",
                   folder / "open-failed.json")
        event(ins, paste=query)
        await_find(ins, lambda field, count: rendered_text(field) == query and count["text"] == str(len(rows)),
                   folder / "query-failed.json")
        steps = [(0, False)] if case == "historical" else [(0, False), (1, False), (0, True), (1, True)]
        for n, (index, reverse) in enumerate(steps):
            packet = event(ins, type="key", name="F3", shift=reverse)
            def capture(which, at_least):
                return proof(ins, folder, f"step-{n}-{which}", index=index, expected_row=rows[index],
                             query=query, size=size, at_least=at_least, expect_count=len(rows))
            first = capture("first", packet["frame"])
            idle = ins.rpc("wait", {"idle": True, "timeout": TIMEOUT}, timeout=TIMEOUT + 5)
            stable = capture("idle", idle["frame"])
            samples.append({"first": first, "idle": stable, "index": index})
            if args.resize and n == 0:
                resize = event(ins, type="resize", dw=240, dh=0)
                size = (size[0] + 240, size[1])
                idle = ins.rpc("wait", {"frame": resize["frame"], "idle": True, "timeout": TIMEOUT}, timeout=TIMEOUT + 5)
                # Verify target navigation under the new layout without closing Find.
                jump = event(ins, type="key", name="F3", shift=True)
                expected = (index - 1) % len(rows)
                samples.append({"resize": proof(ins, folder, "resized", index=expected, expected_row=rows[expected],
                                               query=query, size=size, at_least=max(idle["frame"], jump["frame"]),
                                               expect_count=len(rows))})
                if len(rows) > 1:
                    # Restore index 0 so the fixed forward/backward sequence above remains exact.
                    jump = event(ins, type="key", name="F3")
                    samples.append({"resize_return": capture("resized-return", jump["frame"])})
        ins.rpc("quit", {"confirm": True}, timeout=12)
        assert ins.proc.wait(timeout=14) == 0
    trace = (folder / "stderr.log").read_text(errors="replace")
    assert 'Using "llvmpipe' in trace and "libvulkan_lvp.so" in trace, "software Vulkan must be proven"
    assert not any(m in trace for m in ("CpuPainter", "no GPU adapter", "GPU unavailable")), trace[-3000:]
    assert sha == digest(material), "application changed original synthetic source"
    record(folder / "result.json", {"sha256": sha, "style": style, "scenario": case,
                                    "zoom": args.zoom, "samples": samples})
    return samples


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("output", type=lambda s: Path(s).resolve())
    p.add_argument("--binary", type=lambda s: Path(s).resolve())
    p.add_argument("--icd", type=lambda s: Path(s).resolve())
    p.add_argument("--sha", help="expected exact binary SHA-256")
    p.add_argument("--commit", help="Git revision/tree identifying the binary")
    p.add_argument("--scenario", choices=("historical", "multi", "both"), default="both")
    p.add_argument("--style", choices=("nomder", "github", "both"), default="both")
    p.add_argument("--expect", choices=("pass", "observe"), default="pass")
    p.add_argument("--zoom", type=int, choices=(100, 150), default=100)
    p.add_argument("--resize", action="store_true")
    p.add_argument("--fixture-only", action="store_true")
    a = p.parse_args()
    a.output.mkdir(mode=0o700, parents=True, exist_ok=False)
    cases = ("historical", "multi") if a.scenario == "both" else (a.scenario,)
    fixtures = {case: make_fixture(a.output / case, case) for case in cases}
    if a.fixture_only:
        return
    assert a.binary and a.icd and a.icd.is_file() and a.commit and a.sha == digest(a.binary)
    record(a.output / "build.json", {"commit_or_tree": a.commit, "binary_sha256": a.sha,
                                     "mode": "functional; software Vulkan"})
    os.environ.update(VK_DRIVER_FILES=str(a.icd), VK_ICD_FILENAMES=str(a.icd), VK_LOADER_DEBUG="driver",
                      LP_NUM_THREADS="2", RUNE_GPU_BACKEND="vulkan", WGPU_BACKEND="vulkan", RUNE_CPU_FIRST="off")
    styles = ("nomder", "github") if a.style == "both" else (a.style,)
    samples = [replay(a, case, style, *fixtures[case]) for case in cases for style in styles]
    accepted = all(all(result for name, result in point.items() if name != "index")
                   for group in samples for point in group)
    print(json.dumps({"accepted": accepted, "samples": samples}, ensure_ascii=False))
    if a.expect == "pass" and not accepted:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
