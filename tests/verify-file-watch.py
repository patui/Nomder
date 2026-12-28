#!/usr/bin/env python3
"""Real Nomder process, local fixtures and Rune's stdio inspector.

Latency is a presented-frame-aware inspector acknowledgement, including IPC;
it is NOT independently measured display pixels or a Typora benchmark.
Use Release tooling binaries built from the indicated commits and a quiet host.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import math
import os
from pathlib import Path
import random
import selectors
import statistics
import struct
import subprocess
import tempfile
import time


WIDTH, HEIGHT, FPS = 850, 580, 60


class Inspector:
    def __init__(self, binary, folder, docs, *, watching=True, autosave=False, state=None,
                 size=(WIDTH, HEIGHT), duration=120, scale=None, theme=None, remote_images=False):
        self.folder = folder
        self.size = size
        folder.mkdir()
        env = dict(os.environ, NOMDER_STATE_DIR=str(state or folder / "state"),
                   NOMDER_REMOTE_IMAGES=str(int(remote_images)), NOMDER_FILE_WATCH=str(int(watching)),
                   NOMDER_AUTO_SAVE=str(int(autosave)))
        self.log = (folder / "stderr.log").open("w+b")
        self.window = os.environ.get("NOMDER_TEST_WINDOW") == "1"
        mode = ["--inspect-background"] if self.window else ["--realtime", "--duration", str(duration)]
        self.proc = subprocess.Popen(
            [str(binary), *map(str, docs), "--inspect-socket", "stdin", *mode,
             "--size", f"{size[0]}x{size[1]}", "--fps", str(FPS)] + ([] if scale is None else ["--scale", str(scale)]) + ([] if theme is None else ["--theme", theme]),
            cwd=folder, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            stderr=self.log, bufsize=0,
        )
        self.seq = 0
        self.out = bytearray()
        # Windows select() accepts sockets, not subprocess pipes. Keep one
        # bounded read in flight, and terminate the child before joining it.
        if os.name == "nt":
            self.reader = ThreadPoolExecutor(max_workers=1)
        else:
            self.reader = selectors.DefaultSelector()
            self.reader.register(self.proc.stdout, selectors.EVENT_READ)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        try:
            if self.proc.poll() is None:
                self.proc.terminate()
                try:
                    self.proc.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    self.proc.kill()
                    self.proc.wait(timeout=3)
        finally:
            if os.name == "nt":
                self.reader.shutdown()
            else:
                self.reader.close()
            self.proc.stdout.close()
            self.proc.stdin.close()
            self.log.close()

    def rpc(self, method, params=None, *, timeout=12):
        self.seq += 1
        data = {"jsonrpc": "2.0", "id": self.seq, "method": method, "params": params or {}}
        try:
            self.proc.stdin.write(json.dumps(data).encode() + b"\n")
        except BrokenPipeError as err:
            raise RuntimeError(self.stderr()) from err
        deadline = time.monotonic() + timeout
        while True:
            end = self.out.find(b"\n")
            if end == -1:
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    raise TimeoutError((method, self.stderr()))
                if os.name == "nt":
                    try:
                        chunk = self.reader.submit(self.proc.stdout.read, 65536).result(remaining)
                    except TimeoutError as exc:
                        raise TimeoutError((method, self.stderr())) from exc
                else:
                    if not self.reader.select(remaining):
                        raise TimeoutError((method, self.stderr()))
                    chunk = os.read(self.proc.stdout.fileno(), 65536)
                if not chunk:
                    raise RuntimeError((self.proc.poll(), self.stderr()))
                self.out.extend(chunk)
                if len(self.out) > 16 * 1024 * 1024:
                    raise RuntimeError("unexpected oversized inspector response")
                continue
            line = self.out[:end]
            del self.out[:end + 1]
            if not line.startswith(b"{"):
                continue
            response = json.loads(line)
            if response.get("id") != self.seq:
                continue
            if "error" in response:
                raise AssertionError((method, params, response["error"], self.stderr()))
            return response["result"]

    def stderr(self):
        self.log.seek(0)
        output = self.log.read().decode(errors="replace")
        self.log.seek(0, 2)
        return output[-4000:]

    def wait(self, text, seconds=8, *, newer_than=None):
        params = {"text": text, "timeout": seconds}
        if newer_than is not None:
            params["frame"] = newer_than + 1
        result = self.rpc("wait", params, timeout=seconds + 4)
        if newer_than is not None:
            assert result["frame"] > newer_than, result
        return result

    def tree(self):
        return self.rpc("tree")["tree"]["elements"]

    def heading(self, text):
        hits = [e for e in self.tree() if e.get("text") == text
                and (e.get("key") or "").startswith("heading-")
                and e.get("opacity", 1) > 0.5]
        assert len(hits) == 1, (text, hits)
        x, y, w, h = hits[0]["rect"]
        assert 0 <= x < self.size[0] and 0 <= y < self.size[1] and w > 0 and h > 0, hits[0]
        return hits[0]

    def tap(self, key):
        self.rpc("input", {"events": [{"t": 0, "type": "tap", "key": key}]})

    def snap(self, text, name):
        # A correctness check of real rendered offscreen pixels, OUTSIDE timings.
        heading = self.heading(text)
        rect = heading["rect"]
        dest = self.folder / name
        self.rpc("snap", {"path": str(dest), "rect": rect})
        # Hash the decoded pixels, which excludes PNG metadata and packing.
        from PIL import Image
        with Image.open(dest) as image:
            rgba = image.convert("RGBA")
            assert rgba.width > 0 and rgba.height > 0 and rgba.getbbox(), dest
            return hashlib.sha256(rgba.tobytes()).hexdigest()


def marker(i):
    # Equal encoded length across updates; avoids a size change as a fallback clue.
    return f"Watch marker {i:08d}"


def body(title):
    return f"# {title}\n\nComparison fixture. 本地 Markdown file.\n".encode()


def change(path, title, *, atomic):
    data = body(title)
    if atomic:
        # The disposable file is in the same directory; flush and close *before* rename.
        with tempfile.NamedTemporaryFile(prefix=".external-", dir=path.parent, delete=False) as f:
            tmp = Path(f.name)
            f.write(data)
            f.flush()
            os.fsync(f.fileno())
        try:
            os.replace(tmp, path)
        finally:
            tmp.unlink(missing_ok=True)
    else:
        with path.open("wb") as f:
            f.write(data)
            f.flush()
            os.fsync(f.fileno())
    return time.monotonic_ns()


def bootstrap(app, first):
    app.rpc("hello", timeout=45)
    app.wait(first)
    app.heading(first)
    # The directory registration runs asynchronously. This warm-up is not timed.
    time.sleep(0.2)


def sample(binary, root, role, round_index, per_case, seed, snapshots):
    root.mkdir()
    target = root / "A Markdown file.md"
    target.write_bytes(body(marker(0)))
    case_order = ["in-place", "atomic"] * per_case
    random.Random(seed + round_index).shuffle(case_order)
    samples = []
    with Inspector(binary, root / "app", [target]) as ui:
        bootstrap(ui, marker(0))
        before = ui.snap(marker(0), "before.png") if snapshots else None
        ping = time.monotonic_ns()
        ui.wait(marker(0))
        observer_ms = (time.monotonic_ns() - ping) / 1e6
        for index, case in enumerate(case_order, 1):
            previous = ui.wait(marker(index - 1))["frame"]
            expected = marker(index)
            at = change(target, expected, atomic=case == "atomic")
            match = ui.wait(expected, newer_than=previous)
            elapsed = (time.monotonic_ns() - at) / 1e6
            ui.heading(expected)
            assert target.read_bytes() == body(expected), "observer must not rewrite external bytes"
            samples.append({"binary": role, "block": round_index, "case": case, "trial": index,
                            "milliseconds": elapsed, "presented_counter": match.get("frame"),
                            "already_visible_probe_ms": observer_ms})
            # Avoid aliasing many consecutive samples onto one fallback-poll phase.
            time.sleep(0.105 + (index % 9) * 0.017)
        if before is not None:
            after = ui.snap(marker(len(case_order)), "after.png")
            assert before != after, "the changed heading must produce different pixels"
    return samples


def find_text(app, key):
    return next((e.get("text", "") for e in app.tree() if e.get("key") == key), "")


def has_detached_conflict_checkpoint(state, content, title):
    header = b"Nomder draft v2\n"
    matching = 0
    for path in (state / "drafts").rglob("*.draft"):
        try:
            raw = path.read_bytes()
        except FileNotFoundError:
            continue
        assert raw.startswith(header), "unexpected journal format"
        body = memoryview(raw)[len(header):]
        bom, caret = struct.unpack_from("<BI", body)
        fields, pos = [], 5
        for _ in range(4):
            size, = struct.unpack_from("<I", body, pos)
            pos += 4
            fields.append(body[pos:pos + size].tobytes())
            pos += size
        assert pos == len(body), "truncated recovery journal"
        original, hint, original_contents, text = fields
        if text == content and hint == title:
            assert not original and not original_contents, "conflicting draft is still attached to the source"
            assert bom == 0 and caret > 0
            matching += 1
    assert matching <= 1, "duplicate conflicting checkpoints"
    return matching == 1


def correctness(binary, root, snapshots):
    root.mkdir()
    doc = root / "Open.md"
    other = root / "Other.md"
    doc.write_bytes(body(marker(0)))
    other.write_bytes(body("Other tab has a different heading"))
    cases = []
    # More tabs than the hot-document budget on current master. Visit the
    # target first, then the other tabs, so both resident/evicted implementations
    # have to return fresh contents when the first tab is selected again.
    filler = [root / f"{name}.md" for name in "abcdef"]
    for i, path in enumerate(filler):
        path.write_bytes(body(f"Neighbor tab {i}"))
    with Inspector(binary, root / "inactive", [doc, *filler, other], size=(1280, HEIGHT)) as ui:
        bootstrap(ui, "Other tab has a different heading")
        for path, expected in [(doc, marker(0)), *((p, f"Neighbor tab {i}") for i, p in enumerate(filler)),
                               (other, "Other tab has a different heading")]:
            tab = next(e for e in ui.tree() if e.get("role") == "tab" and e.get("label") == path.name)
            ui.tap(tab["key"])
            ui.wait(expected)
        # The text condition is true during the crossfade, before the
        # outgoing scene has unmounted. Establish a settled foreground
        # *before* the external write so this asserts no focus theft, not
        # the progress of a preexisting fade on the software test host.
        ui.rpc("wait", {"text": "Other tab has a different heading", "idle": True, "timeout": 8})
        ui.heading("Other tab has a different heading")
        assert not any(e.get("key") == "heading-1-0" for e in ui.tree()), "outgoing tab still mounted"
        change(doc, marker(41), atomic=True)
        time.sleep(0.4)
        ui.heading("Other tab has a different heading")
        ui.tap("select-1")
        # A newly selected document can still be fading in. The first mounted
        # heading must contain fresh bytes, then it must actually become visible.
        key = "heading-1-0"
        ui.rpc("wait", {"key": key, "timeout": 2})
        assert find_text(ui, key) == marker(41), "switched tab mounted stale source"
        visible_start = time.monotonic()
        while True:
            try:
                ui.heading(marker(41))
                break
            except AssertionError:
                if time.monotonic() - visible_start > 2:
                    raise
                time.sleep(0.02)
        cases.append("background tab observes replacement without stealing focus or mounting stale source")
    with Inspector(binary, root / "poll", [doc], watching=False) as ui:
        bootstrap(ui, marker(41))
        change(doc, marker(42), atomic=True)
        ui.wait(marker(42))
        ui.heading(marker(42))
        assert doc.read_bytes() == body(marker(42))
        cases.append("watcher disabled: polling converges and leaves original bytes intact")
    with Inspector(binary, root / "recreate", [doc]) as ui:
        bootstrap(ui, marker(42))
        doc.unlink()
        time.sleep(0.14)
        change(doc, marker(43), atomic=False)
        ui.wait(marker(43))
        ui.heading(marker(43))
        for n in range(44, 56):
            change(doc, marker(n), atomic=n % 2 == 0)
            time.sleep(0.012)
        ui.wait(marker(55))
        ui.heading(marker(55))
        assert doc.read_bytes() == body(marker(55))
        if snapshots:
            ui.snap(marker(55), "burst-final.png")
        cases.append("delete/recreate and mixed write/rename burst converge to the final version")
    with Inspector(binary, root / "dirty", [doc], autosave=False) as ui:
        bootstrap(ui, marker(55))
        ui.tap("mode-editor")
        ui.tap("input")
        ui.rpc("input", {"events": [{"t": 0, "type": "key", "name": "a", "cmd": True},
                                    {"t": 0.09, "type": "type", "text": "# Locally unsaved"}]})
        assert find_text(ui, "input") == "# Locally unsaved"
        change(doc, marker(56), atomic=True)
        # Let both the watcher and a normal periodic fallback see the external version.
        time.sleep(1.2)
        assert find_text(ui, "input") == "# Locally unsaved"
        ui.rpc("input", {"event": {"type": "key", "name": "s", "cmd": True}})
        assert doc.read_bytes() == body(marker(56))
        assert find_text(ui, "input") == "# Locally unsaved"
        cases.append("an external replacement and explicit Save preserve both dirty buffer and disk version")
    journal_state = root / "journal-state"
    local = b"Locally edited before the external writer finished"
    with Inspector(binary, root / "autosave", [doc], autosave=True, state=journal_state) as ui:
        bootstrap(ui, marker(56))
        ui.tap("mode-editor")
        ui.tap("input")
        # Make the loaded pathname disappear before editing. While it is
        # absent, autosave must not reconstruct it from the editor's old
        # baseline. Waiting for the edit to reach the tree is therefore safe
        # even on a slow CI host. Then publish the external version at that name.
        held = doc.with_name("Original moved by the external writer.md")
        os.replace(doc, held)
        ui.rpc("input", {"events": [{"t": 0, "type": "key", "name": "a", "cmd": True},
                                    {"t": 0.04, "type": "type", "text": "# " + local.decode()}]})
        ui.wait(local.decode())
        assert find_text(ui, "input") == "# " + local.decode()
        assert not doc.exists() and held.read_bytes() == body(marker(56))
        change(doc, marker(57), atomic=True)
        deadline = time.monotonic() + 8
        title = f"Conflict – {doc.name}"
        content = b"# " + local
        journal = False
        # Save can first checkpoint a named draft and then discover the
        # conflict. Wait for the detached replacement, not the interim file.
        while time.monotonic() < deadline and not journal:
            journal = has_detached_conflict_checkpoint(journal_state, content, title.encode())
            assert doc.read_bytes() == body(marker(57)), "autosave overwrote the external version"
            if not journal:
                time.sleep(0.03)
        assert journal, "conflicting local draft was not checkpointed independently"
        ui.proc.kill()
        ui.proc.wait(timeout=3)
    assert has_detached_conflict_checkpoint(journal_state, content, title.encode())
    with Inspector(binary, root / "recovery", [doc], autosave=True, state=journal_state) as ui:
        ui.rpc("hello", timeout=45)
        recovered_title = f"Recovered – {title}"
        ui.wait(recovered_title)
        tab = next(e for e in ui.tree() if e.get("role") == "tab"
                   and e.get("label") == recovered_title)
        ui.tap(tab["key"])
        ui.wait(local.decode())
        assert doc.read_bytes() == body(marker(57))
        recovered = find_text(ui, "input")
        assert recovered.encode() == content, recovered
        cases.append("autosave retains a detached local recovery draft across a hard process stop without overwriting disk")
    assert doc.read_bytes() == body(marker(57))
    return cases


def percentile(values, pct):
    return sorted(values)[math.ceil(len(values) * pct) - 1]


def digest(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--rounds", type=int, default=4)
    parser.add_argument("--each", type=int, default=8, help="samples per scenario per block and binary")
    parser.add_argument("--seed", type=int, default=222)
    parser.add_argument("--correctness-only", action="store_true")
    parser.add_argument("--snapshots", action="store_true", help="optional headless PNG proof, not timed")
    parser.add_argument("--out", type=Path, required=True, help="new JSON report (never overwrite)")
    args = parser.parse_args()
    if args.out.exists():
        parser.error("report already exists; choose a fresh --out path")
    if args.snapshots:
        try:
            from PIL import Image  # noqa: F401
        except ImportError:
            parser.error("--snapshots needs Pillow for decoded-pixel verification")
    if not 1 <= args.rounds <= 24 or not 1 <= args.each <= 24:
        parser.error("use 1–24 rounds and 1–24 samples per scenario/block")
    if not args.correctness_only and args.baseline is None:
        parser.error("an A/B run needs --baseline; use --correctness-only for isolated regression")
    binaries = {k: v.resolve(strict=True) for k, v in
                {"baseline": args.baseline, "candidate": args.candidate}.items() if v is not None}
    report = {
        "scope": "actual processes; headless Rune wait acknowledgement (includes IPC); not a native pixel clock",
        "platform": os.uname().sysname + " " + os.uname().machine,
        "rate": FPS, "seed": args.seed, "with_snapshots": args.snapshots,
        "binary_sha256": {k: digest(v) for k, v in binaries.items()},
        "cases": {}, "measurements": [], "summary": {},
    }
    with tempfile.TemporaryDirectory(prefix="nomder-watch-fixture-") as home:
        root = Path(home)
        if args.correctness_only:
            for role, binary in binaries.items():
                report["cases"][role] = correctness(binary, root / role, args.snapshots)
        else:
            for block in range(args.rounds):
                order = ["baseline", "candidate"] if block % 2 == 0 else ["candidate", "baseline"]
                for role in order:
                    report["measurements"].extend(sample(binaries[role], root / f"{role}-{block}",
                                                        role, block, args.each, args.seed, args.snapshots))
            for role in binaries:
                report["summary"][role] = {}
                for case in ("in-place", "atomic"):
                    series = [s["milliseconds"] for s in report["measurements"]
                              if s["binary"] == role and s["case"] == case]
                    report["summary"][role][case] = {"n": len(series), "median_ms": statistics.median(series),
                                                     "p95_ms": percentile(series, 0.95)}
    with args.out.open("x") as f:
        json.dump(report, f, indent=2)
        f.write("\n")
    print(json.dumps(report["summary"] or report["cases"], indent=2))


if __name__ == "__main__":
    main()
