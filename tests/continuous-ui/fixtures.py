"""Byte-exact local fixtures for experimental continuous Markdown UI tests (no GUI used here)."""
import argparse
from hashlib import file_digest
import json
from pathlib import Path

PAGE = 32 * 1024
SIZE = 18 * 1024 * 1024 + 37
CODE_START = 24 * 1024
SEAM = CODE_START + PAGE
CONTROL_BYTES = 160
PHRASE = b"A plain document sentence contains stable local reader text. "


def digest(path):
    with path.open("rb") as file:
        return file_digest(file,"sha256").hexdigest()


def plain(size, paragraph=True):
    suffix=b"\n\n" if paragraph else b"\n"
    assert size>=len(suffix)+1
    n=size-len(suffix)
    return (PHRASE*((n+len(PHRASE)-1)//len(PHRASE)))[:n]+suffix


def fill_to(file, end, block=8192):
    remaining=end-file.tell()
    assert remaining>=3
    while remaining>block:
        n=block if remaining-block>=3 else block-3
        file.write(plain(n))
        remaining-=n
    file.write(plain(remaining))


def one(path, flavor, compatible):
    assert flavor in ("ALPHA","BRAVO")
    marks={k:f"ORCHARD {flavor} {k}" for k in ("FIRST","FENCE","LEFT","RIGHT","TABLE","FINAL")}
    offs={}
    with path.open("xb") as f:
        def mark(label, prefix=b"", suffix=b"\n"):
            f.write(prefix)
            offs[label]=f.tell()
            f.write(marks[label].encode()+suffix)
        mark("FIRST",b"# ",b"\n\n")
        f.write(b"A plain introduction should stay readable while the background task waits.\n\n")
        fill_to(f,CODE_START,block=1400)
        f.write(b"````text\n")
        mark("FENCE")
        # Fixture deliberately provides zero blank lines inside this long fence. Both
        # marker lines surround the exact newline at the second physical page boundary.
        count=SEAM-f.tell()-len(marks["LEFT"].encode())-1
        while count>80:
            n=73
            f.write(plain(n,paragraph=False))
            count-=n
        f.write(plain(count,paragraph=False))
        mark("LEFT")
        assert f.tell()==SEAM
        mark("RIGHT")
        f.write(plain(300,paragraph=False))
        f.write(b"````\n\n")
        f.write(b"| Left | Right |\n| --- | --- |\n| ")
        mark("TABLE",suffix=b" | Cell body |\n\n")
        f.write(b"- Short item one.\n- Short item two.\n\n")
        final=b"# "+marks["FINAL"].encode()+b"\n\n"
        fill_to(f,SIZE-len(final)-CONTROL_BYTES)
        if compatible:
            f.write(plain(CONTROL_BYTES))
        else:
            outside=b"[late documented reference]: ./local-not-opened.md\n\n"
            f.write(outside)
            f.write(plain(CONTROL_BYTES-len(outside)))
        mark("FINAL",b"# ",b"\n\n")
        assert f.tell()==SIZE
    info={"name":path.name,"bytes":path.stat().st_size,"sha256":digest(path),"markers":marks,"offsets":offs,
          "expected_compatibility":not compatible,"expected_old_cuts":[CODE_START,SEAM],
          "same_size_reload_family":"ORCHARD"}
    check_one(path,info)
    return info


def old_cut_ascii(path, start):
    """Check the fixture's first two cuts; intentionally reject non-ASCII/CR here.
    This is a fixture construction assertion, not an alternate production parser."""
    with path.open("rb") as f:
        f.seek(start)
        raw=f.read(PAGE+1)
    assert len(raw)==PAGE+1 and raw.isascii() and b"\r" not in raw
    latter=raw[PAGE//2:PAGE]
    paragraph=latter.rfind(b"\n\n")
    newline=latter.rfind(b"\n")
    return start+PAGE//2+paragraph+2 if paragraph>=0 else (
        start+PAGE//2+newline+1 if newline>=0 else start+PAGE)


def check_one(path, manifest):
    assert path.stat().st_size==SIZE and manifest["bytes"]==SIZE and SIZE>16*1024*1024
    if hasattr(path.stat(),"st_blocks"):
        assert path.stat().st_blocks*512>=SIZE, "fixture unexpectedly sparse"
    assert digest(path)==manifest["sha256"]
    first=old_cut_ascii(path,0)
    assert [first,old_cut_ascii(path,first)]==manifest["expected_old_cuts"]
    assert manifest["offsets"]["LEFT"]<SEAM==manifest["offsets"]["RIGHT"]
    with path.open("rb") as f:
        for name, offset in manifest["offsets"].items():
            f.seek(offset)
            token=manifest["markers"][name].encode()
            assert f.read(len(token))==token


def create(folder):
    folder.mkdir(mode=0o700)
    paths={
        "initial":one(folder/"continuous-initial.md","ALPHA",True),
        "replacement":one(folder/"continuous-replacement.md","BRAVO",True),
        "compatibility":one(folder/"continuous-compatibility.md","ALPHA",False),
    }
    assert len({v["sha256"] for v in paths.values()})==3
    assert len({v["bytes"] for v in paths.values()})==1
    assert len({tuple(v["offsets"].values()) for v in paths.values()})==1
    (folder/"manifest.json").write_text(json.dumps(paths,indent=2)+"\n")
    return paths


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("new_fixture_folder",type=Path)
    arg=p.parse_args()
    manifest=create(arg.new_fixture_folder)
    print(json.dumps(manifest,indent=2))
