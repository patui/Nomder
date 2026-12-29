#!/usr/bin/env python3
"""Measure the real Nomder process on synthetic GB-scale Markdown (#222).

Linux only (reads /proc for PSS). Synthetic data only; the source file's bytes are
verified unchanged after every run. Prints one JSON object per size.

  python3 tests/measure-disk-large.py target/release/nomder --mib 128 256 1023

Phase C (#222) adds two modes:

  --cold-cache   Evict the fixture from the Linux page cache before every launch with
                 posix_fadvise(POSIX_FADV_DONTNEED) (no root needed) and report, via
                 mincore, how many fixture pages were resident before and after.
  --continuous   Continuous-reading mode (NOMDER_CONTINUOUS_PREVIEW=1) on an LF fixture
                 that the continuous planner accepts: first screen, index, entering the
                 continuous view, wheel-scrolling to the end and back, and a PSS timeline
                 that shows whether memory stays bounded.
"""
import argparse, ctypes, hashlib, json, mmap, os, pathlib, subprocess, tempfile, time

MIB = 1024 * 1024
p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
p.add_argument("binary", type=pathlib.Path)
p.add_argument("--mib", type=int, nargs="+", default=[128, 256, 1023], help="fixture sizes, 17-1023 MiB")
p.add_argument("--tmp", type=pathlib.Path, default=pathlib.Path("/tmp"))
p.add_argument("--cold-cache", action="store_true", help="evict the fixture from the page cache before every launch")
p.add_argument("--continuous", action="store_true", help="measure opt-in continuous reading instead of paged reading")
args = p.parse_args()
binary = args.binary.resolve()
for mib in args.mib:
    if not 17 <= mib <= 1023:
        p.error("--mib values must be between 17 and 1023 (the reader limit is 1 GiB)")

PAGE = os.sysconf("SC_PAGE_SIZE")
LIBC = ctypes.CDLL(None, use_errno=True)
FINAL = "Final unique_marker_nomder"
CONTINUOUS_FINAL = "Final uniquemarkernomder"  # "_" makes the continuous planner fall back.


def fixture(path, mib):
    section = ("# First screen\r\n\r\n" + "普通 content. " * 450 + "\r\n\r\n").encode()
    with path.open("wb") as out:
        out.write(section * 20)
        out.write((b"line in giant block\r\n" * 3000) + b"\r\n")
        chunk = section * 100
        while out.tell() < mib * MIB - len(chunk):
            out.write(chunk)
        out.write(b"# " + FINAL.encode() + b"\r\n")


def continuous_fixture(path, mib):
    """LF-only plain Markdown the continuous planner accepts (no CR, "_", links, HTML...).

    Paragraphs are ~96 KiB (12 lines of ~8 KiB) so even 1 GiB stays under the
    planner's 32 768-unit budget (~22 000 units: one heading and one paragraph per
    section). With ~64 KiB paragraphs a 1 GiB fixture exceeds that budget and the
    planner falls back to "Compatibility mode". A paragraph never exceeds 128 KiB.
    """
    line = ("Plain continuous reading paragraph with stable local reader text. " * 124)[:8000].rstrip() + "\n"
    para = line * 12 + "\n"
    with path.open("wb") as out:
        out.write(b"# First screen\n\n")
        i = 0
        limit = mib * MIB - len(para) - 64
        while out.tell() < limit:
            out.write(f"## Section {i}\n\n".encode() + para.encode())
            i += 1
        out.write(b"# " + CONTINUOUS_FINAL.encode() + b"\n")


def resident_pages(path):
    """(resident, total) fixture pages in the page cache, from mincore."""
    fd = os.open(path, os.O_RDWR)
    try:
        size = os.fstat(fd).st_size
        with mmap.mmap(fd, size, prot=mmap.PROT_READ | mmap.PROT_WRITE) as m:
            pages = (size + PAGE - 1) // PAGE
            vec = (ctypes.c_ubyte * pages)()
            addr = ctypes.addressof(ctypes.c_char.from_buffer(m))
            if LIBC.mincore(ctypes.c_void_p(addr), ctypes.c_size_t(size), vec) != 0:
                raise OSError(ctypes.get_errno(), "mincore")
            return sum(1 for v in vec if v & 1), pages
    finally:
        os.close(fd)


def evict(path):
    before = resident_pages(path)
    fd = os.open(path, os.O_RDONLY)
    try:
        os.fsync(fd)  # dirty pages cannot be dropped; fixtures are fully written and closed
        os.posix_fadvise(fd, 0, 0, os.POSIX_FADV_DONTNEED)
    finally:
        os.close(fd)
    after = resident_pages(path)
    return {"pages": before[1], "resident_before": before[0], "resident_after_evict": after[0]}


def pss_kib(pid):
    try:
        for line in pathlib.Path(f"/proc/{pid}/smaps_rollup").read_text().splitlines():
            if line.startswith("Pss:"):
                return int(line.split()[1])
    except OSError:
        pass
    return 0


def run(root, file, name, events=(), at=.3, timeout=240, continuous=False, timeline=False):
    dest, script = root / f"{name}.json", root / f"{name}-events.json"
    script.write_text(json.dumps(events), encoding="utf-8")
    state = root / f"state-{name}"
    cache = evict(file) if args.cold_cache else None
    env = {**os.environ, "NOMDER_STATE_DIR": str(state), "NOMDER_REMOTE_IMAGES": "0"}
    if continuous:
        env["NOMDER_CONTINUOUS_PREVIEW"] = "1"
    else:
        env.pop("NOMDER_CONTINUOUS_PREVIEW", None)
    clock = time.monotonic(); peak_pss = 0; samples = []
    with (root / f"{name}.stderr").open("w") as err:
        proc = subprocess.Popen([str(binary), str(file), "--size", "1020x620", "--tree", str(dest),
                                 "--script", str(script), "--at", str(at), "--realtime"],
                                env=env, stdout=subprocess.DEVNULL, stderr=err)
        while True:
            now = pss_kib(proc.pid)
            peak_pss = max(peak_pss, now)
            if timeline and now:
                samples.append((round(time.monotonic() - clock, 2), now))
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
    result = {"wall_s": round(time.monotonic() - clock, 3), "peak_rss_mib": round(usage.ru_maxrss / 1024, 1),
              "peak_pss_mib": round(peak_pss / 1024, 1)}
    if cache is not None:
        cache["resident_after_run"] = resident_pages(file)[0]
        result["cache"] = cache
    if timeline:
        result["pss_timeline"] = timeline_summary(samples)
    return result, tree, records


def timeline_summary(samples, step=5.0):
    """PSS sampled every 20 ms, reduced to one max per `step` seconds plus first/last."""
    if not samples:
        return None
    buckets = {}
    for t, v in samples:
        b = int(t // step)
        buckets[b] = max(buckets.get(b, 0), v)
    series = [{"t_s": round(b * step, 1), "pss_mib": round(v / 1024, 1)} for b, v in sorted(buckets.items())]
    half = len(samples) // 2
    return {"first_pss_mib": round(samples[0][1] / 1024, 1), "last_pss_mib": round(samples[-1][1] / 1024, 1),
            "max_first_half_mib": round(max(v for _, v in samples[:half] or samples) / 1024, 1),
            "max_second_half_mib": round(max(v for _, v in samples[half:]) / 1024, 1),
            "series_max_per_5s": series}


def texts(tree):
    return [str(e.get("text", "")).replace("\u2066", "").replace("\u2069", "") for e in tree]


def event(records, name):
    return [r.get("fields", {}) for r in records if r.get("target") == "large_file" and r.get("event") == name]


def shows(tree, needle):
    """Substring match: a raw page (block crosses the page) is one text element."""
    return any(needle in t for t in texts(tree))


def keyed(tree, prefix):
    return [e for e in tree if str(e.get("key", "")).startswith(prefix)]


def text_of(tree, key):
    return next((e.get("text") for e in tree if e.get("key") == key), None)


def visible_rows(tree):
    """Source byte offsets of the continuous rows mounted in the dump."""
    rows = []
    for e in tree:
        k = str(e.get("key", ""))
        if k.startswith("cr") and "-" in k:
            try:
                rows.append(int(k.split("-", 1)[1], 16))
            except ValueError:
                pass
    return sorted(rows)


def wheels(start, count, dy, every=.02):
    return [{"t": round(start + i * every, 3), "type": "wheel", "x": 500, "y": 350, "dy": dy} for i in range(count)]


def paged(root, file, mib):
    out = {}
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
                             "shows_final_heading": any(FINAL in t for t in texts(tree))}
    m, tree, records = run(root, file, "find", [
        {"t": .2, "type": "key", "name": "f", "cmd": True},
        {"t": .4, "type": "type", "text": "unique_marker_nomder", "every": .04},
        {"t": 1.6, "type": "tap", "key": "next"},
        {"t": 1.9, "type": "pointer-leave", "key": "disk-hit-1", "wait_s": 200}], at=2.5)
    out["find_last_marker"] = {**m, "records": event(records, "find_finished"),
                               "hit_visible": any(str(e.get("key", "")).startswith("disk-hit-") for e in tree)}
    return out


def continuous(root, file, mib):
    out = {"mode": "continuous"}
    size = file.stat().st_size
    for at in (.05, .1, .2, .3):
        m, tree, _ = run(root, file, f"cfirst-{at}", at=at, continuous=True)
        if shows(tree, "First screen"):
            out["first_screen_at_s"] = at
            out["first_run"] = {**m, "presentation": text_of(tree, "large-reader-mode")}
            break
    else:
        out["first_screen_at_s"] = None
    settle = max(4, mib // 25)
    m, tree, records = run(root, file, "cindexed", at=settle, continuous=True)
    done = event(records, "index_finished")
    out["index"] = {**m, "settle_s": settle, "record": done[-1] if done else None,
                    "page_count": text_of(tree, "page-count"), "continuous_status": text_of(tree, "continuous-status"),
                    "continuous_open_available": bool(keyed(tree, "continuous-open"))}
    # Enter the continuous view and stay at the top.
    opened = settle + 1.0
    if not out["index"]["continuous_open_available"]:
        out["continuous_unavailable"] = out["index"]["continuous_status"]
        return out
    m, tree, _ = run(root, file, "copen", [{"t": settle, "type": "tap", "key": "continuous-open"}],
                     at=opened + 1.0, continuous=True)
    rows = visible_rows(tree)
    out["enter_continuous"] = {**m, "status": text_of(tree, "continuous-status"),
                               "shows_first_screen": shows(tree, "First screen"),
                               "first_visible_row_byte": rows[0] if rows else None}
    # Wheel down to the end. ~220 KiB of source per -50000 wheel on this fixture; 3x margin.
    n_down = int(size / (70 * 1024)) + 200
    down_start = opened + 1.0
    down_end = down_start + n_down * .02
    base = [{"t": settle, "type": "tap", "key": "continuous-open"}]
    down = wheels(down_start, n_down, -50000)
    m, tree, _ = run(root, file, "cdown", base + down, at=down_end + 2.0, continuous=True,
                     timeline=True, timeout=down_end + 240)
    rows = visible_rows(tree)
    out["scroll_to_end"] = {**m, "wheel_events": n_down, "scroll_s": round(down_end - down_start, 1),
                            "status": text_of(tree, "continuous-status"),
                            "shows_final_heading": shows(tree, CONTINUOUS_FINAL),
                            "loading_placeholder": any("Loading section" in t for t in texts(tree)),
                            "last_visible_row_byte": rows[-1] if rows else None, "file_bytes": size}
    # Wheel down to the end, then back up to the start, in one process.
    up_start = down_end + 1.0
    up = wheels(up_start, n_down, 50000)
    up_end = up_start + n_down * .02
    m, tree, _ = run(root, file, "cup", base + down + up, at=up_end + 2.0, continuous=True,
                     timeline=True, timeout=up_end + 240)
    rows = visible_rows(tree)
    out["scroll_down_and_back"] = {**m, "wheel_events": 2 * n_down,
                                   "status": text_of(tree, "continuous-status"),
                                   "shows_first_screen": shows(tree, "First screen"),
                                   "loading_placeholder": any("Loading section" in t for t in texts(tree)),
                                   "first_visible_row_byte": rows[0] if rows else None}
    # Keyboard End / Home jumps inside the continuous view.
    m, tree, _ = run(root, file, "cend", base + [{"t": down_start, "type": "key", "name": "End"}],
                     at=down_start + 2.0, continuous=True)
    out["key_end"] = {**m, "shows_final_heading": shows(tree, CONTINUOUS_FINAL),
                      "loading_placeholder": any("Loading section" in t for t in texts(tree))}
    m, tree, _ = run(root, file, "chome", base + [{"t": down_start, "type": "key", "name": "End"},
                                                 {"t": down_start + 2.0, "type": "key", "name": "Home"}],
                     at=down_start + 4.0, continuous=True)
    out["key_end_then_home"] = {**m, "shows_first_screen": shows(tree, "First screen"),
                                "loading_placeholder": any("Loading section" in t for t in texts(tree))}
    return out


for mib in args.mib:
    with tempfile.TemporaryDirectory(prefix="nomder-gb-", dir=args.tmp) as tmp:
        root = pathlib.Path(tmp); file = root / f"large-{mib}.md"
        t0 = time.monotonic()
        (continuous_fixture if args.continuous else fixture)(file, mib)
        gen = time.monotonic() - t0
        digest = lambda: hashlib.file_digest(file.open("rb"), "sha256").hexdigest()
        original = digest()
        out = {"mib": mib, "bytes": file.stat().st_size, "fixture_s": round(gen, 1),
               "cache_mode": "cold" if args.cold_cache else "warm"}
        out.update(continuous(root, file, mib) if args.continuous else paged(root, file, mib))
        out["source_unchanged"] = digest() == original
        print(json.dumps(out, ensure_ascii=False), flush=True)
