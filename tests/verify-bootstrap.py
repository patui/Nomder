"""Exercise the real pinned patch offline with isolated Rune checkouts.
Requires the pinned Rune Git checkout. With --powershell also runs the same
matrix under pwsh. Does not build Nomder or write to the supplied checkout.
"""
import argparse
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import tempfile


ROOT = Path(__file__).resolve().parent.parent
PIN, FILE, BASE, PATCHED = (ROOT / "patches/rune.lock").read_text().splitlines()


def call(args, *, cwd, env=None, ok=True):
    result = subprocess.run(args, cwd=cwd, env=env, capture_output=True, text=True)
    if (result.returncode == 0) != ok:
        raise AssertionError((args, result.returncode, result.stdout, result.stderr))
    return result.stdout.strip("\n"), result.stderr


def suite(binary, seed, autocrlf):
    with tempfile.TemporaryDirectory(prefix="nomder bootstrap ") as tmp:
        root = Path(tmp)
        env = {
            **os.environ,
            "GIT_CONFIG_COUNT": "2",
            "GIT_CONFIG_KEY_0": f"url.{seed.as_uri()}.insteadOf",
            "GIT_CONFIG_VALUE_0": "https://github.com/anomalyco/rune.git",
            "GIT_CONFIG_KEY_1": "core.autocrlf",
            "GIT_CONFIG_VALUE_1": autocrlf,
        }
        for name in ("bootstrap.sh", "bootstrap.ps1"):
            shutil.copyfile(ROOT / name, root / name)
        shutil.copytree(ROOT / "patches", root / "patches")
        repo = root / "deps/rune"
        bidi = repo / FILE
        cmd = (["bash", "bootstrap.sh", "--prepare-only"] if binary == "bash" else
               ["pwsh", "-NoProfile", "-NonInteractive", "-File", "bootstrap.ps1", "-PrepareOnly"])

        def git(*args):
            return call(["git", *args], cwd=repo, env=env)[0]

        def bootstrap(ok=True):
            return call(cmd, cwd=root, env=env, ok=ok)

        def expect_preserved():
            before = hashlib.sha256(bidi.read_bytes()).hexdigest()
            status = git("status", "--porcelain=v1", "--untracked-files=all")
            _, err = bootstrap(ok=False)
            assert "refusing to overwrite local work" in err, err
            assert status == git("status", "--porcelain=v1", "--untracked-files=all")
            assert before == hashlib.sha256(bidi.read_bytes()).hexdigest()

        bootstrap()
        assert git("rev-parse", "HEAD") == PIN
        assert git("hash-object", f"--path={FILE}", FILE) == PATCHED
        stamp = bidi.stat().st_mtime_ns
        bytes0 = bidi.read_bytes()
        bootstrap()
        assert bidi.stat().st_mtime_ns == stamp
        assert bidi.read_bytes() == bytes0

        # Refuse an unrelated addition, tracked staged flags, and drift outside
        # the exact hunk in the same file (reverse-apply alone misses this).
        (repo/"unrelated").write_text("local changes")
        expect_preserved()
        (repo/"unrelated").unlink()

        git("add", FILE)
        expect_preserved()
        git("restore", "--staged", "--", FILE)

        bidi.write_bytes(bytes0 + b"\n// user edit outside the patch\n")
        expect_preserved()

        # An older pristine Rune checkout is a supported path too.
        # Restoring here is only in the isolated test fixture.
        git("restore", "--", FILE)
        assert git("hash-object", f"--path={FILE}", FILE) == BASE
        bootstrap()
        assert git("hash-object", f"--path={FILE}", FILE) == PATCHED
        assert git("status", "--porcelain=v1", "--untracked-files=all") == f" M {FILE}"
        print(f"{binary} autocrlf={autocrlf}: first pass, repeat, dirty, staged, untracked, old checkout passed")


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("--rune-source", required=True, type=Path)
    p.add_argument("--powershell", action="store_true")
    args = p.parse_args()
    seed = args.rune_source.resolve()
    assert call(["git", "rev-parse", "HEAD"], cwd=seed)[0] == PIN
    for name in ["bash", "pwsh"] if args.powershell else ["bash"]:
        for setting in ("false", "true"):
            suite(name, seed, setting)
