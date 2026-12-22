#!/usr/bin/env python3
"""Experimental real-wheel anchor control separate from Find."""
from pathlib import Path
import argparse,hashlib,json

from interaction import capture,preview,text_body
from replay import ends_in_view,write

def run(a,style,root):
    controls={"ordinary":"Preserve Reading Anchor","windowed":"VIRTUAL ROW 025"}
    name=a.case
    filename=(a.fixture_root/"fixtures"/f"{name}.md").resolve()
    if name=="ordinary":
        # Ordinary fixture is too short to scroll; append bounded filler without
        # changing the original target's geometry.  Avoid a Find request entirely.
        original=filename.read_bytes()
        f=root/"ordinary-scroll.md"
        f.write_bytes(original+("\n"+("just a filler line remaining below the anchor. "*19)+"\n\n").encode()*16)
        filename=f
    prior=a.fixture_root/f"{name}-{style}-split"/"tree.json"
    marker=controls[name]
    initial=json.loads(prior.read_text())["elements"]
    before,vp=text_body(initial,marker)
    y=before["rect"][1]
    height=vp["rect"][3]
    offset=max(145,y-vp["rect"][1]-.50*height)
    duration=.04  # settled width transitions; the long animated resize was a separate pass
    events=[{"t":.3,"type":"tap","key":"mode-split"},
            *({"t":.9+.15*j,"type":"wheel","x":675,"y":480,"dx":0,"dy":-offset/3} for j in range(3)),
            {"t":2.15,"type":"resize","dw":260,"dh":0,"dur":duration},
            {"t":2.95,"type":"resize","dw":-260,"dh":0,"dur":duration}]
    digest=hashlib.sha256(filename.read_bytes()).hexdigest()
    frames,png=capture(a.binary,a.icd,filename,style,root/f"{name}-{style}",events,[1.9,2.7,3.7])
    measured=[]
    for tree in frames:
        marker_node,pane=text_body(tree,marker)
        relative=marker_node["rect"][1]-pane["rect"][1]
        measured.append(dict(marker=marker_node["rect"],pane=pane["rect"],relative_y=relative,
                             on_screen=ends_in_view(marker_node["rect"],pane["rect"])))
    first=next((e for e in frames[0] if e.get("key")=="heading-1-0"),None)
    scrolled=first is None or first["rect"][1]<vp["rect"][1]
    assert hashlib.sha256(filename.read_bytes()).hexdigest()==digest
    return dict(style=style,case=name,source_unchanged=True,scrolled=scrolled,
                checks=measured,result="pass" if scrolled and all(f["on_screen"] for f in measured) else "not-preserved")

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("output",type=Path)
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--icd",type=Path,required=True)
    p.add_argument("--fixture-root",type=Path,required=True,help="same binary's successfully captured static replays")
    p.add_argument("--style",choices=("nomder","github"),default="nomder")
    p.add_argument("--case",choices=("ordinary","windowed"),default="windowed")
    a=p.parse_args()
    for name in ("output","binary","icd","fixture_root"):
        setattr(a,name,getattr(a,name).resolve())
    a.output.mkdir(mode=0o700)
    m=run(a,a.style,a.output)
    write(a.output/"summary.json",m)
    print(json.dumps(m,ensure_ascii=False),flush=True)
    raise SystemExit(m["result"]!="pass")


if __name__=="__main__":
    main()
