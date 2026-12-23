#!/usr/bin/env python3
"""Real history layout fills the available window, including the narrow route."""
import argparse,json,runpy,tempfile
from pathlib import Path
from PIL import Image

h=runpy.run_path(str(Path(__file__).with_name("verify-history-compare.py")))
Inspector=h["inspector"].Inspector;wait,node,tap,replace,paint,rows,text_=[h[k] for k in ("wait","node","tap","replace","paint","rows","text_")]

def run(binary,out,width,dark,red):
    with tempfile.TemporaryDirectory(prefix="nomder-history-width-") as temp:
        t=Path(temp);doc=t/"Architecture.md"
        old="# Rendering architecture\n\nOriginal version with details.\n\n| Item | State |\n| --- | --- |\n| Parser | old |\n"
        new=old.replace("Original version","Current version").replace("| Parser | old |","| Parser | new |")
        doc.write_text(old)
        with Inspector(binary,t/"host",[doc],autosave=True,size=(width,1020),scale=1,theme="dark" if dark else "light",duration=120) as ui:
            ui.rpc("hello",timeout=45)
            if dark:
                tap(ui,"more");tap(ui,"settings");tap(ui,"settings-dark");tap(ui,"settings-back")
            tap(ui,"mode-editor");replace(ui,"input",new)
            wait(lambda:doc.read_text()==new,"actual autosave not durable")
            tap(ui,"tab-local-history")
            wait(lambda:node(ui,"history-native-diff") or rows(ui),"no actual history")
            if not node(ui,"history-native-diff"):
                ui.tap(next(iter(rows(ui))))
            wait(lambda:node(ui,"history-native-diff") and not text_(ui,"Comparing versions"),"diff not ready")
            ui.rpc("wait",{"idle":True,"timeout":12},timeout=16)
            out.mkdir();im,tree=paint(ui,out,"compare")
            def rect(k):
                return next(n["rect"] for n in tree if n.get("key")==k and n.get("opacity",1)>.5)
            names=["history-content","history-body","history-status","history-compare","history-native-diff","history-comparison-toolbar","history-back","history-restore"]
            result={k:rect(k) for k in names}
            if red:
                assert result["history-content"][2]<width/2 and result["history-native-diff"][0]+result["history-native-diff"][2]<width-100,result
            else:
                for k in ("history-content","history-body","history-status"):
                    assert abs(result[k][0])<=1 and abs(result[k][2]-width)<=2,(k,result)
                for k in ("history-compare","history-native-diff","history-comparison-toolbar"):
                    assert abs(result[k][0]+result[k][2]-width)<=2,(k,result)
                for k in ("history-back","history-restore"):
                    assert result[k][0]>=result["history-compare"][0]-1 and result[k][0]+result[k][2]<=width+1,(k,result)
                assert result["history-native-diff"][2]>width*0.5,result
                if node(ui,"history-versions"):
                    tap(ui,"history-versions");wait(lambda:node(ui,"history-sidebar") and not node(ui,"history-native-diff"),"narrow Versions did not return to list")
                    ui.rpc("wait",{"idle":True,"timeout":12},timeout=16)
                    list_rect=node(ui,"history-sidebar")["rect"]
                    assert abs(list_rect[0])<=1 and abs(list_rect[2]-width)<=2,list_rect
                    paint(ui,out,"versions")
                    ui.tap(next(iter(rows(ui))));wait(lambda:node(ui,"history-native-diff"),"narrow comparison did not reopen")
                    result["narrow_list"]=list_rect
                if dark:
                    assert max(im.getpixel((width-8,900)))<100,"dark background not rendered"
                assert doc.read_text()==new
                tap(ui,"history-back");wait(lambda:node(ui,"input"),"editor did not return")
                assert doc.read_text()==new
            return {"width":width,"dark":dark,"red":red,"rects":result}

if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__);p.add_argument("--binary",type=Path,required=True);p.add_argument("--out",type=Path,required=True);p.add_argument("--red",action="store_true");p.add_argument("--width",type=int,action="append");a=p.parse_args()
    a.out.mkdir(parents=True,exist_ok=False)
    widths=a.width or ([1720] if a.red else [1720,1024,900,800,760,580])
    result=[run(a.binary.resolve(),a.out/str(w),w,w in (1024,760,580),a.red) for w in widths]
    (a.out/"result.json").write_text(json.dumps(result,indent=2)+"\n");print(json.dumps(result,indent=2))
