#!/usr/bin/env python3
"""#227: change the running Rune host appearance; check actual Preview/Split pixels and logs."""
import argparse
from collections import Counter
import hashlib
import json
import math
from pathlib import Path
import runpy
import time

from PIL import Image

H = runpy.run_path(str(Path(__file__).with_name("verify-format-toolbar.py")))
DOC = b"\xef\xbb\xbf" + (
    "# System theme probe\r\n\r\n**中文**\r\n\r\n`inlineCode`\r\n\r\n"
    "```rust\r\nlet x = 1;\r\n```\r\n\r\n| Entry | Value |\r\n|---|---|\r\n| x | y |\r\n"
).encode()
# Independent on-screen oracles (chrome, GitHub canvas) for each exercised variant.
COLORS = {
    "neutral": [
        ((247, 247, 247), (255, 255, 255)), ((42, 43, 45), (13, 17, 23)),
        ((241, 242, 244), (253, 253, 255)), ((30, 31, 33), (19, 20, 21)),
    ],
    "warm": [
        ((248, 241, 232), (255, 249, 241)), ((46, 41, 34), (34, 29, 23)),
        ((246, 241, 234), (255, 253, 250)), ((34, 31, 26), (22, 19, 16)),
    ],
    "matcha": [((237, 245, 237), (245, 253, 245))],
    "tide": [None, None, None, ((26, 32, 35), (16, 21, 23))],
}
HOST_STEPS = [
    ("light", False), ("dark", False), ("dark", True), ("dark", True),
    ("light", True), ("light", False),
]


def paints(path, expected):
    with Image.open(path) as im:
        im = im.convert("RGB")
        w, h = im.size
        boxes = [(w // 3, 5, 2 * w // 3, 25), (w - 200, h - 160, w - 30, h - 50)]
        found = []
        for box, color in zip(boxes, expected):
            patch = im.crop(box)
            actual, n = Counter(patch.getdata()).most_common(1)[0]
            assert actual == color and n >= .9 * patch.width * patch.height, (path, color, actual, n)
            found.append(actual)
        return found


def luminance(rgb):
    srgb = [c / 255 for c in rgb]
    return sum(w * (c / 12.92 if c <= .04045 else ((c + .055) / 1.055) ** 2.4)
               for w, c in zip((.2126, .7152, .0722), srgb))


def glyph_checks(path, elements):
    """Measure actual ink against the dominant local background, not theoretical token pairs."""
    checks = {
        "heading": (lambda n: (n.get("key") or "").startswith("heading-"), 4.5),
        "inline": (lambda n: (n.get("key") or "").startswith("scroll-block-") and
                   "inlineCode" in (n.get("text") or ""), 4.5),
        "syntax": (lambda n: n.get("text") == "let x = 1;", 4.5),
        "table_header": (lambda n: n.get("text") == "Entry", 4.5),
        "mode_icon": (lambda n: n.get("key") == "mode-preview", 3.0),
    }
    result = {}
    with Image.open(path) as im:
        im = im.convert("RGB")
        for role, (match, minimum) in checks.items():
            x, y, w, h = next(n["rect"] for n in elements if match(n))
            # Stay inside the glyph run: exclude heading rules and code/card borders
            # so those cannot masquerade as contrasting foreground pixels.
            left = 5 if role == "inline" else 1
            box = (math.ceil(x + left), math.ceil(y + 2), math.floor(x + min(60, w-1)),
                   math.floor(y + min(24, h-1)))
            colors = Counter(im.crop(box).getdata())
            bg = colors.most_common(1)[0][0]
            base = luminance(bg)
            ink = []
            for c, count in colors.items():
                v = luminance(c)
                ratio = (max(base, v) + .05) / (min(base, v) + .05)
                if ratio >= minimum:
                    ink.extend([ratio] * count)
            assert len(ink) >= 3, (path, role, bg, "no visible high-contrast glyphs")
            result[role] = {"local_bg": bg, "contrast_pixels": len(ink), "max_ratio": round(max(ink), 2)}
    return result


def recorded(profile):
    events = (profile / "logs" / "nomder-app.log").read_text(encoding="utf-8").splitlines()
    return [e["fields"] for line in events if line and (e := json.loads(line))["event"] == "theme_system_change"]


def run_profile(binary, out, palette, app, contrast, corrupt=False):
    new = out / ("corrupt" if corrupt else f"{palette}-{app}-{contrast}")
    new.mkdir()
    profile = new / "profile"
    profile.mkdir(mode=0o700)
    prefs = profile / "theme-v1"
    data = b"invalid preference header\n" if corrupt else (
        f"nomder-theme-v1\ntheme={palette}\nappearance={app}\ncontrast={contrast}\n".encode()
    )
    prefs.write_bytes(data)
    (profile / "preview-style-v1").write_text("nomder-preview-v1 github\n", encoding="ascii")
    doc = new / "fixture.md"
    doc.write_bytes(DOC)
    rows = []
    with H["Inspector"](binary, new / "host", [doc], state=profile, watching=False,
                        size=(1120, 800), scale=1, theme="light", duration=300) as ui:
        ui.rpc("hello", timeout=45)
        ui.wait("System theme probe", seconds=20)
        tab = next(n for n in ui.tree() if n.get("role") == "tab" and n.get("label") == doc.name)["key"]
        last = (app == "dark", contrast == "high")
        first = len(recorded(profile))
        changes = []
        for mode in ("preview", "split"):
            ui.tap(f"mode-{mode}")
            H["until"](lambda: H["node"](ui, "scroll-" + tab.removeprefix("select-")), "lost active preview")
            if mode == "split":
                H["until"](lambda: H["node"](ui, "input"), "split editor missing")
            for step, (scheme, increase) in enumerate(HOST_STEPS):
                patch = {"scheme": scheme, "increaseContrast": increase}
                ui.rpc("window.appearance", patch, timeout=25)
                current = (scheme == "dark" if app == "system" else app == "dark",
                           increase if contrast == "system" else contrast == "high")
                if current != last:
                    changes.append(current)
                last = current
                shot = new / f"{mode}-{step}.png"
                H["screenshot"](ui, shot)
                colors = paints(shot, COLORS[palette][int(last[0]) + 2 * int(last[1])])
                elements = ui.tree()
                ink = glyph_checks(shot, elements)
                assert any(n.get("key") == tab for n in elements) and doc.read_bytes() == DOC and prefs.read_bytes() == data
                rows.append({"ink": ink, "mode": mode, "step": step, "host": patch, "effective": current,
                             "chrome_canvas": colors, "png_sha256": H["sha"](shot),
                             "observed_ns": time.time_ns()})
        # Local log events are async. Wait only for transitions that really occurred;
        # duplicates (including repaint/no-op/pinned OS signals) are regressions.
        if changes:
            H["until"](lambda: len(recorded(profile)) >= first + len(changes), "transition log missing")
        events = recorded(profile)[first:]
        assert [(v["dark"], v["high_contrast"]) for v in events] == changes, (events, changes)
        for value in events:
            assert set(value) == {"theme", "appearance", "contrast", "dark", "high_contrast", "generation"}
            assert (value["theme"], value["appearance"], value["contrast"]) == (palette, app, contrast)
    return {"profile": new.name, "frames": rows, "events": events, "document_unchanged": True}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("new_output", type=Path)
    args = parser.parse_args()
    binary, out = args.binary.resolve(strict=True), args.new_output.resolve()
    out.mkdir(parents=True)
    profiles = [("neutral", "system", "system"), ("warm", "system", "system"),
                ("matcha", "light", "standard"), ("tide", "dark", "high"),
                ("neutral", "system", "system", True)]
    results = [run_profile(binary, out, *c) for c in profiles]
    report = {"binary_sha256": H["sha"](binary), "fixture_sha256": hashlib.sha256(DOC).hexdigest(),
              "results": results}
    (out / "result.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(f"{sum(len(r['frames']) for r in results)} rendered frames across {len(results)} profiles passed")


if __name__ == "__main__":
    main()
