#!/usr/bin/env python3
"""Opt-in Vulkan replay: table add/remove, mode toggling and restart."""
import argparse
import hashlib
import json
from pathlib import Path

from fixtures import START, files
from interaction import capture, preview, text_body
from replay import ends_in_view, observe, write


PROSE="Plain text without a table."
REMOVED="The table was replaced by ordinary prose."
LITERAL="A PIPE INSIDE A FENCE"


def table_cells(elements):
    scope=preview(elements)["path"]+"/"
    return [e for e in elements if e["path"].startswith(scope) and e.get("role")=="cell"]


def assert_wrapped_geometry(nodes,marker):
    el,view=text_body(nodes,marker)
    cs=table_cells(nodes)
    own=max((c for c in cs if el["path"].startswith(c["path"]+"/")),key=lambda c:len(c["path"]))
    path=own["path"].rsplit("/",1)[0]
    last=next(c for c in cs if c["path"]==path+"/c2")
    assert ends_in_view(last["rect"],view["rect"]),(last,view)
    assert own["rect"][3]>46,(own,view)
    return own["rect"],last["rect"]


def dynamic(args,root,style):
    doc=root/f"dynamic-{style}.md"
    source="# Dynamic Preview\n\n"+PROSE+"\n"
    replacement="# Dynamic Preview\n\n"+REMOVED+"\n"
    markdown=files()["ordinary.md"]
    doc.write_text(source,encoding="utf-8")
    events=[{"t":.3,"type":"tap","key":"mode-split"}]
    for t,repl in [(1.00,markdown),(2.10,replacement),(3.15,markdown)]:
        events += [{"t":t,"type":"tap","key":"input"},
                   {"t":t+.12,"type":"key","name":"a","cmd":True},
                   {"t":t+.26,"type":"paste","text":repl}]
    events += [{"t":4.18,"type":"tap","key":"mode-editor"},
               {"t":4.60,"type":"tap","key":"mode-split"}]
    trial=root/(style+"-dynamic")
    frames,png=capture(args.binary,args.icd,doc,style,trial,events,
                       [.83,1.8,2.95,3.98,4.44,4.53,5.28])
    assert len(table_cells(frames[0]))==len(table_cells(frames[2]))==0
    text_body(frames[0],PROSE)
    text_body(frames[2],REMOVED)
    for i in [1,3,6]:
        assert_wrapped_geometry(frames[i],START)
    # The paint tree can retain an exiting split pane during the fade. It
    # is not an active preview. Check the actual editor-only layout at the
    # same capture, rather than waiting longer or ignoring a live viewport.
    active=[e for e in frames[4] if not e.get("exiting",False)]
    work=next(e for e in active if e.get("key")=="workspace-panes")
    editors=[e for e in active if e.get("key")=="editor-scroll-1"]
    assert not any(e.get("key")=="scroll-1" for e in active),"a live preview remains in editor-only mode"
    assert len(editors)==1 and "/split-1/" not in editors[0]["path"],"the live source must have left split"
    editor=editors[0]
    assert abs(editor["rect"][2]-work["rect"][2])<=1., "editor-only source does not fill the workspace"
    assert any(e.get("key")=="input" and e.get("focused") and e["path"].startswith(editor["path"]+"/")
               for e in active), "editor-only source input did not keep focus"
    def has_preview(node):
        return node.get("key")=="scroll-1" or any(has_preview(c) for c in node.get("children",[]))
    a11y=json.loads((trial/"tree.4.json").read_text())["accessibility"]
    assert not has_preview(a11y),"preview remained interactive or accessible in editor-only mode"
    assert not any(e.get("key")=="scroll-1" for e in frames[5]),"an old preview remains after the transition"
    assert observe(frames[-1],png,START,True)["wrap_gate_passed"],"after restoring split display"
    assert doc.read_text(encoding="utf-8")==source,"temporary edits escaped into original"
    return {"narrow_cells":[len(table_cells(frames[i])) for i in [0,1,2,3,6]],"editor_only_full_width":True,
            "no_accessible_preview":True,"no_preview_after_transition":True,"original_unchanged":True}


def nested_and_restart(args,root,style):
    table=files()["ordinary.md"].split("\n\n")[1]
    assert table.startswith("|")
    doc=root/f"nested-{style}.md"
    markdown=("# Nested and literal tables\n\n"
              "```text\n| "+LITERAL+" | NOT A TABLE |\n| --- | --- |\n```\n\n"
              + "\n".join("> "+line for line in table.splitlines())+"\n\n"
              + "- Inside a list\n\n"+"\n".join("  "+line for line in table.replace(START,"LIST TABLE START").splitlines())+"\n")
    doc.write_text(markdown,encoding="utf-8")
    digest=hashlib.sha256(doc.read_bytes()).hexdigest()
    first=root/(style+"-nested")
    frames,png=capture(args.binary,args.icd,doc,style,first,[{"t":.28,"type":"tap","key":"mode-split"}],[2.58])
    first_tree=frames[-1]
    assert observe(first_tree,png,START,True)["wrap_gate_passed"]
    assert_wrapped_geometry(first_tree,"LIST TABLE START")
    code,_=text_body(first_tree,LITERAL)
    assert not any(code["path"].startswith(c["path"]+"/") for c in table_cells(first_tree))
    # The previous real headless process checked the split layout and had
    # time to save the periodic session checkpoint. This launch has no input path.
    file=first/"state"/"open-tabs-v1"
    assert file.exists(),"session checkpoint not created"
    frames,png=capture(args.binary,args.icd,None,style,root/(style+"-restored"),[],[1.78],state=first/"state")
    latest=frames[-1]
    assert any(e.get("role")=="tab" and e.get("label")==doc.name for e in latest),"file was not restored without CLI argument"
    assert observe(latest,png,START,True)["wrap_gate_passed"],"split mode/auto width not restored"
    assert_wrapped_geometry(latest,"LIST TABLE START")
    assert hashlib.sha256(doc.read_bytes()).hexdigest()==digest,"original changed on restart"
    return {"nested_cell_count":len(table_cells(latest)),"session_restored":True,"original_unchanged":True}


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("output",type=Path)
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--icd",type=Path,required=True)
    p.add_argument("--style",choices=["nomder","github","both"],default="both")
    p.add_argument("--scenario",choices=["dynamic","nested","all"],default="all")
    args=p.parse_args()
    args.binary,args.icd=args.binary.resolve(),args.icd.resolve()
    root=args.output.resolve()
    root.mkdir(mode=0o700)
    styles=["nomder","github"] if args.style=="both" else [args.style]
    scenarios={"dynamic":dynamic,"nested":nested_and_restart}
    rows=[]
    for style in styles:
        for name,check in scenarios.items():
            if args.scenario not in ("all",name):
                continue
            try:
                row=dict(style=style,case=name,result="pass",**check(args,root,style))
            except Exception as e:
                row=dict(style=style,case=name,result="fail",detail=str(e)[:1800])
            rows.append(row)
            print(row,flush=True)
    write(root/"summary.json",rows)
    return int(any(r["result"]!="pass" for r in rows))


if __name__=="__main__":
    raise SystemExit(main())
