#!/usr/bin/env python3
"""Actual Nomder Linux replay for the 1,000 named-tab workload.

Run an executable with Rune's normal replay arguments enabled. This is a
functional check, not a hardware GPU or timing claim. Everything written is
within a synthetic temporary profile.
"""
import json
import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile

HEADER = b"Nomder open tabs v5"
COUNT = 1000


def write_session(file, paths, active):
    data = bytearray(HEADER)
    data.extend(struct.pack("<II", len(paths), active))
    for i, p in enumerate(paths):
        raw = os.fsencode(p)
        data.extend(struct.pack("<BBIBI", 0, i < 12, 0, 0, len(raw)))
        data.extend(raw)
        data.append(0)
    file.write_bytes(data)


def read_session(file):
    data = file.read_bytes()
    assert data.startswith(HEADER)
    count, active = struct.unpack_from("<II", data, len(HEADER))
    offset = len(HEADER) + 8
    records = []
    for _ in range(count):
        view, pin, _, kind, length = struct.unpack_from("<BBIBI", data, offset)
        assert kind == 0 and view in (0, 1, 2) and pin in (0, 1)
        offset += struct.calcsize("<BBIBI")
        path = Path(os.fsdecode(data[offset:offset + length]))
        offset += length
        reading = data[offset]
        assert reading in (0, 1)
        offset += 1 + (45 if reading else 0)
        records.append((path, bool(pin)))
    assert offset == len(data)
    return records, active


def has_heading(elements, expected):
    return any(e.get("text") == expected and str(e.get("key")).startswith("heading-")
               for e in elements)


def main():
    root = Path(__file__).resolve().parents[1]
    app = Path(sys.argv[1] if len(sys.argv) > 1 else root / "target/debug/nomder").resolve()
    with tempfile.TemporaryDirectory(prefix="nomder-expanded-") as work:
        tmp = Path(work).resolve()
        state = tmp / "state"
        state.mkdir()
        session = state / "open-tabs-v1"
        env = dict(os.environ, NOMDER_STATE_DIR=str(state), NOMDER_AUTO_SAVE="0",
                   NOMDER_REMOTE_IMAGES="0")
        paths = [tmp / f"Doc-{i:04d}.md" for i in range(COUNT)]
        originals = [f"# Synthetic preview {i:04d}\n\nExample **Markdown**.\n".encode()
                     for i in range(COUNT)]
        for path, data in zip(paths, originals):
            path.write_bytes(data)
        write_session(session, paths, COUNT - 1)

        def run(name, events=(), files=(), profile_env=None):
            tree = tmp / f"{name}.json"
            args = [str(app), *map(str, files), "--size", "1024x640", "--at", "2.8",
                    "--snap", str(tmp / f"{name}.png"), "--tree", str(tree)]
            if events:
                script = tmp / f"{name}-events.json"
                script.write_text(json.dumps(events))
                args.extend(("--script", str(script)))
            proc = subprocess.run(args, env=profile_env or env, cwd=root, capture_output=True,
                                  text=True, timeout=90)
            if proc.returncode:
                raise RuntimeError(proc.stderr[-4500:])
            return json.loads(tree.read_text())["elements"] if tree.exists() else []

        def commit(name, events=(), files=(), profile_env=None):
            # A screenshot ends Rune tooling before an Instant-based periodic
            # checkpoint is guaranteed to run. For durability, exercise the
            # app's normal Exit path, then inspect/reopen its actual profile.
            exit_actions = [
                {"t": 1.60, "type": "tap", "key": "more"},
                {"t": 1.94, "type": "tap", "key": "exit"},
            ]
            assert not run(name, [*events, *exit_actions], files, profile_env), (
                "the real process did not exit before screenshot capture", name
            )

        def check(elements, title, count_max=16):
            labels = [e["label"] for e in elements if e.get("role") == "tab"]
            assert 1 <= len(labels) <= count_max, (len(labels), labels[:3], labels[-3:])
            row = next(e for e in elements if e.get("role") == "tab"
                       and e.get("label") == f"Doc-{title:04d}.md")
            assert 0 <= row["rect"][0] < 930, row
            assert has_heading(elements, f"Synthetic preview {title:04d}"), title
            return len(labels)

        preview_env = dict(env, NOMDER_STATE_DIR=str(tmp / "bulk-preview"))
        bulk = run("bulk-open", files=paths, profile_env=preview_env)
        print(f"explicit bulk open: {check(bulk, 999)} mounted tab rows")
        bulk_state = tmp / "bulk-state"
        bulk_env = dict(env, NOMDER_STATE_DIR=str(bulk_state))
        commit("bulk-exit", files=paths, profile_env=bulk_env)
        bulk_records, bulk_active = read_session(bulk_state / "open-tabs-v1")
        assert [p for p, _ in bulk_records] == paths and bulk_active == 999
        print(f"bulk exit and restart: {check(run('bulk-restart', profile_env=bulk_env), 999)} mounted rows")

        resumed = run("resume")
        print(f"startup: {check(resumed, 999)} mounted tab rows for {COUNT} named files")
        wrapped = run("wrap", [{"t": .45, "type": "key", "name": "Tab", "ctrl": True}])
        print(f"Ctrl+Tab wraps: {check(wrapped, 0)} mounted tab rows")

        select_midpoint = [
            {"t": .38, "type": "tap", "key": "open-tabs-button"},
            {"t": .68, "type": "type", "text": "Doc-0500.md"},
            {"t": .96, "type": "key", "name": "Enter"},
        ]
        print(f"picker jumps to midpoint: {check(run('pick', select_midpoint), 500)} mounted rows")
        commit("pick-exit", select_midpoint)
        print(f"selection survives restart: {check(run('pick-restart'), 500)} mounted rows")
        assert read_session(session)[1] == 500
        commit("close-midpoint", [
            {"t": .45, "type": "tap", "key": "close-501"},
        ])
        records, active = read_session(session)
        assert [p for p, _ in records] == paths[:500] + paths[501:]
        assert sum(pinned for _, pinned in records) == 12
        assert records[active][0] == paths[501]
        print(f"explicit close persists: {check(run('after-close'), 501)} mounted rows")

        # Disconnect one inactive source. Its row stays saved; selecting it
        # cannot open/edit an empty document, and the disk bytes are untouched.
        held = tmp / "held.md"
        paths[0].rename(held)
        select_missing = [
            {"t": .38, "type": "tap", "key": "open-tabs-button"},
            {"t": .68, "type": "type", "text": "Doc-0000.md"},
            {"t": .96, "type": "key", "name": "Enter"},
        ]
        missing = run("missing", select_missing)
        assert any(e.get("text") == "Retry" for e in missing), "missing file lacked a retry control"
        assert not has_heading(missing, "Synthetic preview 0000")
        commit("missing-exit", select_missing)
        assert read_session(session)[1] == 0
        held.rename(paths[0])
        print(f"cold row can reopen after disk returns: {check(run('available-again'), 0)} mounted rows")
        assert all(p.read_bytes() == body for p, body in zip(paths, originals))
        print("PASS: metadata order, 12 pins, active body, bounded mounted rows, picker, deliberate close, missing path, and original bytes")


if __name__ == "__main__":
    main()
