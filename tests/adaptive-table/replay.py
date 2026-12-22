#!/usr/bin/env python3
"""Small, opt-in real-frame red check for ordinary/URL table wrapping; not a timer."""
import argparse
import hashlib
import json
import math
import os
import re
from pathlib import Path
import subprocess

from fixtures import START, TOKEN_URL, create


def write(path,obj):
    path.write_text(json.dumps(obj,ensure_ascii=False,indent=2)+"\n",encoding="utf-8")


def resize_probe(binary,icd,fixture,style,output,width,height,split,zoom=100):
    output.mkdir(mode=0o700)
    state=output/"state"
    state.mkdir()
    (state/"preview-style-v1").write_text(f"nomder-preview-v1 {style}\n")
    (state/"appearance-v1").write_text(f"nomder-appearance-v1\n13\n{zoom}\n\n\n")
    script=output/"events.json"
    write(script,[{"t":.3,"type":"tap","key":"mode-split"}] if split else [])
    tree=output/"tree.json"
    png=output/"frame.png"
    command=[str(binary),str(fixture),"--size",f"{width}x{height}","--scale","1",
             "--theme","light","--fps","10","--realtime","--script",str(script),
             "--tree",str(tree),"--snap",str(png),"--at","1.2"]
    env=dict(os.environ, NOMDER_STATE_DIR=str(state),NOMDER_AUTO_SAVE="0",NOMDER_REMOTE_IMAGES="0",
             NOMDER_FILE_WATCH="0",RUNE_GPU_BACKEND="vulkan",WGPU_BACKEND="vulkan",RUNE_CPU_FIRST="off",
             VK_DRIVER_FILES=str(icd),VK_ICD_FILENAMES=str(icd),VK_LOADER_DEBUG="driver",LP_NUM_THREADS="2")
    with (output/"runner.log").open("wb") as log:
        subprocess.run(command,env=env,cwd=output,stdout=log,stderr=subprocess.STDOUT,timeout=100,check=True)
    trace=(output/"runner.log").read_text(errors="replace")
    assert 'Using "llvmpipe' in trace and "libvulkan_lvp.so" in trace, "software Vulkan not proven"
    assert not any(msg in trace for msg in ("CpuPainter","no GPU adapter","GPU unavailable")), "unexpected fallback"
    assert png.stat().st_size>0
    return json.loads(tree.read_text())["elements"],png


def ink_bands(png,rect,scope):
    from PIL import Image
    x,y,w,h=rect
    sx,sy,sw,sh=scope
    with Image.open(png) as img:
        a=math.ceil(max(x+5,sx+1))
        b=math.ceil(max(y+3,sy+1))
        c=math.floor(min(x+w-5,sx+sw-1,img.width))
        d=math.floor(min(y+h-3,sy+sh-1,img.height))
        if c-a<10 or d-b<8:
            return 0
        pix=img.convert("RGB").load()
        rows=[sum((299*r+587*g+114*b1)<160000 for r,g,b1 in
                  (pix[px,py] for px in range(a,c)))>=6 for py in range(b,d)]
    return sum(ink and (i==0 or not rows[i-1]) for i,ink in enumerate(rows))


def ends_in_view(rect,scope):
    x,y,w,_=rect
    sx,sy,sw,sh=scope
    return x>=sx-.75 and x+w<=sx+sw+.75 and sy<=y<sy+sh


def observe(nodes,png,marker,narrow,windowed=False):
    visible=[e for e in nodes if e.get("opacity",1)>.5 and e.get("rect") and e.get("path")]
    preview=next(e for e in visible if e.get("key")=="scroll-1")
    scope=preview["rect"]
    if narrow:
        assert any("split-1" in e.get("path","") for e in visible), "split UI did not mount"
        assert 210<=scope[2]<=510, f"pane did not narrow: {scope}"
    isolates=dict.fromkeys(map(ord,"\u2066\u2067\u2068\u2069"))
    prose=next((e for e in visible if e["path"].startswith(preview["path"]+"/")
                and isinstance(e.get("text"),str) and marker in e["text"].translate(isolates)),None)
    assert prose is not None,"expected rendered cell payload missing (cannot use hidden source)"
    cells=[e for e in visible if e.get("role")=="cell"]
    parent=[e for e in cells if prose["path"].startswith(e["path"]+"/") or prose["path"]==e["path"]]
    assert parent,"no rendered table cell in the preview owns marker"
    assert ("/vblocks/" in prose["path"]) == windowed,prose["path"]
    description=max(parent,key=lambda e:len(e["path"]))
    assert description["path"].endswith("/c1"),description
    row=description["path"].rsplit("/",1)[0]
    amount=next(e for e in cells if e["path"]==row+"/c2")
    def row_family(path):
        return re.sub(r"/vr[0-9]+$", "", path.rsplit("/",1)[0])
    candidate_rows=[e for e in visible if e.get("role")=="row" and re.fullmatch(r"r[0-9]+",e["path"].rsplit("/",1)[-1]) and
                    e["path"]!=row and row_family(e["path"])==row_family(row)]
    assert candidate_rows, "short height control row absent"
    control=candidate_rows[0]
    bands=ink_bands(png,description["rect"],scope)
    metrics={"pane_rect":scope,"content_cell":description["rect"],"amount_cell":amount["rect"],
             "long_height":description["rect"][3],"short_height":control["rect"][3],"ink_bands":bands,
             "last_cell_visible":ends_in_view(amount["rect"],scope)}
    if narrow:
        metrics["wrap_gate_passed"]=(metrics["last_cell_visible"]
            and metrics["long_height"]>=metrics["short_height"]+8 and bands>=2)
    return metrics


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("output",type=Path)
    p.add_argument("--binary",type=Path)
    p.add_argument("--icd",type=Path)
    p.add_argument("--fixture-only",action="store_true")
    p.add_argument("--fixture",choices=["ordinary","url","windowed","both","all"],default="both")
    p.add_argument("--style",choices=["nomder","github","both"],default="both")
    p.add_argument("--require-wrap",action="store_true",help="return red if case has horizontal overflow or no visible reflow")
    p.add_argument("--build",help="exact source/profile/provenance")
    p.add_argument("--zoom",type=int,default=100,help="stored preview zoom used by the launched app")
    args=p.parse_args()
    if not args.fixture_only and not (args.binary and args.icd and args.build):
        p.error("actual capture needs an existing app binary, Vulkan ICD and exact build label")
    if not 75<=args.zoom<=200:
        p.error("Nomder preview zoom must be 75..200")
    out=args.output.resolve()
    out.mkdir(mode=0o700)
    manifest=create(out/"fixtures")
    if args.fixture_only:
        return
    styles=["nomder","github"] if args.style=="both" else [args.style]
    cases=["ordinary","url"] if args.fixture=="both" else [args.fixture]
    if args.fixture=="all":
        cases=["ordinary","url","windowed"]
    rows=[]
    for style in styles:
        for name in cases:
            doc=out/"fixtures"/f"{name}.md"
            marker=TOKEN_URL if name=="url" else START
            for narrower in [False,True]:
                mode="split" if narrower else "full"
                root=out/f"{name}-{style}-{mode}"
                nodes,png=resize_probe(args.binary.resolve(),args.icd.resolve(),doc,style,root,
                                       880 if narrower else 1280,760,narrower,args.zoom)
                m=observe(nodes,png,marker,narrower,name=="windowed")
                assert hashlib.sha256(doc.read_bytes()).hexdigest()==manifest[doc.name]["sha256"]
                row=dict(build=args.build,style=style,fixture=name,view=mode,zoom=args.zoom,original_unchanged=True,**m)
                write(root/"geometry.json",row)
                rows.append(row)
    write(out/"summary.json",{"renderer":"software Vulkan (not hardware)", "measurements":rows})
    for r in rows:
        if r["view"]=="split":
            print(r["style"],r["fixture"],"PASS" if r["wrap_gate_passed"] else "RED",r["long_height"],
                  r["short_height"],"visible ink bands",r["ink_bands"])
    return 1 if args.require_wrap and any(not r.get("wrap_gate_passed",True) for r in rows) else 0

if __name__=="__main__":
    raise SystemExit(main())
