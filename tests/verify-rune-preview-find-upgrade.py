#!/usr/bin/env python3
"""Verify the locked Rune preview-Find patch transition on Linux, without network."""
import hashlib
import io
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile

ROOT = Path(__file__).resolve().parents[1]
BASE = "9e3b321270c075e48fe63cf006e10bad1a6edf34"
RUNE = ROOT / "deps/rune"
FILE = "crates/rune-kit-core/src/markdown/find.rs"


def run(argv, *, cwd, succeeds=True):
    proc = subprocess.run([str(p) for p in argv], cwd=cwd, stdout=subprocess.PIPE,
                          stderr=subprocess.STDOUT)
    if (proc.returncode == 0) != succeeds:
        raise AssertionError((argv, proc.returncode, proc.stdout.decode(errors="replace")))
    return proc.stdout


def arch_at_base(path, archive):
    with tarfile.open(fileobj=io.BytesIO(archive), mode="r:") as tar:
        tar.extractall(path=path, filter="data")


def candidate_at(path):
    shutil.copy2(ROOT / "bootstrap.sh", path / "bootstrap.sh")
    shutil.copytree(ROOT / "patches", path / "patches", dirs_exist_ok=True)


def blob(src, file):
    return run(["git", "hash-object", f"--path={file}", file], cwd=src).decode().strip()


def diff_digest(src):
    return hashlib.sha256(run(["git", "diff", "--no-ext-diff", "--binary"],
                              cwd=src)).hexdigest()


def target_hash(lock):
    return next(line.split("\t")[3] for line in lock.read_text().splitlines()[1:]
                if line.split("\t")[1] == FILE)


def prepare(path, success=True):
    return run(["bash", "bootstrap.sh", "--prepare-only"], cwd=path,
               succeeds=success).decode(errors="replace")


def main():
    archive = run(["git", "archive", "--format=tar", BASE, "bootstrap.sh", "patches"], cwd=ROOT)
    pin = (ROOT/"patches/rune.lock").read_text().splitlines()[0]
    latest = target_hash(ROOT/"patches/rune.lock")
    assert (RUNE/".git").exists(), "run Nomder bootstrap first to prepare a local pinned Rune"
    assert run(["git", "rev-parse", "HEAD"], cwd=RUNE).decode().strip() == pin

    with tempfile.TemporaryDirectory(prefix="nomder-rune-migration-") as td:
        cases = Path(td)

        def fresh(label):
            path = cases/label
            path.mkdir()
            (path/"deps").mkdir()
            src = path/"deps/rune"
            run(["git", "clone", "--shared", "--no-checkout", "--quiet", RUNE, src], cwd=path)
            run(["git", "checkout", "--detach", "--quiet", pin], cwd=src)
            return path, src

        path, src = fresh("fresh-checkout")
        candidate_at(path)
        prepare(path)
        assert blob(src, FILE) == latest
        original_diff = diff_digest(src)
        prepare(path)
        assert diff_digest(src) == original_diff
        print("PASS fresh checkout reads the updated lock and second prepare does nothing")

        path, src = fresh("known-previous")
        arch_at_base(path, archive)
        old = target_hash(path/"patches/rune.lock")
        assert old != latest
        prepare(path)
        assert blob(src, FILE) == old
        candidate_at(path)
        prepare(path)
        assert blob(src, FILE) == latest
        assert diff_digest(src) == original_diff
        prepare(path)
        assert diff_digest(src) == original_diff
        print("PASS actual 9e3b321 bootstrap output upgrades to the exact fresh candidate (idempotent)")

        for label, modified_file in (("unrelated-customization", "README.md"),
                                     ("unknown-find-customization", FILE)):
            path, src = fresh(label)
            arch_at_base(path, archive)
            prepare(path)
            assert blob(src, FILE) == old
            change = src/modified_file
            custom = change.read_bytes() + b"\n// local change that must survive.\n"
            change.write_bytes(custom)
            before = diff_digest(src)
            candidate_at(path)
            message = prepare(path, success=False)
            assert "refusing to overwrite local work" in message
            assert change.read_bytes() == custom
            assert diff_digest(src) == before
            print(f"PASS {label} refused without modifying the checkout")


if __name__ == "__main__":
    main()
