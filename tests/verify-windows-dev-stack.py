#!/usr/bin/env python3
"""Windows ARM64 startup, editing and shutdown smoke test for #194.

Pass a fresh --out for each run. Only message the child window. The default
checks startup and close, --source adds a plain Win32 edit with autosave,
and --tooling exercises the original inspector launch and manual save.
"""
import argparse
import ctypes as ct
from ctypes import wintypes as wt
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import platform
import runpy
import struct
import subprocess
import time


def stack(binary):
    with binary.open("rb") as f:
        f.seek(60)
        f.seek(struct.unpack("<I", f.read(4))[0])
        pe = f.read(112)
    assert pe[:6] == b"PE\x00\x00\x64\xaa" and pe[24:26] == b"\x0b\x02"
    return struct.unpack_from("<QQ", pe, 24 + 72)


def wait_for(proc, read):
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline and proc.poll() is None:
        if value := read():
            return value
        time.sleep(.1)
    raise AssertionError(("window or save timeout", proc.poll()))


def visible_window(pid):
    found = []

    @ct.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
    def visit(handle, _):
        owner = wt.DWORD()
        ct.windll.user32.GetWindowThreadProcessId(wt.HWND(handle), ct.byref(owner))
        rect = wt.RECT()
        if owner.value == pid and ct.windll.user32.IsWindowVisible(wt.HWND(handle)):
            ct.windll.user32.GetClientRect(wt.HWND(handle), ct.byref(rect))
            if rect.right >= 400 and rect.bottom >= 300:
                found.append((handle, rect.right, rect.bottom))
        return True

    ct.windll.user32.EnumWindows(visit, 0)
    return found[0] if found else None


def main():
    if not __debug__:
        raise RuntimeError("Run without -O to enable acceptance checks")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--commit", required=True)
    parser.add_argument("--reserve", type=int, required=True)
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--source", action="store_true")
    modes.add_argument("--tooling", action="store_true")
    args = parser.parse_args()
    assert os.name == "nt" and len(args.commit) == 40
    ct.windll.user32.SetProcessDPIAware()
    binary, out = args.binary.resolve(), args.out.resolve()
    out.mkdir(parents=True)
    profile = out / "profile"
    profile.mkdir()
    doc = out / "PRIVATE194_document.md"
    original = b"Sample"
    doc.write_bytes(original)
    reserve, commit = stack(binary)
    trace = dict(platform=platform.platform(), revision=args.commit, stack_reserve=reserve,
                 stack_commit=commit, sha256=hashlib.sha256(binary.read_bytes()).hexdigest(),
                 steps=[])

    def note(step, **fields):
        trace["steps"].append(dict(ts=datetime.now(timezone.utc).isoformat(), step=step, **fields))
        (out / "trace.json").write_text(json.dumps(trace, indent=2), "utf-8")
        print(trace["steps"][-1], flush=True)

    def exercise(proc, ui=None):
        def post(message, key=0, data=0):
            assert proc.poll() is None
            if not ct.windll.user32.PostMessageW(wt.HWND(hwnd), message, key, wt.LPARAM(data)):
                raise ct.WinError()

        try:
            note("launch", pid=proc.pid, tooling=args.tooling, source=args.source)
            if ui:
                ui.rpc("hello", timeout=45)
            hwnd, w, h = wait_for(proc, lambda: visible_window(proc.pid))
            note("visible", width=w, height=h)
            if ui:
                helpers["tap"](ui, "mode-editor")
                helpers["replace"](ui, "input", "PRIVATE194_saved")
                helpers["key"](ui, "s", cmd=True, ctrl=True)
                expected = b"PRIVATE194_saved"
            else:
                time.sleep(2)
                if args.source:
                    # Focus the first line near the top of the source pane.
                    dpi = ct.windll.user32.GetDpiForWindow(wt.HWND(hwnd))
                    point = (w // 2) | (round(136 * dpi / 96) << 16)
                    note("click", dpi=dpi, x=w // 2, y=point >> 16)
                    post(0x200, 0, point)
                    post(0x201, 1, point)
                    time.sleep(.1)
                    post(0x202, 0, point)
                    time.sleep(.3)
                    scan = ct.windll.user32.MapVirtualKeyW(ord("X"), 0) << 16
                    post(0x100, ord("X"), scan | 1)
                    time.sleep(.2)
                    post(0x101, ord("X"), scan | 0xc0000001)
                    expected = original + b"x"
                else:
                    expected = original
            wait_for(proc, lambda: doc.read_bytes() == expected)
            note("verified bytes", changed=expected != original)
            post(0x10)  # WM_CLOSE
            code = proc.wait(timeout=15)
            assert code == 0, code
            assert doc.read_bytes() == expected
        finally:
            try:
                proc.wait(timeout=2)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()
                note("test forced cleanup")
            events = []
            for log in (profile / "logs").glob("nomder-app*.log"):
                raw = log.read_text("utf-8")
                assert "PRIVATE194_" not in raw and str(out) not in raw
                events.extend(json.loads(line) for line in raw.splitlines() if line)
            version = next((r["fields"]["build_version"] for r in events
                            if r["event"] == "startup"), None)
            note("exit", code=hex(proc.returncode & 0xffffffff), build=version,
                 events=[r["event"] for r in events])
        assert version and version.endswith("+dev." + args.commit[:7])
        names = [r["event"] for r in events]
        assert "open_batch" in names and "shutdown" in names
        if args.source or args.tooling:
            assert "save_ok" in names
        assert reserve == args.reserve, reserve

    if args.tooling:
        os.environ["NOMDER_TEST_WINDOW"] = "1"
        helpers = runpy.run_path(str(Path(__file__).with_name("verify-history-compare.py")))
        with helpers["inspector"].Inspector(binary, out / "host", [doc], state=profile,
                                            watching=False, autosave=False, size=(1720, 1020)) as ui:
            exercise(ui.proc, ui)
    else:
        if args.source:
            (profile / "view-modes-v1").write_bytes(
                b"nomder-view-modes-v1 source=1 live=0 split=0 preview=0\n")
        env = dict(os.environ, NOMDER_STATE_DIR=str(profile), NOMDER_AUTO_SAVE="1",
                   NOMDER_REMOTE_IMAGES="0", NOMDER_FILE_WATCH="0")
        with (out / "stderr.log").open("wb") as stderr:
            exercise(subprocess.Popen([binary, doc], cwd=out, env=env, stderr=stderr))


if __name__ == "__main__":
    main()
