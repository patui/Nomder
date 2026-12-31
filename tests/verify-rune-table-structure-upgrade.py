#!/usr/bin/env python3
"""Offline preparation/rejection suite for the real T1b Rune overlay.
No build. Supply a local Rune repository with the pinned object. --powershell
also runs the same matrix on PowerShell, including core.autocrlf=true.
"""
import argparse
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
RELEASED = "59cc412bfe20394a3b5108b268263c0aa0ba5cae"
PIN, *BASE_ROWS = (ROOT / "patches/rune.lock").read_text().splitlines()
BASE = {p: end for _, p, _, end in (line.split("\t") for line in BASE_ROWS)}
LOCK = ROOT / "patches/rune-table-structure.lock"
OVERLAY = {p: (before, after) for p, before, after in
           (line.split("\t") for line in LOCK.read_text().splitlines())}
ADDED, = [p for p, (start, _) in OVERLAY.items() if start == "absent"]
FINAL = BASE | {p: end for p, (_, end) in OVERLAY.items()}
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
ENGINE = {
    "bash": ["bash", "bootstrap.sh", "--prepare-only"],
    "pwsh": ["pwsh", "-NoProfile", "-NonInteractive", "-File", "bootstrap.ps1", "-PrepareOnly"],
}


def run(*args, cwd, input=None):
    return subprocess.run(args, cwd=cwd, input=input, check=True, capture_output=True).stdout


def verify(seed, engine, autocrlf, verifier):
    with tempfile.TemporaryDirectory(prefix="nomder table overlay ") as td:
        box = Path(td)
        repo = box / "deps/rune"
        repo.parent.mkdir()
        run("git", "clone", "--quiet", "--shared", "--no-checkout", str(seed), str(repo), cwd=box)
        for name in ("bootstrap.sh", "bootstrap.ps1"):
            shutil.copyfile(ROOT / name, box / name)
        shutil.copytree(ROOT / "patches", box / "patches")
        overlay = box / "patches/rune-table-structure.patch"
        # Read only the actual lock paths + upstream Git attributes and ignores.
        # Preserves pinned commit/index semantics without a second full worktree.
        def git(*args, input=None):
            return run("git", *args, cwd=repo, input=input)

        git("config", "core.autocrlf", autocrlf)
        attrs = [entry for entry in git("ls-tree", "--full-tree", "-r", "--name-only", PIN)
                 .decode().splitlines() if Path(entry).name in (".gitattributes", ".gitignore")]
        sparse = "".join(f"/{p}\n" for p in [*FINAL, *attrs]).encode()
        git("sparse-checkout", "set", "--no-cone", "--stdin", input=sparse)
        additional = repo / ADDED
        foreign = repo / "foreign-local-test"
        status = lambda: git("status", "--porcelain=v1", "--untracked-files=all")

        def reset():
            git("checkout", "-q", "-f", "--detach", PIN)
            if additional.is_symlink() or additional.is_file():
                additional.unlink()
            assert not status(), status()

        def snap():
            files = {}
            for p in [*FINAL, foreign.name]:
                f = repo / p
                if f.is_symlink():
                    files[p] = ("link", os.readlink(f))
                elif f.is_file():
                    files[p] = (f.read_bytes(), f.stat().st_mtime_ns)
                elif f.is_dir():
                    files[p] = ("directory", f.stat().st_mtime_ns)
            return git("rev-parse", "HEAD"), git("ls-files", "--stage"), status(), files

        def prepare(error=None, *, build_check=None):
            cmd, cwd, env = ENGINE[engine], box, None
            if build_check is not None:
                cwd = box / "crates/nomder-app"
                out = cwd / "verify-out"
                out.mkdir(parents=True, exist_ok=True)
                env = dict(os.environ, CARGO_CFG_TARGET_OS="linux", CARGO_CFG_TARGET_ENV="gnu", OUT_DIR=str(out))
                cmd = [str(build_check)]
            result = subprocess.run(cmd, cwd=cwd, env=env, capture_output=True, text=True)
            if error is None:
                assert result.returncode == 0, result
            else:
                # PowerShell's console ErrorView may wrap the actual exception
                # adding a renderer margin on each line. Keep words, not margins.
                message = " ".join(line.partition("|")[2].strip() if "|" in line else line
                                   for line in result.stderr.splitlines())
                assert result.returncode != 0 and error in message, result

        def verify_build(ok):
            if verifier is not None:
                prepare(None if ok else "Nomder's Rune patches are missing or different", build_check=verifier)

        def reject(label, error):
            before = snap()
            prepare(error)
            verify_build(False)
            assert snap() == before, label
            print(f"{engine} autocrlf={autocrlf}: PASS {label}", flush=True)

        def hashes(expected):
            for p, sha in expected.items():
                actual = git("hash-object", f"--path={p}", p).decode().strip()
                assert actual == sha, (p, actual, sha)

        def complete():
            assert git("rev-parse", "HEAD").decode().strip() == PIN
            hashes(FINAL)
            assert status().decode().splitlines() == sorted(
                f'{"??" if p == ADDED else " M"} {p}' for p in FINAL
            )
            verify_build(True)

        def install_released():
            for name in ("bootstrap.sh", "bootstrap.ps1"):
                old = run("git", "show", f"{RELEASED}:{name}", cwd=ROOT)
                (box / name).write_bytes(old)
            prepare()
            hashes(BASE)
            assert not additional.exists() and not additional.is_symlink()
            for name in ("bootstrap.sh", "bootstrap.ps1"):
                shutil.copyfile(ROOT / name, box / name)

        def apply_subset(p):
            git("apply", "--ignore-space-change", f"--include={p}", str(overlay))

        reset()
        verify_build(False)
        prepare()
        complete()
        final_bytes = additional.read_bytes()
        before = snap()
        prepare()
        complete()
        assert snap() == before
        print(f"{engine} autocrlf={autocrlf}: PASS pristine + idempotent repeat", flush=True)

        reset()
        install_released()
        verify_build(False)
        previous = snap()[3]
        prepare()
        complete()
        assert additional.read_bytes() == final_bytes
        migrated = snap()[3]
        # Issue 130 intentionally upgrades the table renderer blob during migration.
        assert all(migrated[p] == previous[p] for p in BASE if p not in OVERLAY and p not in ('crates/rune-kit-core/src/markdown/table.rs', 'crates/rune-kit-core/src/markdown/table/rows.rs', 'crates/rune-kit-core/src/markdown/render/blocks/window.rs'))
        print(f"{engine} autocrlf={autocrlf}: PASS actual 59cc412 migrate, untouched 29 prerequisite paths", flush=True)

        git("add", "--", ADDED)
        reject("exact but staged new source", "unexpected tracked or staged new table source")
        git("restore", "--staged", "--", ADDED)
        git("add", "-N", "--", ADDED)
        reject("intent-to-add new source", "unexpected tracked or staged new table source")
        git("restore", "--staged", "--", ADDED)
        staged = next(p for p in OVERLAY if p != ADDED)
        git("add", "--", staged)
        reject("exact but staged tracked source", "unexpected staged")
        git("restore", "--staged", "--", staged)

        foreign.write_bytes(b"Do not modify this unknown file.\n")
        reject("foreign untracked alongside exact new source", "unexpected staged")
        foreign.unlink()
        additional.unlink()
        reject("complete tracked postimages without the added source", "only part of the table overlay")

        reset()
        install_released()
        additional.write_bytes(b"Do not overwrite local table work.\r\n")
        reject("foreign bytes at new source path", "modified table source")
        additional.unlink()
        additional.mkdir()
        reject("directory at new source path", "non-regular table source")
        additional.rmdir()
        if os.name != "nt":
            additional.symlink_to("does-not-exist")
            reject("dangling symlink at new source path", "non-regular table source")
            additional.unlink()
        additional.write_bytes(final_bytes)
        reject("only the exact new untracked source", "only part of the table overlay")
        additional.unlink()
        apply_subset(staged)
        reject("only one exact tracked postimage", "only part of the table overlay")
        git("apply", "-R", "--ignore-space-change", f"--include={staged}", str(overlay))

        exclude = repo / ".git/info/exclude"
        exclude.write_bytes(exclude.read_bytes() + f"\n/{ADDED}\n".encode())
        reject("ignored new source, even absent", "ignored new table source")
        additional.write_bytes(final_bytes)
        reject("ignored exact new source cannot satisfy lock", "ignored new table source")
        additional.unlink()
        exclude.write_bytes(exclude.read_bytes().removesuffix(f"\n/{ADDED}\n".encode()))
        prepare()
        unaffected = next(p for p in BASE if p not in OVERLAY)
        git("restore", "--", unaffected)
        reject("full table overlay with missing prerequisite", "table overlay with incomplete prerequisite")
        reset()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--rune-source", required=True, type=Path)
    parser.add_argument("--powershell", action="store_true")
    parser.add_argument("--build-verifier", type=Path, help="optional separately compiled build.rs executable")
    args = parser.parse_args()
    seed = args.rune_source.resolve()
    verifier = args.build_verifier.resolve() if args.build_verifier else None
    assert run("git", "cat-file", "-t", PIN, cwd=seed) == b"commit\n"
    for engine in ENGINE if args.powershell else ("bash",):
        for mode in ("false", "true"):
            verify(seed, engine, mode, verifier)
