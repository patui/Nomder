#!/usr/bin/env python3
"""Exercise the actual Nomder process with 128/256 MiB Markdown, no desktop GPU required."""
import hashlib, json, os, pathlib, subprocess, sys, tempfile, time

binary = pathlib.Path(sys.argv[1]).resolve()
with tempfile.TemporaryDirectory(prefix="nomder-disk-e2e-") as temp:
    root = pathlib.Path(temp)
    for mib in (128, 256):
        file = root / f"large-{mib}.md"
        section = ("# First screen\r\n\r\n" + "普通 content. " * 450 + "\r\n\r\n").encode()
        with file.open("wb") as out:
            out.write(section * 20)
            out.write((b"line in giant block\r\n" * 3000) + b"\r\n")
            target = mib * 1024 * 1024
            chunk = section * 100
            while out.tell() < target:
                out.write(chunk)
            out.write(b"# Final unique_marker_nomder\r\n")
        def digest():
            with file.open("rb") as f:
                return hashlib.file_digest(f, "sha256").hexdigest()
        original = digest()
        def run(name, events=(), at=.3):
            dest = root / f"{name}.json"
            script = root / f"{name}-events.json"
            script.write_text(json.dumps(events), encoding="utf-8")
            clock = time.monotonic()
            log = root / f"{name}.stderr"
            with log.open("w") as err:
                process = subprocess.Popen(
                [str(binary), str(file), "--size", "1020x620",
                 "--tree", str(dest), "--script", str(script), "--at", str(at), "--realtime"],
                env={**os.environ, "NOMDER_STATE_DIR":str(root/f"state-{name}"),
                     "NOMDER_REMOTE_IMAGES":"0"}, stdout=subprocess.DEVNULL, stderr=err)
            while True:
                pid, status, usage = os.wait4(process.pid, os.WNOHANG)
                if pid:
                    process.returncode = os.waitstatus_to_exitcode(status)
                    break
                if time.monotonic() - clock > 90:
                    process.kill()
                    process.wait()
                    raise TimeoutError(name)
                time.sleep(.02)
            assert process.returncode == 0, log.read_text(errors="replace")
            print(mib, name, round(time.monotonic()-clock,3), usage.ru_maxrss, flush=True)
            return json.loads(dest.read_text())["elements"]
        first = run("first")
        assert any(el.get("text") == "First screen" for el in first), [(e.get("key"), str(e.get("text"))[:96]) for e in first if e.get("text") is not None][:65]
        indexed = run("indexed", at=3)
        count = next(el["text"] for el in indexed if el.get("key")=="page-count")
        assert int(count.split()[-1]) > 4, count
        last = run("jump", [
            {"t":3,"type":"tap","key":"page-jump"},
            {"t":3.2,"type":"key","name":"a","cmd":True},
            {"t":3.4,"type":"type","text":count.split()[-1],"every":.03},
            {"t":3.8,"type":"key","name":"Enter"}], at=4.7)
        assert next(el["text"] for el in last if el.get("key")=="page-jump") == count.split()[-1]
        assert any("Final unique_marker_nomder" in el.get("text","").replace("\u2066","").replace("\u2069","") for el in last)
        found = run("find", [
            {"t":.2,"type":"key","name":"f","cmd":True},
            {"t":.4,"type":"type","text":"unique_marker_nomder","every":.04},
            {"t":1.6,"type":"tap","key":"next"}], at=6)
        hit = next((el for el in found if el.get("key","").startswith("disk-hit-") and el.get("text")=="unique_marker_nomder"), None)
        assert hit, [(e.get("key"),str(e.get("text"))[:100]) for e in found if e.get("text") is not None][-25:]
        assert 0 <= hit["rect"][1] < 620, hit
        assert next(el["text"] for el in found if el.get("key")=="page-jump") == count.split()[-1]
        assert digest() == original
