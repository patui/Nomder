#!/usr/bin/env python3
"""Real Linux Nomder process: synthetic edits, source bytes and durable recovery."""
import json
import os
from pathlib import Path
import selectors
import struct
import subprocess
import sys
import tempfile
import time

ORIGINAL = b"# ORIGINAL disk copy\n\nSource paragraph.\n"
EXTERNAL = b"# EXTERNAL disk copy\n\nSource paragraph.\n"
LATEST = b"# LATEST external disk copy\n\nDifferent paragraph.\n"
LOCAL_PREFIX = "LOCAL synthetic edits 甲\n"
BANNER = "File changed on disk. Your edits are still here."


def write_disk(path, payload, *, readonly=False):
    with tempfile.NamedTemporaryFile(dir=path.parent, prefix=".other-editor-", delete=False) as f:
        temporary = Path(f.name)
        f.write(payload)
        f.flush()
        os.fsync(f.fileno())
    try:
        if readonly:
            temporary.chmod(0o444)
        os.replace(temporary, path)
    finally:
        temporary.unlink(missing_ok=True)


class ClosedWhileWaiting(RuntimeError):
    """Inspector report for successful window closure before its input reply."""


class Nomder:
    def __init__(self, binary, folder, state, *sources):
        self.reading = bytearray()
        self.seq = 0
        self.log = (folder / f"launch-{time.monotonic_ns()}.log").open("w+b")
        self.state = state
        env = dict(os.environ, NOMDER_STATE_DIR=str(state), NOMDER_REMOTE_IMAGES="0",
                   NOMDER_AUTO_SAVE="1")
        self.proc = subprocess.Popen(
            [str(binary), *map(str, sources), "--inspect-socket", "stdin",
             "--realtime", "--duration", "120", "--size", "580x400"],
            cwd=folder, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            stderr=self.log, bufsize=0,
        )
        self.reader = selectors.DefaultSelector()
        self.reader.register(self.proc.stdout, selectors.EVENT_READ)

    def __enter__(self):
        try:
            self.rpc("hello", timeout=45)
        except BaseException:
            self.__exit__()
            raise
        return self

    def __exit__(self, *_):
        if self.proc.poll() is None:
            self.proc.kill()
        self.proc.wait(timeout=10)
        self.reader.close()
        self.proc.stdin.close()
        self.proc.stdout.close()
        self.log.close()

    def stderr(self):
        self.log.seek(0)
        error = self.log.read().decode(errors="replace")
        self.log.seek(0, 2)
        return error[-8000:]

    def rpc(self, method, params=None, *, timeout=20):
        self.seq += 1
        request = {"jsonrpc": "2.0", "id": self.seq, "method": method, "params": params or {}}
        self.proc.stdin.write(json.dumps(request).encode() + b"\n")
        deadline = time.monotonic() + timeout
        while True:
            boundary = self.reading.find(b"\n")
            if boundary < 0:
                if not self.reader.select(max(0, deadline - time.monotonic())):
                    raise TimeoutError((method, params, self.stderr()))
                chunk = os.read(self.proc.stdout.fileno(), 65536)
                if not chunk:
                    raise EOFError((method, params, self.stderr()))
                self.reading.extend(chunk)
                assert len(self.reading) <= 8 * 1024 * 1024
                continue
            line = self.reading[:boundary]
            del self.reading[:boundary + 1]
            if not line.startswith(b"{"):
                continue
            response = json.loads(line)
            if response.get("id") != self.seq:
                continue
            error = response.get("error", {})
            if error.get("code") == -32001 and error.get("message") == 'window "main" closed while waiting':
                raise ClosedWhileWaiting(error)
            assert "result" in response, (method, params, response, self.stderr())
            return response["result"]

    def wait(self, text, timeout=16):
        result = self.rpc("wait", {"text": text, "timeout": timeout}, timeout=timeout + 4)
        assert result.get("matched") is True, (text, result, self.stderr())
        return result

    def wait_absent(self, key, timeout=8):
        # Inspector RPCs can observe a prior presented tree just after an
        # action. Poll the predicate, not a hardcoded delay or an old frame.
        deadline = time.monotonic() + timeout
        while True:
            found = [e for e in self.tree() if e.get("key") == key]
            if not found:
                return
            assert time.monotonic() < deadline, (key, found, self.stderr())
            time.sleep(.03)

    def tree(self):
        return self.rpc("tree")["tree"]["elements"]

    def node(self, key):
        found = next((e for e in self.tree() if e.get("key") == key), None)
        assert found is not None, (key, self.stderr())
        return found

    def input(self, type_, **args):
        return self.rpc("input", {"events": [dict(type=type_, t=0, **args)]})

    def tap(self, key):
        return self.input("tap", key=key)

    def quit_normally(self):
        try:
            self.input("key", name="q", cmd=True)
        except (BrokenPipeError, EOFError, ClosedWhileWaiting):
            # The inspector may shut down before acknowledging application quit.
            pass
        assert self.proc.wait(timeout=15) == 0, self.stderr()


def journal_snapshots(state):
    records = []
    for path in state.glob("drafts/*/*.draft"):
        try:
            data = path.read_bytes()
        except FileNotFoundError:
            continue
        header = b"Nomder draft v2\n"
        assert data.startswith(header)
        view = memoryview(data)[len(header):]
        bom, caret = struct.unpack_from("<BI", view)
        offset = 5
        fields = []
        for _ in range(4):
            size, = struct.unpack_from("<I", view, offset)
            offset += 4
            fields.append(view[offset:offset + size].tobytes())
            offset += size
        assert offset == len(view)
        records.append((bom, caret, *fields))
    return records


def expect_detached_journal(state, local):
    records = [record for record in journal_snapshots(state) if record[-1] == local]
    assert len(records) == 1, ("missing or duplicate local checkpoint", records)
    bom, caret, original_path, title, saved_baseline, data = records[0]
    assert bom == 0 and caret > 0
    assert not original_path and not saved_baseline and b"Origin.md" in title
    assert data == local


def prepare_conflict(ui, original):
    ui.wait("ORIGINAL disk copy")
    ui.tap("mode-editor")
    ui.input("type", text=LOCAL_PREFIX)
    local = LOCAL_PREFIX.encode() + ORIGINAL
    assert ui.node("input")["text"].encode() == local
    assert original.read_bytes() == ORIGINAL
    # The initial test file is read-only so a slow machine cannot race its
    # pre-conflict autosave. Turn it writable via an ordinary atomic edit.
    write_disk(original, EXTERNAL)
    ui.wait(BANNER)
    assert ui.node("input")["text"].encode() == local
    for action in ("conflict-save-as", "conflict-reload"):
        x, y, w, h = ui.node(action)["rect"]
        assert 0 <= x < x + w <= 580 and 0 <= y < y + h <= 400, (action, x, y, w, h)
    assert original.read_bytes() == EXTERNAL
    return local


def save_as_flow(app, root):
    state = root / "state"
    source, new = root / "Origin.md", root / "Separate.md"
    write_disk(source, ORIGINAL, readonly=True)
    with Nomder(app, root, state, source) as ui:
        local = prepare_conflict(ui, source)
        ui.tap("conflict-save-as")
        ui.input("file-dialog-cancel")
        expect_detached_journal(state, local)
        assert ui.node("input")["text"].encode() == local
        ui.tap("conflict-save-as")
        ui.input("file-dialog", path=str(source))
        ui.wait("Could not save a separate copy")
        assert source.read_bytes() == EXTERNAL
        ui.tap("conflict-save-as")
        ui.input("file-dialog", path=str(new))
        ui.wait("Saved a separate copy")
        assert new.read_bytes() == local and source.read_bytes() == EXTERNAL
        assert ui.node("input")["text"].encode() == local
        ui.wait_absent("external-conflict")
        ui.quit_normally()
    print("PASS: real Save As cancel, reject original, copy only; original bytes unchanged", flush=True)


def reload_flow(app, root, *, hard_stop=False):
    state = root / "state"
    source = root / "Origin.md"
    write_disk(source, ORIGINAL, readonly=True)
    with Nomder(app, root, state, source) as ui:
        local = prepare_conflict(ui, source)
        ui.tap("conflict-reload")
        ui.node("conflict-confirm-reload")
        ui.input("key", name="Escape")
        ui.node("conflict-reload")
        ui.wait_absent("conflict-confirm-reload")
        assert ui.node("input")["text"].encode() == local

        # A later writer can change the file again; confirmation must read
        # latest bytes rather than any preview from when the conflict started.
        ui.tap("conflict-reload")
        ui.node("conflict-confirm-reload")
        write_disk(source, LATEST)
        ui.tap("conflict-confirm-reload")
        ui.wait("Reloaded from disk.")
        assert ui.node("input")["text"].encode() == LATEST
        assert source.read_bytes() == LATEST
        expect_detached_journal(state, local)
        if hard_stop:
            ui.proc.kill()
            assert ui.proc.wait(timeout=10) < 0
        else:
            ui.quit_normally()
    expect_detached_journal(state, local)

    # The original is exactly the old baseline again, now writable. Recovery
    # must still be a separate tab and must never auto-write the baseline path.
    write_disk(source, ORIGINAL)
    with Nomder(app, root, state, source) as reopened:
        reopened.wait("ORIGINAL disk copy")
        tab = next(e for e in reopened.tree() if e.get("role") == "tab"
                   and (e.get("label") or "").startswith("Recovered – Conflict – Origin.md"))
        reopened.tap(tab["key"])
        assert reopened.node("input")["text"].encode() == local
        reopened.quit_normally()
    assert source.read_bytes() == ORIGINAL
    expect_detached_journal(state, local)
    print(f"PASS: actual reload/deferred recovery after {'forced stop' if hard_stop else 'normal exit'}; source unchanged", flush=True)


def main():
    project = Path(__file__).resolve().parents[1]
    binary = Path(sys.argv[1] if len(sys.argv) > 1 else project / "target/debug/nomder").resolve()
    with tempfile.TemporaryDirectory(prefix="nomder-conflict-actions-") as temp:
        for name, flow in [
            ("copy", save_as_flow),
            ("restart", reload_flow),
            ("hard-stop", lambda app, directory: reload_flow(app, directory, hard_stop=True)),
        ]:
            directory = Path(temp) / name
            directory.mkdir()
            flow(binary, directory)


if __name__ == "__main__":
    main()
