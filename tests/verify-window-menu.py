#!/usr/bin/env python3
"""Real-window More / Recent and guarded Exit acceptance (#131, #218).

Use a clean tooling binary and a new output directory. The inspector controls
synthetic documents only. Rust tests cover deliberately stale callbacks.
"""
import argparse
import json
import os
import platform
import runpy
from datetime import datetime, timezone
from pathlib import Path

c = runpy.run_path(str(Path(__file__).with_name("verify-history-compare.py")))
Inspector = c["inspector"].Inspector
wait, node, tap, key = (c[k] for k in ("wait", "node", "tap", "key"))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--commit", required=True)
    args = parser.parse_args()
    binary, out = args.binary.resolve(), args.out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    os.environ["NOMDER_TEST_WINDOW"] = "1"
    doc = out / "PRIVATE131_Menu.md"
    original = b"\xef\xbb\xbfNeedle PRIVATE131_Initial\r\n"
    doc.write_bytes(original)
    state = out / "profile"
    state.mkdir()
    evidence = dict(commit=args.commit, binary_sha256=c["hashfile"](binary),
                    platform=platform.platform(), steps=[])

    def record(step):
        evidence["steps"].append([datetime.now(timezone.utc).isoformat(), step])
        (out / "trace.json").write_text(json.dumps(evidence, indent=2), "utf-8")
        print(step, flush=True)

    def logs():
        rows = []
        for file in sorted((state / "logs").glob("nomder-app*.log")):
            raw = file.read_text("utf-8")
            assert "PRIVATE131_" not in raw and str(out) not in raw
            assert file.stat().st_size <= 512 * 1024 + 4096
            rows.extend(json.loads(line) for line in raw.splitlines() if line)
        return rows

    with Inspector(binary, out / "host", [doc], state=state, autosave=False,
                   watching=False, size=(1720, 1020)) as ui:
        ui.rpc("hello", timeout=45)
        wait(lambda: any(n.get("role") == "tab" and n.get("label") == doc.name
                         for n in ui.tree()), "active document did not mount")
        version = next(row["fields"]["build_version"] for row in logs()
                       if row["event"] == "startup")
        assert len(args.commit) == 40 and version.endswith("+dev." + args.commit[:7]), version
        evidence["build_version"] = version
        record("Mounted clean build on synthetic document")

        def present(k):
            return wait(lambda: node(ui, k), "missing " + k)

        def absent(k):
            wait(lambda: not node(ui, k), "still visible: " + k)

        tap(ui, "more")
        present("exit")
        _, tree = c["paint"](ui, out, "more")
        rows = [n for n in tree if n.get("key") == "exit"]
        assert len(rows) == 1 and rows[0]["label"] == "Exit"
        assert [n.get("text") for n in tree if n["path"].startswith(rows[0]["path"] + "/")
                and n.get("role") == "text" and n["opacity"] > 0] == ["Exit"]
        tap(ui, "show-recent")
        assert present("recent-item-0")["focused"]
        absent("exit")
        key(ui, "Escape")
        absent("recent-item-0")
        assert present("more")["focused"]
        record("One visible Exit, More to Recent, Escape returns focus to More")

        key(ui, "e", cmd=True, ctrl=True)
        present("recent-item-0")
        key(ui, "e", cmd=True, ctrl=True)
        absent("recent-item-0")
        tap(ui, "more")
        present("exit")
        tap(ui, "mode-editor")
        absent("exit")
        absent("input")
        record("Ctrl+E toggles Recent. One outside press dismisses without editing")

        tap(ui, "more")
        if os.name == "nt":
            tab = next(n["key"] for n in ui.tree()
                       if n.get("role") == "tab" and n.get("label") == doc.name)
            ui.rpc("input", {"events": [dict(t=0, type="tap", button="secondary", key=tab)]})
            present("tab-close")
            absent("exit")
            key(ui, "Escape")
            absent("tab-close")
            record("One Windows secondary press retargets from More to the tab context menu")
            tap(ui, "more")
        tap(ui, "show-find")
        c["replace"](ui, "find", "Needle")
        wait(lambda: (node(ui, "find") or {}).get("text") == "Needle", "query not ready")
        tap(ui, "more")
        present("exit")
        key(ui, "Escape")
        absent("exit")
        assert present("find")["text"] == "Needle"
        tap(ui, "close-find")
        record("Escape preserves Find and its query")

        tap(ui, "mode-editor")
        dirty = "PRIVATE131_Unsaved 漢字"
        c["replace"](ui, "input", dirty)
        wait(lambda: (node(ui, "input") or {}).get("text") == dirty, "edit not applied")
        tap(ui, "more")
        tap(ui, "exit")
        present("keep-editing")
        c["paint"](ui, out, "guard")
        tap(ui, "keep-editing")
        absent("pending-close")
        assert present("input")["text"] == dirty and doc.read_bytes() == original
        record("Unsaved exit deferred, Keep editing preserves draft and original bytes")
        key(ui, "s", cmd=True, ctrl=True)
        wait(lambda: doc.read_bytes() == b"\xef\xbb\xbf" + dirty.encode(), "draft not saved exactly")
        tap(ui, "more")
        present("exit")
        try:
            ui.tap("exit")
        except AssertionError as exc:
            # Rune may acknowledge this final tap with its specific exit response.
            detail = exc.args[0]
            if not (isinstance(detail, tuple) and len(detail) >= 3
                    and isinstance(detail[2], dict) and detail[2].get("code") == -32005
                    and "application exited" in detail[2].get("message", "")):
                raise
        except (RuntimeError, BrokenPipeError):
            # The successful exit can close stdio before the reply.
            pass
        assert ui.proc.wait(timeout=15) == 0
        record("Explicit save preserves BOM, clean Exit terminates with code 0")

    rows = logs()
    exits = [r for r in rows if r["target"] == "window_exit"]
    assert [r["event"] for r in exits] == ["deferred", "cancelled", "quit_requested"], exits
    assert exits[0]["fields"]["reason"] == "unsaved"
    menus = [r for r in rows if r["target"] == "window_menu"]
    assert 0 < len(menus) < 48
    current, seen = None, set()
    for row in menus:
        fields = row["fields"]
        assert set(fields) == {"opening", "menu", "reason"}
        token = (fields["opening"], fields["menu"])
        if row["event"] == "opened":
            assert current is None and token[0] not in seen
            seen.add(token[0])
            current = token
        else:
            assert row["event"] == "closed" and current == token, row
            current = None
    assert current is None and {"more", "recent"} == {r["fields"]["menu"] for r in menus}
    evidence["events"] = menus + exits
    record("Balanced menu openings, refusal/cancel and quit request, privacy and volume checks")


if __name__ == "__main__":
    main()
