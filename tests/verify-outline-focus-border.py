#!/usr/bin/env python3
"""Actual pointer Outline collapse must not request a keyboard-visible preview ring."""
import argparse,json,runpy,tempfile
from pathlib import Path
from PIL import Image

h=runpy.run_path(str(Path(__file__).with_name("verify-format-toolbar.py")))
Inspector,node,until,screenshot=[h[k] for k in ("Inspector","node","until","screenshot")]

def run(binary,out,width,dark,red):
    with tempfile.TemporaryDirectory(prefix="nomder-outline-focus-border-") as d:
        t=Path(d);doc=t/"Outline.md"
        body="# Windows startup scrolling\n\nTechnical prose.\n\n## Observations\n\n"+("More source content here.\n\n"*40)
        doc.write_text(body)
        with Inspector(binary,t/"host",[doc],watching=False,size=(width,720),scale=1,theme="dark" if dark else "light") as ui:
            ui.rpc("hello",timeout=45);ui.wait("Windows startup scrolling",seconds=20)
            if dark:
                ui.tap("more");ui.tap("settings");until(lambda:node(ui,"settings-dark"),"dark settings absent");ui.tap("settings-dark");ui.tap("settings-back")
            tab=next(n for n in ui.tree() if n.get("role")=="tab" and n.get("label")==doc.name)
            id=tab["key"].removeprefix("select-");key=f"scroll-{id}";panel=f"outline-panel-{id}"
            ui.rpc("wait",{"idle":True,"timeout":12},timeout=20)
            original=node(ui,key)["rect"];out.mkdir()
            screenshot(ui,out/"before.png")
            ui.tap("outline-direct");until(lambda:node(ui,panel),"outline not open");ui.rpc("wait",{"idle":True,"timeout":12},timeout=20)
            ui.tap("outline-direct");until(lambda:not node(ui,panel),"outline not closed");ui.rpc("wait",{"idle":True,"timeout":12},timeout=20)
            current=node(ui,key);screenshot(ui,out/"after.png")
            assert all(abs(a-b)<=1 for a,b in zip(original,current["rect"])),(original,current["rect"])
            # Compare a horizontal band of real pixels above/inside the top edge,
            # deliberately excluding the Outline button and any document text.
            left,top,w,_=original;start=int(left+80);end=int(left+w-80)
            with Image.open(out/"before.png") as im1,Image.open(out/"after.png") as im2:
                i,j=im1.convert("RGB"),im2.convert("RGB")
                bands={str(y):sum(i.getpixel((x,y))!=j.getpixel((x,y)) for x in range(start,end))/(end-start)
                    for y in range(max(0,int(top)-3),int(top)+6)}
            result={"width":width,"dark":dark,"preview_focused":current.get("focused"),"focus_visible":current.get("focusVisible"),"edge_changed_fraction":bands,"viewport":original}
            assert doc.read_text()==body
            (out/"result.json").write_text(json.dumps(result,indent=2)+"\n")
            if red:
                assert current.get("focusVisible") and max(bands.values())>.5,result
            else:
                assert current.get("focused") and not current.get("focusVisible") and max(bands.values())<.05,result
                # Explicit keyboard navigation remains: focus Outline by shortcut,
                # then Escape returns keyboard focus to the document.
                ui.rpc("input",{"events":[{"t":0,"type":"key","name":"o","cmd":True,"shift":True}]})
                until(lambda:node(ui,panel),"keyboard Outline absent")
                ui.rpc("input",{"events":[{"t":0,"type":"key","name":"Escape"}]})
                until(lambda:(n:=node(ui,key)) and n.get("focused") and n.get("focusVisible"),"keyboard focus visibility lost")
            return result

if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__);p.add_argument("--binary",type=Path,required=True);p.add_argument("--out",type=Path,required=True);p.add_argument("--red",action="store_true");a=p.parse_args();a.out.mkdir(parents=True,exist_ok=False)
    cases=((1106,False),) if a.red else ((1106,False),(900,True))
    results=[run(a.binary.resolve(),a.out/str(w),w,dark,a.red) for w,dark in cases];print(json.dumps(results,indent=2))
