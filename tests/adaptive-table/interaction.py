#!/usr/bin/env python3
"""Exercise actual viewport resizing and horizontal input on synthetic fixtures."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess

from fixtures import CODE_TAIL, EXTREME_COUNT, EXTREME_TAIL, LAST_COLUMN, START, create
from replay import ends_in_view, observe, write


def capture(binary,icd,doc,style,root,events,times,state=None):
    root.mkdir()
    if state is None:
        state=root/"state"
        state.mkdir()
        (state/"preview-style-v1").write_text(f"nomder-preview-v1 {style}\n")
    write(root/"input.json",events)
    env=dict(os.environ,NOMDER_STATE_DIR=str(state),NOMDER_AUTO_SAVE="0",NOMDER_REMOTE_IMAGES="0",
             NOMDER_FILE_WATCH="0",RUNE_GPU_BACKEND="vulkan",WGPU_BACKEND="vulkan",RUNE_CPU_FIRST="off",
             VK_DRIVER_FILES=str(icd),VK_ICD_FILENAMES=str(icd),VK_LOADER_DEBUG="driver",LP_NUM_THREADS="2")
    base=root/"tree.json"
    png=root/"frame.png"
    cmd=[str(binary),*([str(doc)] if doc is not None else []),
         "--size","880x760","--scale","1","--theme","light","--fps","10","--realtime",
         "--script",str(root/"input.json"),"--tree",str(base),"--snap",str(png),
         "--tree-at",",".join(map(str,times)),"--at",str(times[-1])]
    with (root/"runner.log").open("wb") as log:
        subprocess.run(cmd,env=env,cwd=root,stdout=log,stderr=subprocess.STDOUT,timeout=120,check=True)
    trace=(root/"runner.log").read_text(errors="replace")
    assert 'Using "llvmpipe' in trace and "libvulkan_lvp.so" in trace and "CpuPainter" not in trace
    return [json.loads((root/f"tree.{i}.json").read_text())["elements"] for i in range(len(times))],png


def preview(nodes):
    return next(e for e in nodes if e.get("key")=="scroll-1")


def text_body(nodes,text):
    vp=preview(nodes)
    el=next((e for e in nodes if e["path"].startswith(vp["path"]+"/") and text in (e.get("text") or "")),None)
    assert el is not None,f"'{text}' is not mounted in the preview"
    return el,vp


def horizontal(args,root,style,name):
    delta=-4096 if name=="extreme-token" else -1050
    events=[{"t":.3,"type":"tap","key":"mode-split"},
            *({"t":1.5+i*.17,"type":"wheel","x":675,"y":200,"dx":delta,"dy":0}
              for i in range(9))]
    doc=(root/"fixtures"/(name+".md")).resolve()
    frames,png=capture(args.binary,args.icd,doc,style,root/(style+"-"+name),events,[1.3,3.3])
    needle={"many-columns":LAST_COLUMN,"extreme-token":EXTREME_TAIL}.get(name,CODE_TAIL)
    (a,av),(b,bv)=[text_body(f,needle) for f in frames]
    assert av["rect"]==bv["rect"],(av,bv)
    if name=="many-columns":
        assert not ends_in_view(a["rect"],av["rect"]),(a,av)
        assert ends_in_view(b["rect"],bv["rect"]),(b,bv)
    elif name=="extreme-token":
        # No font-specific digit measurements: require the actual far cell and
        # the final portion of the single-line token to enter the viewport.
        assert a["rect"][2]>5*av["rect"][2] and a["rect"][3]<35,(a["rect"],av["rect"])
        before,_=text_body(frames[0],EXTREME_COUNT)
        after,_=text_body(frames[1],EXTREME_COUNT)
        assert not ends_in_view(before["rect"],av["rect"]),(before,av)
        assert ends_in_view(after["rect"],bv["rect"]),(after,bv)
        assert b["rect"][0]+b["rect"][2]<=bv["rect"][0]+bv["rect"][2]+.75,(b["rect"],bv["rect"])
    else:
        assert a["rect"][2]>2*av["rect"][2] and a["rect"][3]<25,(a,av)
        assert b["rect"][2:]==a["rect"][2:],(a,b)
        assert b["rect"][0]+b["rect"][2]<=bv["rect"][0]+bv["rect"][2]+.75,(b,bv)
    assert abs(a["rect"][1]-b["rect"][1])<1.0,(a,b)
    assert a["rect"][0]-b["rect"][0]>100,(a,b)
    return {"marker_before":a["rect"],"marker_after":b["rect"],"pane":bv["rect"],"png_bytes":png.stat().st_size}


def resize(args,root,style,name):
    doc=(root/"fixtures"/(name+".md")).resolve()
    events=[{"t":.3,"type":"tap","key":"mode-split"},
            {"t":1.35,"type":"resize","dw":260,"dh":0,"dur":.35},
            {"t":2.25,"type":"resize","dw":-260,"dh":0,"dur":.35},
            {"t":3.15,"type":"drag","key":"split-1-handle","dx":90,"dy":0,"dur":.35}]
    frames,png=capture(args.binary,args.icd,doc,style,root/(style+"-resize-"+name),events,[1.2,2.1,3.0,4.0])
    narrow_a,wide,narrow_b,dragged=[preview(f)["rect"][2] for f in frames]
    assert wide>narrow_a+115 and abs(narrow_a-narrow_b)<2 and narrow_b>dragged+70,(narrow_a,wide,narrow_b,dragged)
    widths=[narrow_a,wide,narrow_b,dragged]
    # Do not treat a rect alone as evidence of visible reflow: final frame also needs image ink.
    final=observe(frames[-1],png,START,True,name=="windowed")
    assert final["wrap_gate_passed"],final
    return {"pane_widths":widths,"final_geometry":final}


def reading_anchor(args,root,style,name):
    if name=="anchor-windowed":
        marker="TABLE ANCHOR CENTRE"
        doc=root/"fixtures"/"windowed.md"
    else:
        marker="READING MARKER ZEPHYR"
        doc=root/"ordinary-anchor.md"
        base=(root/"fixtures"/"ordinary.md").read_text()
        filler=lambda start,end: "".join(
            f"\n## Reading section {i}\n\n"+"Filler line around the anchor. "*8+"\n"
            for i in range(start,end))
        # The target cannot already be visible before Find opens and scrolls.
        doc.write_text(base+filler(0,8)+f"\n## {marker}\n\n"+filler(8,25),encoding="utf-8")
    source=doc.read_bytes()
    assert source.lower().count(marker.lower().encode())==1,"query must uniquely identify the far target"
    digest=hashlib.sha256(source).hexdigest()
    events=[{"t":.3,"type":"tap","key":"mode-split"},
            {"t":.7,"type":"key","name":"f","cmd":True},
            {"t":.9,"type":"type","text":marker,"every":.01},
            {"t":1.35,"type":"tap","key":"next"},
            {"t":1.62,"type":"tap","key":"close-find"},
            {"t":1.95,"type":"resize","dw":260,"dh":0,"dur":.35},
            {"t":2.8,"type":"resize","dw":-260,"dh":0,"dur":.35}]
    frames,png=capture(args.binary,args.icd,doc,style,root/(style+"-"+name),events,[1.8,2.62,3.6])
    if name=="anchor-windowed":
        assert any("/vblocks/" in e.get("path","") for e in frames[0])
    first=next((e for e in frames[0] if e.get("key")=="heading-1-0"),None)
    assert first is None or first["rect"][1]<preview(frames[0])["rect"][1], "the original viewport never moved"
    rows=[]
    for frame in frames:
        own,scope=text_body(frame,marker)
        assert ends_in_view(own["rect"],scope["rect"]),(own,scope)
        rows.append({"pane":scope["rect"],"anchor":own["rect"]})
    assert rows[1]["pane"][2]>rows[0]["pane"][2]+115
    assert abs(rows[0]["pane"][2]-rows[2]["pane"][2])<2
    assert hashlib.sha256(doc.read_bytes()).hexdigest()==digest
    assert png.stat().st_size>0
    return {"marker":marker,"frames":rows}


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("output",type=Path)
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--icd",type=Path,required=True)
    p.add_argument("--style",choices=["nomder","github","both"],default="both")
    p.add_argument("--scenario",choices=["code","code-with-table","many-columns","extreme-token","ordinary","windowed","anchor-ordinary","anchor-windowed","all"],default="all")
    args=p.parse_args()
    args.binary,args.icd=args.binary.resolve(),args.icd.resolve()
    root=args.output.resolve()
    root.mkdir(mode=0o700)
    manifest=create(root/"fixtures")
    cases=["code","code-with-table","many-columns","extreme-token","ordinary","windowed","anchor-ordinary","anchor-windowed"] if args.scenario=="all" else [args.scenario]
    styles=["nomder","github"] if args.style=="both" else [args.style]
    rows=[]
    for style in styles:
        for case in cases:
            check=horizontal if case in ("code","code-with-table","many-columns","extreme-token") else reading_anchor if case.startswith("anchor-") else resize
            try: row={"style":style,"case":case,"result":"pass",**check(args,root,style,case)}
            except Exception as e: row={"style":style,"case":case,"result":"failure","detail":str(e)[:1800]}
            rows.append(row)
            print(row,flush=True)
    for name,meta in manifest.items():
        assert hashlib.sha256((root/"fixtures"/name).read_bytes()).hexdigest()==meta["sha256"]
    write(root/"summary.json",rows)
    return int(any(r["result"]!="pass" for r in rows))

if __name__=="__main__":
    raise SystemExit(main())
