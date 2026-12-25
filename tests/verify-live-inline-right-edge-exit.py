#!/usr/bin/env python3
"""Real-window check: Space at the right edge of a concealed inline span exits it."""
from __future__ import annotations
import argparse, json, runpy, sys
from pathlib import Path

BOM = b"\xef\xbb\xbf"
HERE = Path(__file__).resolve().parent

def prep():
    mod = runpy.run_path(str(HERE / "verify-live-boundaries.py"))
    mod["bind"](HERE)
    g = mod["bind"].__globals__
    g["HELPER_DIR"] = HERE
    return g

def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--binary", required=True, type=Path)
    ap.add_argument("--out", required=True, type=Path)
    ap.add_argument("--screenshot", required=True, type=Path)
    args = ap.parse_args()
    H = prep()
    Inspector = H["H"]["Inspector"]
    key, idle, mode = H["key"], H["idle"], H["mode"]
    until, screenshot, display = H["until"], H["screenshot"], H["display"]
    offset, pointer, exact, save = H["offset"], H["pointer"], H["exact"], H["save"]
    out = args.out
    out.mkdir(parents=True, exist_ok=True)
    results = []

    def type_text(ui, text):
        for ch in text:
            ui.rpc("input", {"event": {"type": "type", "text": ch}})
            idle(ui)

    def pending(ui):
        return any((n.get("key") or "") in ("live-copy-pending", "live-cell-copy-pending") for n in ui.tree())

    cases = [
        ("bold", "**天不错吧天气**\n", "天不错吧天气", "**天不错吧天气** ", "天不错吧天气 "),
        ("bold-underscore", "__天不错吧天气__\n", "天不错吧天气", "__天不错吧天气__ ", "天不错吧天气 "),
        ("italic", "*斜体文字*\n", "斜体文字", "*斜体文字* ", "斜体文字 "),
        ("strike", "~~删除文字~~\n", "删除文字", "~~删除文字~~ ", "删除文字 "),
        ("inline-code", "`code`\n", "code", "`code` ", "code "),
        ("link", "[text](https://example.com)\n", "text", "[text](https://example.com) ", "text "),
        ("nested-bold-link", "**[link](url)**\n", "link", "**[link](url)** ", "link "),
        ("nested-link-bold", "[**b**](url)\n", "b", "[**b**](url) ", "b "),
        ("bold-then-text", "**天不错吧天气** tail\n", "天不错吧天气", "**天不错吧天气**  tail", "天不错吧天气  tail"),
    ]
    for name, raw, shown_word, exited, shown_after in cases:
        run = out / name
        run.mkdir(parents=True, exist_ok=True)
        doc = run / "Doc.md"
        doc.write_bytes(BOM + raw.encode())
        with Inspector(args.binary.resolve(), run / "host", [doc], watching=True, autosave=False,
                       size=(1120, 860), scale=1, theme="light", duration=240) as ui:
            ui.rpc("hello", timeout=45)
            mode(ui, "live", None)
            # Real pointer click at the visible right edge of the span.
            pointer(ui, offset(ui, shown_word, inside=len(shown_word)))
            idle(ui)
            type_text(ui, " ")
            assert not pending(ui), f"{name}: pending recovery shown"
            want = "**天不错吧天气**  tail\n" if name == "bold-then-text" else exited + "\n"
            save(ui, doc, want)
            exact(doc, want)
            type_text(ui, "xy")
            assert not pending(ui), f"{name}: pending after xy"
            want_xy = "**天不错吧天气** xy tail\n" if name == "bold-then-text" else exited + "xy\n"
            save(ui, doc, want_xy)
            exact(doc, want_xy)
            display(ui, shown_after.replace("  tail", " xy tail") + "\n" if name == "bold-then-text" else shown_after + "xy\n")
            if name == "bold":
                screenshot(ui, args.screenshot)
            key(ui, "z", cmd=True); idle(ui)
            key(ui, "z", cmd=True); idle(ui)
            key(ui, "s", cmd=True); idle(ui)
            until(lambda: doc.read_bytes() == BOM + want.encode(), f"{name}: undo xy")
            key(ui, "z", cmd=True); idle(ui)
            key(ui, "s", cmd=True); idle(ui)
            until(lambda: doc.read_bytes() == BOM + raw.encode(), f"{name}: one undo restores Space")
            results.append({"case": name, "ok": True, "after_space": want, "after_xy": want_xy})
            print("PASS", name, repr(want_xy), flush=True)

    (out / "results.json").write_text(json.dumps({"results": results}, indent=2, ensure_ascii=False) + "\n")
    print(json.dumps({"ok": True, "count": len(results)}))
    return 0

if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except Exception as e:
        print(f"FAIL: {e}", file=sys.stderr)
        raise
