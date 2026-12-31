"""Exercise the real pinned patch offline with isolated Rune checkouts.
Requires the pinned Rune Git checkout. With --powershell also runs the same
matrix under pwsh. Does not build Nomder or write to the supplied checkout.
"""
import argparse
from collections import Counter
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
TABLE_LOCK = ROOT / "patches/rune-table-structure.lock"
TABLE_LAYER = {p: (before, after) for p, before, after in
               (row.split("\t") for row in TABLE_LOCK.read_text().splitlines())}
TABLE_PATCH = ROOT / "patches/rune-table-structure.patch"
NEW_TABLE = {p for p, (before, _) in TABLE_LAYER.items() if before == "absent"}
FINAL = {p: sha for _, p, _, sha in FILES} | {p: sha for p, (_, sha) in TABLE_LAYER.items()}
# Issue 130: follow-up renderer patch keeps every Preview table row empty cell mounted.
FINAL["crates/rune-kit-core/src/markdown/table.rs"] = "b00fbeb5d96ee74942e459d380f6c1720718b246"
BORDER_PATCH = ROOT / "patches/rune-preview-table-borders.patch"
for row in (ROOT / "patches/rune-preview-table-borders.lock").read_text().splitlines():
    border_path, _, border_after = row.split("	")
    FINAL[border_path] = border_after
FIND_HIGHLIGHT_PATCH = ROOT / "patches/rune-find-highlight-index.patch"
for row in (ROOT / "patches/rune-find-highlight-index.lock").read_text().splitlines():
    find_path, _, find_after = row.split("\t")
    FINAL[find_path] = find_after
# Issue 162: placement identity is applied over the windowed Markdown rows.
FINAL["crates/rune-kit-core/src/markdown/render/blocks/window.rs"] = "223f88877e6b0ee5d212695aa0564030d6132537"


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
                    for path in FINAL if (repo / path).is_file()}
            return git("status", "--porcelain=v1", "--untracked-files=all"), sums

        def expect_preserved():
            before = state()
            _, err = bootstrap(ok=False)
            # PowerShell may wrap errors across differently sized native consoles.
            message = " ".join(line.partition("|")[2].strip() if "|" in line else line
                               for line in err.splitlines())
            assert "Unexpected Rune checkout" in message and "refusing to overwrite" in message, err
            assert state() == before

        def assert_complete():
            assert git("rev-parse", "HEAD") == PIN
            for path, patched in FINAL.items():
                assert git("hash-object", f"--path={path}", path) == patched
            assert git("status", "--porcelain=v1", "--untracked-files=all") == "\n".join(
                sorted(f'{"??" if path in NEW_TABLE else " M"} {path}' for path in FINAL)
            )

        def remove_overlay():
            # Standalone old base patch tests must not leave the final overlay
            # on a deliberately incomplete prerequisite.
            git("apply", "--reverse", "--ignore-space-change", str(FIND_HIGHLIGHT_PATCH))
            git("apply", "--reverse", "--ignore-space-change", str(BORDER_PATCH))
            git("apply", "--reverse", "--ignore-space-change", str(TABLE_PATCH))

        bootstrap()
        assert_complete()
        files = {path: ((repo / path).read_bytes(), (repo / path).stat().st_mtime_ns)
                 for path in FINAL if (repo / path).is_file()}
        bootstrap()
        for path, (data, stamp) in files.items():
            assert (repo / path).read_bytes() == data
            assert (repo / path).stat().st_mtime_ns == stamp

        # Upgrade an exact old complete dependency and reject partial, dirty or
        # staged new Find overlay blobs without modifying any working file.
        git("apply", "--reverse", "--ignore-space-change", str(FIND_HIGHLIGHT_PATCH))
        bootstrap()
        assert_complete()
        for find_path in ("crates/rune-kit-core/src/markdown.rs",
                          "crates/rune-kit-core/src/markdown/highlight.rs"):
            saved = (repo / find_path).read_bytes()
            git("apply", "--reverse", "--ignore-space-change", f"--include={find_path}", str(FIND_HIGHLIGHT_PATCH))
            expect_preserved()
            (repo / find_path).write_bytes(saved + b"\n// unrelated Find edit\n")
            expect_preserved()
            (repo / find_path).write_bytes(saved)
            git("add", find_path)
            expect_preserved()
            git("restore", "--staged", "--", find_path)

        # Upgrade the previous release and reject partial or locally edited borders.
        git("apply", "--reverse", "--ignore-space-change", str(BORDER_PATCH))
        bootstrap()
        assert_complete()
        for border_path in ("crates/rune-kit-core/src/markdown/table.rs",
                            "crates/rune-kit-core/src/markdown/table/rows.rs"):
            saved = (repo / border_path).read_bytes()
            git("apply", "--reverse", "--ignore-space-change", f"--include={border_path}", str(BORDER_PATCH))
            expect_preserved()
            (repo / border_path).write_bytes(saved + bytes([10]) + b'// local border edit' + bytes([10]))
            expect_preserved()
            (repo / border_path).write_bytes(saved)
        border_rows = "crates/rune-kit-core/src/markdown/table/rows.rs"
        git("add", border_rows)
        expect_preserved()
        git("restore", "--staged", "--", border_rows)

        # The previous verified Find blob is an independent upgrade, including
        # an already-patched table overlay. Only that exact blob is accepted.
        git("apply", "--reverse", "--ignore-space-change", str(ROOT / "patches/rune-verified-preview-find-incremental-upgrade.patch"))
        bootstrap()
        assert_complete()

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
        remove_overlay()
        find_paths = [path for patch, path, _, _ in FILES if patch != BIDI_PATCH]
        git("restore", "--", *find_paths)
        assert git("status", "--porcelain=v1", "--untracked-files=all") == f" M {BIDI}"
        stamp = (repo/BIDI).stat().st_mtime_ns
        bootstrap()
        assert_complete()
        assert (repo/BIDI).stat().st_mtime_ns == stamp

        # Choose a genuine multi-file piece: the current Find piece at the
        # head of find_paths is a singleton, so removing it is a legal upgrade.
        remove_overlay()
        path_counts = Counter(patch for patch, *_ in FILES)
        partial = next(path for patch, path, _, _ in FILES if path_counts[patch] > 1)
        git("restore", "--", partial)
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
