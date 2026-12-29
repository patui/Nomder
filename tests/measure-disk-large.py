#!/usr/bin/env python3
"""Measure the real Nomder process on synthetic GB-scale Markdown (#222).

Linux only (reads /proc for PSS). Synthetic data only; the source file's bytes are
verified unchanged after every run. Prints one JSON object per size.

  python3 tests/measure-disk-large.py target/release/nomder --mib 128 256 1023
"""
import argparse, hashlib, json, os, pathlib, subprocess, tempfile, time

MIB = 1024 * 1024
p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
p.add_argument("binary", type=pathlib.Path)
p.add_argument("--mib", type=int, nargs="+", default=[128, 256, 1023], help="fixture sizes, 17-1023 MiB")
p.add_argument("--tmp", type=pathlib.Path, default=pathlib.Path("/tmp"))
args = p.parse_args()
binary = args.binary.resolve()
for mib in args.mib:
    if not 17 <= mib <= 1023:
        p.error("--mib values must be between 17 and 1023 (the reader limit is 1 GiB)")


def fixture(path, mib):
    section = ("# First screen\r\n\r\n" + "普通 content. " * 450 + "\r\n\r\n").encode()
    with path.open("wb") as out:
        out.write(section * 20)
        out.write((b"line in giant block\r\n" * 3000) + b"\r\n")
        chunk = section * 100
        while out.tell() < mib * MIB - len(chunk):
            out.write(chunk)
        out.write(b"# Final unique_marker_nomder\r\n")


def pss_kib(pid):
    try:
        for line in pathlib.Path(f"/proc/{pid}/smaps_rollup").read_text().splitlines():
            if line.startswith("Pss:"):
                return int(line.split()[1])
    except OSError:
        pass
    return 0


def run(root, file, name, events=(), at=.3, timeout=240):
    dest, script = root / f"{name}.json", root / f"{name}-events.json"
    script.write_text(json.dumps(events), encoding="utf-8")
    state = root / f"state-{name}"
    clock = time.monotonic(); peak_pss = 0
    with (root / f"{name}.stderr").open("w") as err:
        proc = subprocess.Popen([str(binary), str(file), "--size", "1020x620", "--tree", str(dest),
                                 "--script", str(script), "--at", str(at), "--realtime"],
                                env={**os.environ, "NOMDER_STATE_DIR": str(state), "NOMDER_REMOTE_IMAGES": "0"},
                                stdout=subprocess.DEVNULL, stderr=err)
        while True:
            peak_pss = max(peak_pss, pss_kib(proc.pid))
            pid, status, usage = os.wait4(proc.pid, os.WNOHANG)
            if pid:
                code = os.waitstatus_to_exitcode(status); break
            if time.monotonic() - clock > timeout:
                proc.kill(); proc.wait(); raise TimeoutError(name)
            time.sleep(.02)
    assert code == 0, (root / f"{name}.stderr").read_text(errors="replace")[-2000:]
    log = state / "logs" / "nomder-app.log"
    records = [json.loads(l) for l in log.read_text().splitlines() if l.strip()] if log.exists() else []
    tree = json.loads(dest.read_text())["elements"]
    return {"wall_s": round(time.monotonic() - clock, 3), "peak_rss_mib": round(usage.ru_maxrss / 1024, 1),
            "peak_pss_mib": round(peak_pss / 1024, 1)}, tree, records


def texts(tree):
    return [str(e.get("text", "")).replace("\u2066", "").replace("\u2069", "") for e in tree]


def event(records, name):
    return [r.get("fields", {}) for r in records if r.get("target") == "large_file" and r.get("event") == name]


for mib in args.mib:
    with tempfile.TemporaryDirectory(prefix="nomder-gb-", dir=args.tmp) as tmp:
        root = pathlib.Path(tmp); file = root / f"large-{mib}.md"
        t0 = time.monotonic(); fixture(file, mib); gen = time.monotonic() - t0
        digest = lambda: hashlib.file_digest(file.open("rb"), "sha256").hexdigest()
        original = digest()
        out = {"mib": mib, "bytes": file.stat().st_size, "fixture_s": round(gen, 1)}
        # Earliest scripted dump that already shows the first screen.
        for at in (.05, .1, .2, .3):
            m, tree, _ = run(root, file, f"first-{at}", at=at)
            if "First screen" in texts(tree):
                out["first_screen_at_s"] = at; out["first_run"] = m; break
        else:
            out["first_screen_at_s"] = None
        # Full background index: wait well past it, then read the recorded duration.
        settle = max(4, mib // 25)
        m, tree, records = run(root, file, "indexed", at=settle)
        done = event(records, "index_finished")
        count = next((e.get("text") for e in tree if e.get("key") == "page-count"), None)
        out["index"] = {**m, "settle_s": settle, "record": done[-1] if done else None, "page_count": count}
        last = str(count).split()[-1] if count else "1"
        m, tree, _ = run(root, file, "jump", [
            {"t": settle, "type": "tap", "key": "page-jump"},
            {"t": settle + .2, "type": "key", "name": "a", "cmd": True},
            {"t": settle + .4, "type": "type", "text": last, "every": .03},
            {"t": settle + .8, "type": "key", "name": "Enter"}], at=settle + 1.3)
        out["jump_last_page"] = {**m, "dump_after_enter_s": .5,
                                 "shows_final_heading": any("Final unique_marker_nomder" in t for t in texts(tree))}
        m, tree, records = run(root, file, "find", [
            {"t": .2, "type": "key", "name": "f", "cmd": True},
            {"t": .4, "type": "type", "text": "unique_marker_nomder", "every": .04},
            {"t": 1.6, "type": "tap", "key": "next"},
            {"t": 1.9, "type": "pointer-leave", "key": "disk-hit-1", "wait_s": 200}], at=2.5)
        out["find_last_marker"] = {**m, "records": event(records, "find_finished"),
                                   "hit_visible": any(str(e.get("key", "")).startswith("disk-hit-") for e in tree)}
        out["source_unchanged"] = digest() == original
        print(json.dumps(out, ensure_ascii=False), flush=True)
