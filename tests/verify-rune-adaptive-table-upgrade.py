#!/usr/bin/env python3
"""Replay the adaptive-table lock on pristine and released Rune blobs, offline."""
import argparse
import shutil
import subprocess
import tempfile
from pathlib import Path


def git(path, *args):
    return subprocess.check_output(["git", "-C", str(path), *args])


def prepare(folder, ok=True):
    r=subprocess.run(["bash","bootstrap.sh","--prepare-only"],cwd=folder,capture_output=True,text=True)
    if ok:
        assert r.returncode==0,(r.stdout,r.stderr)
    else:
        assert r.returncode!=0 and "refusing to overwrite local work" in r.stderr,r
    return r.stderr


def verify(rune, root):
    pin, *lines=(root/"patches/rune.lock").read_text().splitlines()
    assert git(rune,"rev-parse","HEAD").decode().strip()==pin
    base = {file: want for _, file, _, want in (line.split("\t") for line in lines)}
    table = {file: (before, after) for file, before, after in (
        line.split("\t") for line in (root/"patches/rune-table-structure.lock").read_text().splitlines()
    )}
    expected = base | {file: pair[1] for file, pair in table.items()}
    expected.update({file: after for file, _, after in (
        line.split(chr(9)) for line in (root/"patches/rune-preview-table-borders.lock").read_text().splitlines()
    )})
    expected.update({file: after for file, _, after in (
        line.split(chr(9)) for line in (root/"patches/rune-find-highlight-index.lock").read_text().splitlines()
    )})
    # Issue 162: placement identity is applied over the windowed Markdown rows.
    expected["crates/rune-kit-core/src/markdown/render/blocks/window.rs"] = "223f88877e6b0ee5d212695aa0564030d6132537"
    for file, want in expected.items():
        got=git(rune,"hash-object",f"--path={file}",file).decode().strip()
        assert got==want,(file,got,want)


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("rune",type=Path)
    p.add_argument("--previous",default="b541c29488f927bfd3fede3cfb98bce0764fbbe3")
    a=p.parse_args()
    root=Path(__file__).resolve().parents[1]
    rune_src=a.rune.resolve()
    pin=(root/"patches/rune.lock").read_text().splitlines()[0]
    cache="crates/rune-kit-core/src/markdown/cache.rs"
    old_lock=git(root,"show",a.previous+":patches/rune.lock").decode().splitlines()
    assert old_lock[0]==pin
    old_pieces=sorted({row.split("\t")[0] for row in old_lock[1:]})
    legacy_find="rune-verified-preview-find-dialect-upgrade.patch"
    with tempfile.TemporaryDirectory(prefix="nomder-rune-adaptive-") as td:
        box=Path(td)
        (box/"deps").mkdir()
        rune=box/"deps/rune"
        subprocess.run(["git","clone","-q","--shared",str(rune_src),str(rune)],check=True)
        def reset():
            for line in (root/"patches/rune-table-structure.lock").read_text().splitlines():
                file, before, _ = line.split("\t")
                if before == "absent":
                    (rune / file).unlink(missing_ok=True)
            git(rune,"checkout","--detach","--quiet",pin)
            git(rune,"reset","--hard","--quiet",pin)
            assert not git(rune,"status","--porcelain")
        def install_new():
            shutil.copyfile(root/"bootstrap.sh",box/"bootstrap.sh")
            shutil.copytree(root/"patches",box/"patches",dirs_exist_ok=True)
        def install_old():
            (box/"bootstrap.sh").write_bytes(git(root,"show",a.previous+":bootstrap.sh"))
            (box/"patches").mkdir(exist_ok=True)
            for file in [*old_pieces,legacy_find,"rune.lock"]:
                (box/"patches"/file).write_bytes(git(root,"show",a.previous+f":patches/{file}"))
        install_new()
        reset()
        prepare(box)
        verify(rune,root)
        pristine_output=git(rune,"diff","--binary","HEAD")
        prepare(box)
        assert git(rune,"diff","--binary","HEAD")==pristine_output
        print("PASS: pristine bootstrap and idempotent second prepare")
        for older_find in [False,True]:
            reset()
            install_old()
            prepare(box)
            if older_find:
                git(rune,"apply","-R",str(box/"patches"/legacy_find))
            install_new()
            prepare(box)
            verify(rune,root)
            assert git(rune,"diff","--binary","HEAD")==pristine_output
            print("PASS:", "old Find dialect and old cache" if older_find else "last released cache and current Find dialect")
        reset()
        install_old()
        prepare(box)
        install_new()
        with (rune/cache).open("a") as f: f.write("\n// Unknown checkout change.\n")
        unknown=git(rune,"diff","--binary","HEAD")
        assert "modified source" in prepare(box,False)
        assert git(rune,"diff","--binary","HEAD")==unknown
        print("PASS: unknown work refused without changing any source")
        reset()
        git(rune,"apply",str(root/"patches"/"rune-adaptive-tables.patch"))
        git(rune,"checkout","--","crates/rune-kit-core/src/markdown/style.rs")
        partially_applied=git(rune,"diff","--binary","HEAD")
        assert "only part" in prepare(box,False)
        assert git(rune,"diff","--binary","HEAD")==partially_applied
        print("PASS: partially applied new patch refused without modification")


if __name__=="__main__":
    main()
