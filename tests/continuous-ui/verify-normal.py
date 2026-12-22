#!/usr/bin/env python3
"""Exercise opt-in and default behavior in the ordinary Nomder binary, with no harness adapter."""
import argparse
import os
from pathlib import Path
import shutil
from unittest.mock import patch

from control import Control
from fixtures import digest, one
from replay import App, ensure_page_two, first_page, tap


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--icd", required=True, type=Path)
    parser.add_argument("--ocr", default="tesseract")
    parser.add_argument("new_output", type=Path)
    args = parser.parse_args()
    if not shutil.which(args.ocr):
        parser.error("local Tesseract with an English model is required")
    root = args.new_output.resolve()
    root.mkdir(mode=0o700, parents=True)
    path = root / "normal-compatible.md"
    manifest = one(path, "ALPHA", True)
    for enabled in (False, True):
        case = root / ("opt-in" if enabled else "default")
        case.mkdir(mode=0o700)
        # An example binary would consume this arm and hold progress. The ordinary
        # binary must not consume it, even when explicitly opted into the preview.
        ctl = Control(case / "control", ["publish-plan", "publish-anchor"])
        setting = {"NOMDER_CONTINUOUS_PREVIEW": "1" if enabled else "0"}
        with patch.dict(os.environ, setting):
            app = App(args.binary.resolve(), path, case, ctl, args.icd.resolve(), args.ocr)
        with app:
            first_page(app, manifest)
            ensure_page_two(app, manifest)
            if enabled:
                app.expect("continuous-open")
                app.send(tap("continuous-open"))
                app.expect("continuous-view")
                app.pixels("ordinary-binary-continuous", manifest["markers"]["FENCE"])
                app.send(tap("continuous-close"))
                app.expect("page-jump", lambda el: el.get("text") == "2")
                assert app.element("continuous-view") is None
                app.pixels("returned-to-paged", manifest["markers"]["FENCE"])
            else:
                assert app.element("continuous-status") is None
                assert app.element("continuous-open") is None
                assert app.element("continuous-view") is None
            app.verify_no_fallback()
        assert sorted(p.name for p in ctl.path.iterdir()) == ["arm.json"]
        assert digest(path) == manifest["sha256"]
        print(f"PASS ordinary binary {case.name}: expected viewport, ignored test controls, unchanged source", flush=True)


if __name__ == "__main__":
    main()
