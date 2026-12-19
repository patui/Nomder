#!/usr/bin/env python3
"""Native X11 regression on a dedicated display at least 1280x900; run without a WM (Xvfb)."""
import ctypes as c
import os
import pathlib
import re
import subprocess
import sys
import tempfile
import time

root = pathlib.Path(__file__).resolve().parents[1]
app = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else root / "target/debug/nomder").resolve()
x11 = c.CDLL("libX11.so.6")
D, W, I = c.c_void_p, c.c_ulong, c.c_int


def xfunc(name, returns, *args):
    f = getattr(x11, name)
    f.restype, f.argtypes = returns, list(args)
    return f


open_display = xfunc("XOpenDisplay", D, c.c_char_p)
move_resize = xfunc("XMoveResizeWindow", I, D, W, I, I, c.c_uint, c.c_uint)
flush = xfunc("XFlush", I, D)
intern = xfunc("XInternAtom", W, D, c.c_char_p, I)
send_event = xfunc("XSendEvent", I, D, W, I, c.c_long, c.c_void_p)


class ClientMessage(c.Structure):
    _fields_ = [
        ("type", I), ("serial", W), ("send_event", I), ("display", D), ("window", W),
        ("message_type", W), ("format", I), ("data", c.c_long * 5),
    ]


def eventually(query, ready):
    for _ in range(150):
        result = query()
        if ready(result):
            return result
        time.sleep(.1)
    raise AssertionError(f"Timed out waiting for X11 geometry; last value was {result!r}")


def window():
    listing = subprocess.check_output(["xwininfo", "-root", "-tree"], text=True)
    m = re.search(r'(0x[0-9a-f]+) "Nomder(?:[^"]*)":.*? (\d+)x(\d+)\+?-?\d+\+?-?\d+\s+([+-]\d+)([+-]\d+)', listing)
    if m:
        wid, w, h, x, y = m.groups()
        return int(wid, 16), (int(x), int(y), int(w), int(h))


def close_window(display, wid):
    # XEvent has room for 24 longs, while XClientMessageEvent uses a subset.
    event = (c.c_long * 24)()
    msg = ClientMessage.from_buffer(event)
    msg.type, msg.display, msg.window, msg.format = 33, display, wid, 32
    msg.message_type = intern(display, b"WM_PROTOCOLS", 0)
    msg.data[0] = intern(display, b"WM_DELETE_WINDOW", 0)
    assert send_event(display, wid, 0, 0, c.byref(event))
    flush(display)


display = open_display(None)
assert display, "Run inside an accessible Xvfb screen"
with tempfile.TemporaryDirectory(prefix="nomder-window-") as temp:
    state = pathlib.Path(temp) / "state"
    state_file = state / "window-geometry-v1"
    env = dict(os.environ, NOMDER_STATE_DIR=str(state), NOMDER_REMOTE_IMAGES="0", RUNE_CPU_FIRST="only")
    target = (160, 125, 850, 635)

    def run(callback):
        with subprocess.Popen([str(app)], cwd=root, env=env) as proc:
            try:
                wid, bounds = eventually(window, lambda current: current is not None)
                callback(wid, bounds)
                close_window(display, wid)
                assert proc.wait(timeout=10) == 0
            finally:
                if proc.poll() is None:
                    proc.kill()

    def adjust(wid, _initial):
        eventually(state_file.exists, bool)
        move_resize(display, wid, *target)
        flush(display)
        eventually(window, lambda current: current and current[1] == target)

    run(adjust)
    assert state_file.read_text().split()[1:5] == [str(i) for i in target], state_file.read_text()

    def check_restored(wid, _initial):
        eventually(window, lambda current: current and current[1] == target)

    run(check_restored)
    state_file.write_text("nomder-window-v1 -2500 -1600 850 635 1 0\n")

    def check_missing_monitor(wid, _initial):
        eventually(window, lambda current: current and current[1][0] >= 0
                   and current[1][1] >= 0 and current[1][2:] == target[2:])

    run(check_missing_monitor)
    state_file.write_text("broken geometry\n")
    run(lambda wid, _: eventually(window, lambda current: current and current[1][2:] == (1100, 780)))

print("PASS: native move + resize persisted on exit, restored on restart, offscreen monitor recovered, corrupt file ignored")
