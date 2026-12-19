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
PIN, *ROWS = (ROOT / "patches/rune.lock").read_text().splitlines()
FILES = [entry.split("\t") for entry in ROWS]
BIDI_PATCH, BIDI, _, _ = FILES[0]
assert len(FILES) >= 3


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
        cmd = (["bash", "bootstrap.sh", "--prepare-only"] if binary == "bash" else
               ["pwsh", "-NoProfile", "-NonInteractive", "-File", "bootstrap.ps1", "-PrepareOnly"])

        def git(*args):
            return call(["git", *args], cwd=repo, env=env)[0]

        def bootstrap(ok=True):
            return call(cmd, cwd=root, env=env, ok=ok)

        def state():
            sums = {(repo / path): hashlib.sha256((repo / path).read_bytes()).hexdigest()
                    for _, path, _, _ in FILES}
            return git("status", "--porcelain=v1", "--untracked-files=all"), sums

        def expect_preserved():
            before = state()
            _, err = bootstrap(ok=False)
            # PowerShell may wrap errors across differently sized native consoles.
            assert "Unexpected Rune checkout" in err and "refusing to overwrite" in err, err
            assert state() == before

        def assert_complete():
            assert git("rev-parse", "HEAD") == PIN
            for _, path, _base, patched in FILES:
                assert git("hash-object", f"--path={path}", path) == patched
            assert git("status", "--porcelain=v1", "--untracked-files=all") == "\n".join(
                sorted(f" M {path}" for _, path, _, _ in FILES)
            )

        bootstrap()
        assert_complete()
        files = {path: ((repo / path).read_bytes(), (repo / path).stat().st_mtime_ns)
                 for _, path, _, _ in FILES}
        bootstrap()
        for path, (data, stamp) in files.items():
            assert (repo / path).read_bytes() == data
            assert (repo / path).stat().st_mtime_ns == stamp

        # Unrelated additions, staged hashes and subtle unrelated modifications
        # in the same tracked source remain protected.
        (repo/"unrelated").write_text("local changes")
        expect_preserved()
        (repo/"unrelated").unlink()

        git("add", BIDI)
        expect_preserved()
        git("restore", "--staged", "--", BIDI)

        (repo/BIDI).write_bytes(files[BIDI][0] + b"\n// user edit outside the patch\n")
        expect_preserved()
        (repo/BIDI).write_bytes(files[BIDI][0])

        # A complete Bidi-only install upgrades without rewriting Bidi.
        find_paths = [path for patch, path, _, _ in FILES if patch != BIDI_PATCH]
        git("restore", "--", *find_paths)
        assert git("status", "--porcelain=v1", "--untracked-files=all") == f" M {BIDI}"
        stamp = (repo/BIDI).stat().st_mtime_ns
        bootstrap()
        assert_complete()
        assert (repo/BIDI).stat().st_mtime_ns == stamp

        # Mixed state inside one multi-file patch is not a known old release.
        git("restore", "--", find_paths[0])
        expect_preserved()

        # Released pin pristine again, including both needed patches.
        git("restore", "--", *(part[1] for part in FILES))
        for _, path, base, _ in FILES:
            assert git("hash-object", f"--path={path}", path) == base
        bootstrap()
        assert_complete()
        print(f"{binary} autocrlf={autocrlf}: clean, repeat, dirty, staged, untracked, Bidi-only upgrade, partial refusal passed")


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
