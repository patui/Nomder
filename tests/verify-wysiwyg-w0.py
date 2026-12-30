#!/usr/bin/env python3
"""Historical W0 prototype only: requires its experiment build and W0-specific nodes.
Do not register as a current production regression gate; use verify-live-edit.py instead."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import runpy
import time

helpers = runpy.run_path(str(Path(__file__).with_name("verify-format-toolbar.py")))
Inspector, node, key, until, screenshot = [
    helpers[n] for n in ("Inspector", "node", "key", "until", "screenshot")
]

def state(ui):
    # All telemetry must describe the same real committed frame.
    nodes = {n.get("key"): n for n in ui.tree() if n.get("opacity", 1) > .5}
    caret = nodes["w0-caret"]
    anchor, focus, rev = map(int, caret["text"].split(":"))
    source = nodes["w0-raw"].get("text") or ""
    for offset in (anchor, focus):
        assert 0 <= offset <= len(source.encode())
        source.encode()[:offset].decode()  # no offset inside a UTF-8 sequence
    return dict(raw=source, anchor=anchor, focus=focus, revision=rev,
                display=nodes["w0-display"].get("text") or "", status=nodes["w0-status"]["text"])

def observe(ui, **expected):
    found = {}
    def check():
        found.update(state(ui))
        return found.copy() if all(found[k] == v for k, v in expected.items()) else None
    try:
        return until(check, "native view did not reach expected state", seconds=6)
    except AssertionError as ex:
        raise AssertionError((expected, found)) from ex

def event(ui, **kwargs):
    return ui.rpc("input", {"events": [dict(t=0, **kwargs)]}, timeout=30)

def tap(ui, xy):
    # Independent single clicks, not a word/line selection from a double click.
    time.sleep(.52)
    event(ui, type="tap", x=xy[0], y=xy[1])

def pointer_baseline(ui):
    """Measure actual native hit coordinates on *visible* unformatted text, no assumed font width."""
    x, y, w, h = node(ui, "input")["rect"]
    points = {}
    for dx in range(1, min(int(w), 135), 4):
        xy = (x + dx, y + min(10, h / 2))
        tap(ui, xy)
        s = state(ui)
        if s["anchor"] == s["focus"] and s["focus"] in (1, 3, 5):
            points.setdefault(s["focus"], xy)
        if len(points) == 3:
            return points
    raise AssertionError(("native hit targets missing", points, (x, y, w, h)))

def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--binary", type=Path, required=True)
    p.add_argument("--out", type=Path, required=True)
    args = p.parse_args()
    binary = args.binary.resolve()
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    result = {"binary_sha256": hashlib.sha256(binary.read_bytes()).hexdigest(), "cases": {}}
    fixtures = [
        ("pointer-reference", "abcdef", "abcdef"),
        ("pointer-projection", "ab**cd**ef", "abcdef"),
        ("cjk-inline", "**中文** and `code`", "中文 and code"),
        ("nested", "**outer *inner*** and text", "outer inner and text"),
        ("crlf", "# Title\r\n\r\n**中文**", "Title\r\n\r\n中文"),
        ("strike-emphasis", "~~first~~ and _next_", "first and next"),
        ("escaped", r"\*literal*", None),
        ("entity", "a &amp; b", None),
        ("bom", "\ufeff# Heading", None),
        ("fenced", "```rust\nfn f() {}\n```", None),
        ("link", "[label](../doc.md)", None),
    ]
    reference_points = {}
    for name, raw, visible in fixtures:
        os.environ["NOMDER_W0_SOURCE"] = raw
        with Inspector(binary, out / name, [], watching=False, autosave=False,
                       size=(840, 600), scale=1, duration=180) as ui:
            ui.rpc("hello", timeout=45)
            ui.rpc("wait", {"idle": True, "timeout": 12}, timeout=17)
            rendered = raw if visible is None else visible
            status = "Raw fallback" if visible is None else "Projection"
            s = observe(ui, raw=raw, display=rendered, status=status)
            rev = s["revision"]
            observations = {"initial": s}
            rect = node(ui, "input")["rect"]
            projection_hash = screenshot(ui, out / (name + "-projection.png"), rect=rect)
            ui.tap("w0-toggle")
            observe(ui, raw=raw, display=raw, status="Raw fallback", revision=rev)
            raw_hash = screenshot(ui, out / (name + "-raw.png"), rect=rect)
            ui.tap("w0-toggle")
            observe(ui, raw=raw, display=rendered, status=status, revision=rev)
            if rendered != raw:
                assert raw_hash != projection_hash, "hidden delimiters did not affect real editor pixels"
            observations.update(projection_pixels=projection_hash, source_pixels=raw_hash)
            if name == "pointer-reference":
                reference_points = pointer_baseline(ui)
                observations["coordinates"] = reference_points
            if name == "pointer-projection":
                # The same three pointer positions that hit plaintext bytes 1/3/5
                # must now hit source bytes 1/5/9, not hidden '**' markers.
                for display, model in ((1, 1), (3, 5), (5, 9)):
                    tap(ui, reference_points[display])
                    observe(ui, raw=raw, anchor=model, focus=model)
                # Both directions preserve the same exact source range.
                tap(ui, reference_points[3])
                key(ui, "Left", shift=True)
                observe(ui, anchor=5, focus=4)
                event(ui, type="paste", text="文")
                observe(ui, raw="ab**文d**ef", display="ab文def")
                key(ui, "z", cmd=True)
                observe(ui, raw=raw, display=rendered)
                tap(ui, reference_points[1]); key(ui, "Right", shift=True)
                # Crossing a collapsed boundary may map to the leading or trailing
                # edge; check both the direction and exact raw/rendered result
                # rather than trusting a collapsed display offset alone.
                st = state(ui)
                assert st["anchor"] == 1 and st["focus"] in (2, 4), st
                observations["forward_at_boundary"] = st
            if name == "cjk-inline":
                ui.tap("input")
                key(ui, "Home", cmd=True)
                # Directional caret motion must not enter a concealed marker or
                # UTF-8 byte interior. Starting edge may be logical 0 or 2.
                home = state(ui)
                assert home["anchor"] == home["focus"] and home["focus"] in (0, 2), home
                for _ in range(2):
                    key(ui, "Right")
                    st = state(ui)
                    assert st["focus"] in (2, 5), st
                    if st["focus"] == 5:
                        break
                observe(ui, anchor=5, focus=5)
                event(ui, type="ime", preedit="好", cursor=[3, 3])
                observe(ui, raw=raw, display="中好文 and code", revision=rev)
                event(ui, type="ime", preedit="")
                observe(ui, raw=raw, display=rendered, revision=rev)
                event(ui, type="ime", preedit="好", cursor=[3, 3])
                event(ui, type="ime", commit="好")
                observe(ui, raw="**中好文** and `code`", display="中好文 and code")
                key(ui, "z", cmd=True)
                observe(ui, raw=raw, display=rendered)
                key(ui, "z", cmd=True, shift=True)
                observe(ui, raw="**中好文** and `code`", display="中好文 and code")
                key(ui, "z", cmd=True)
                observe(ui, raw=raw, display=rendered)
            result["cases"][name] = observations
            (out / "partial.json").write_text(json.dumps(result, ensure_ascii=False, indent=2))
    (out / "result.json").write_text(json.dumps(result, ensure_ascii=False, indent=2))
    print(json.dumps({"cases": len(result["cases"]), "product_ready": False}))

if __name__ == "__main__":
    main()
